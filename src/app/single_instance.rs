use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tracing::{debug, warn};

pub struct SingleInstanceGuard {
    port_file: PathBuf,
    #[cfg(windows)]
    _mutex_handle: Option<windows::Win32::Foundation::HANDLE>,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.port_file);
        #[cfg(windows)]
        if let Some(h) = self._mutex_handle {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
        }
    }
}

pub enum InstanceAcquisition {
    Primary(SingleInstanceGuard),
    SecondaryForwarded,
}

fn config_hash(config_dir: &Path) -> String {
    let digest = Sha256::digest(config_dir.to_string_lossy().as_bytes());
    let mut s = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

/// Acquires single-instance lock for `config_dir` or forwards `forward_url` to the running instance.
pub fn acquire_or_forward<F>(
    config_dir: &Path,
    forward_url: Option<&str>,
    on_incoming: F,
) -> InstanceAcquisition
where
    F: Fn(Option<String>) + Send + 'static,
{
    let port_file = config_dir.join("instance.port");

    #[cfg(windows)]
    let mutex_handle = {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows::Win32::System::Threading::CreateMutexW;
        use windows::core::PCWSTR;

        let name = format!("Local\\PearDesktopRs_{}", config_hash(config_dir));
        let wide: Vec<u16> = OsStr::new(&name).encode_wide().chain(Some(0)).collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) };
        match handle {
            Ok(h) => {
                let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
                if already {
                    unsafe {
                        let _ = windows::Win32::Foundation::CloseHandle(h);
                    }
                    try_forward_to_existing(&port_file, forward_url);
                    return InstanceAcquisition::SecondaryForwarded;
                }
                Some(h)
            }
            Err(e) => {
                warn!("CreateMutexW failed: {}", e);
                None
            }
        }
    };

    #[cfg(not(windows))]
    if port_file.exists() && try_forward_to_existing(&port_file, forward_url) {
        return InstanceAcquisition::SecondaryForwarded;
    }

    if let Ok(listener) = TcpListener::bind("127.0.0.1:0")
        && let Ok(addr) = listener.local_addr()
    {
        let _ = fs::write(&port_file, addr.port().to_string());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut s = stream;
                let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(500)));
                let mut buf = String::new();
                let _ = (&mut s).take(2048).read_to_string(&mut buf);
                let trimmed = buf.trim().to_string();
                let url_opt = if trimmed.is_empty() || trimmed == "FOCUS" {
                    None
                } else {
                    Some(trimmed)
                };
                on_incoming(url_opt);
            }
        });
    } else {
        debug!("Failed to bind single-instance loopback listener");
    }

    InstanceAcquisition::Primary(SingleInstanceGuard {
        port_file,
        #[cfg(windows)]
        _mutex_handle: mutex_handle,
    })
}

fn try_forward_to_existing(port_file: &Path, forward_url: Option<&str>) -> bool {
    let Ok(raw) = fs::read_to_string(port_file) else {
        return false;
    };
    let Ok(port) = raw.trim().parse::<u16>() else {
        return false;
    };
    if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
        let payload = forward_url.unwrap_or("FOCUS");
        let _ = stream.write_all(payload.as_bytes());
        true
    } else {
        false
    }
}
