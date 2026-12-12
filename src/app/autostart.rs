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
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
            RegOpenKeyExW, RegSetValueExW,
        };
        use windows::core::PCWSTR;

        let subkey_w: Vec<u16> = OsStr::new(RUN_SUBKEY).encode_wide().chain(Some(0)).collect();
        let val_name_w: Vec<u16> = OsStr::new(VALUE_NAME).encode_wide().chain(Some(0)).collect();
        let mut hkey = HKEY::default();

        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if status.is_err() {
            warn!("Failed to open HKCU Run registry key: {:?}", status);
            return;
        }

        if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.display());
                let cmd_w: Vec<u16> = OsStr::new(&cmd).encode_wide().chain(Some(0)).collect();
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
