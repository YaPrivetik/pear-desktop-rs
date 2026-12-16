use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tracing::{debug, warn};

pub struct SingleInstanceGuard {
    port_file: PathBuf,
    stop: Arc<AtomicBool>,
    listen_addr: Option<SocketAddr>,
    listener_thread: Option<JoinHandle<()>>,
    #[cfg(windows)]
    _mutex_handle: Option<windows::Win32::Foundation::HANDLE>,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(addr) = self.listen_addr {
            let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(100));
        }
        if let Some(handle) = self.listener_thread.take() {
            let _ = handle.join();
        }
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

fn normalize_path_for_hash(config_dir: &Path) -> String {
    let abs = fs::canonicalize(config_dir).unwrap_or_else(|_| {
        if config_dir.is_absolute() {
            config_dir.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(config_dir))
                .unwrap_or_else(|_| config_dir.to_path_buf())
        }
    });
    let s = abs.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    #[cfg(windows)]
    {
        stripped
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    }
    #[cfg(not(windows))]
    {
        stripped.trim_end_matches('/').to_string()
    }
}

fn config_hash(config_dir: &Path) -> String {
    let normalized = normalize_path_for_hash(config_dir);
    let digest = Sha256::digest(normalized.as_bytes());
    let mut s = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn generate_instance_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};

    let mut hasher = Sha256::new();
    for _ in 0..2 {
        hasher.update(RandomState::new().build_hasher().finish().to_le_bytes());
    }
    hasher.update(std::process::id().to_le_bytes());
    let digest = hasher.finalize();
    let mut s = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn write_port_file_atomic(port_file: &Path, port: u16, pid: u32, token: &str) {
    if let Some(parent) = port_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = port_file.with_extension(format!("port.{pid}.tmp"));
    let content = format!("{port}\n{pid}\n{token}");
    if fs::write(&tmp, content).is_ok() && fs::rename(&tmp, port_file).is_err() {
        let _ = fs::remove_file(&tmp);
    }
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
        use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError};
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
                    if !try_forward_to_existing(&port_file, forward_url) {
                        warn!("Existing instance mutex held, but forwarding timed out");
                    }
                    return InstanceAcquisition::SecondaryForwarded;
                }
                Some(h)
            }
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                let _ = try_forward_to_existing(&port_file, forward_url);
                return InstanceAcquisition::SecondaryForwarded;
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

    let stop = Arc::new(AtomicBool::new(false));
    let mut listen_addr = None;
    let mut listener_thread = None;

    if let Ok(listener) = TcpListener::bind("127.0.0.1:0")
        && let Ok(addr) = listener.local_addr()
    {
        let token = generate_instance_token();
        write_port_file_atomic(&port_file, addr.port(), std::process::id(), &token);
        listen_addr = Some(addr);
        let stop_flag = Arc::clone(&stop);
        let expected_token = token;
        listener_thread = Some(std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }
                let mut s = stream;
                let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
                let mut buf = Vec::new();
                if (&mut s).take(16 * 1024).read_to_end(&mut buf).is_err() {
                    continue;
                }
                let Ok(text) = String::from_utf8(buf) else {
                    warn!("Ignored non-UTF-8 single-instance wake payload");
                    continue;
                };
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Some((tok, rest)) = trimmed.split_once('\n') else {
                    warn!("Rejected single-instance wake without auth token");
                    continue;
                };
                if tok.trim() != expected_token {
                    warn!("Rejected single-instance wake with invalid token");
                    continue;
                }
                let payload = rest.trim();
                let url_opt = if payload.is_empty() || payload == "FOCUS" {
                    None
                } else {
                    Some(payload.to_string())
                };
                on_incoming(url_opt);
            }
        }));
    } else {
        debug!("Failed to bind single-instance loopback listener");
    }

    InstanceAcquisition::Primary(SingleInstanceGuard {
        port_file,
        stop,
        listen_addr,
        listener_thread,
        #[cfg(windows)]
        _mutex_handle: mutex_handle,
    })
}

fn try_forward_to_existing(port_file: &Path, forward_url: Option<&str>) -> bool {
    for attempt in 0..10 {
        if let Ok(raw) = fs::read_to_string(port_file) {
            let mut lines = raw.lines();
            let port_opt = lines.next().and_then(|s| s.trim().parse::<u16>().ok());
            let pid_opt = lines.next().and_then(|s| s.trim().parse::<u32>().ok());
            let token_opt = lines.next().map(|s| s.trim().to_string());

            if let Some(port) = port_opt {
                #[cfg(windows)]
                {
                    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
                    unsafe {
                        let _ = AllowSetForegroundWindow(pid_opt.unwrap_or(ASFW_ANY));
                    }
                }
                #[cfg(not(windows))]
                let _ = pid_opt;

                let addr = SocketAddr::from(([127, 0, 0, 1], port));
                if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(300))
                {
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                    let body = forward_url.unwrap_or("FOCUS");
                    let payload = match token_opt {
                        Some(tok) if !tok.is_empty() => format!("{tok}\n{body}"),
                        _ => body.to_string(),
                    };
                    if stream.write_all(payload.as_bytes()).is_ok() {
                        return true;
                    }
                }
            }
        }
        if attempt < 9 {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    false
}
