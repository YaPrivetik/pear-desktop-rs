use tracing::warn;

#[cfg(windows)]
const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
#[cfg(windows)]
const VALUE_NAME: &str = "PearDesktopRs";

pub fn set_start_at_login(enabled: bool) {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
            RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
        };
        use windows::core::PCWSTR;

        let subkey_w: Vec<u16> = OsStr::new(RUN_SUBKEY).encode_wide().chain(Some(0)).collect();
        let val_name_w: Vec<u16> = OsStr::new(VALUE_NAME).encode_wide().chain(Some(0)).collect();
        let mut hkey = HKEY::default();

        let status = unsafe {
            if enabled {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(subkey_w.as_ptr()),
                    Some(0),
                    None,
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut hkey,
                    None,
                )
            } else {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(subkey_w.as_ptr()),
                    Some(0),
                    KEY_SET_VALUE,
                    &mut hkey,
                )
            }
        };
        if status.is_err() {
            if enabled {
                warn!("Failed to open/create HKCU Run registry key: {:?}", status);
            }
            return;
        }

        if enabled {
            match std::env::current_exe() {
                Ok(exe) => {
                    let wide_raw: Vec<u16> = exe.as_os_str().encode_wide().collect();
                    let verbatim_prefix: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
                    let exe_slice = if wide_raw.starts_with(&verbatim_prefix) {
                        &wide_raw[4..]
                    } else {
                        &wide_raw[..]
                    };
                    let mut cmd_w = Vec::with_capacity(exe_slice.len() + 3);
                    cmd_w.push(b'"' as u16);
                    cmd_w.extend_from_slice(exe_slice);
                    cmd_w.push(b'"' as u16);
                    cmd_w.push(0);

                    let bytes = unsafe {
                        std::slice::from_raw_parts(cmd_w.as_ptr() as *const u8, cmd_w.len() * 2)
                    };
                    let res = unsafe {
                        RegSetValueExW(
                            hkey,
                            PCWSTR(val_name_w.as_ptr()),
                            Some(0),
                            REG_SZ,
                            Some(bytes),
                        )
                    };
                    if res.is_err() {
                        warn!("Failed to set autostart registry value: {:?}", res);
                    }
                }
                Err(e) => warn!("Failed to resolve current_exe for autostart: {}", e),
            }
        } else {
            let _ = unsafe { RegDeleteValueW(hkey, PCWSTR(val_name_w.as_ptr())) };
        }

        unsafe {
            let _ = RegCloseKey(hkey);
        }
    }

    #[cfg(not(windows))]
    {
        let _ = enabled;
    }
}
