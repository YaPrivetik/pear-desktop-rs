use serde::{Deserialize, Serialize};

use crate::ipc::PlayerControlCommand;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoPauseConfig {
    pub enabled: bool,
    pub pause_on_lock: bool,
    pub resume_on_unlock: bool,
    pub pause_on_mic_active: bool,
    pub resume_on_mic_idle: bool,
}

impl Default for AutoPauseConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            pause_on_lock: true,
            resume_on_unlock: false,
            pause_on_mic_active: true,
            resume_on_mic_idle: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    LockedOrSuspended,
    Unlocked,
}

#[derive(Debug, Default)]
pub struct AutoPauseState {
    pub paused_by_lock: bool,
    pub paused_by_mic: bool,
}

impl AutoPauseState {
    pub fn on_manual_play(&mut self) {
        self.paused_by_lock = false;
        self.paused_by_mic = false;
    }

    pub fn on_session_lock(
        &mut self,
        is_playing: bool,
        cfg: &AutoPauseConfig,
    ) -> Option<PlayerControlCommand> {
        if cfg.enabled && cfg.pause_on_lock && is_playing {
            self.paused_by_lock = true;
            Some(PlayerControlCommand::Pause)
        } else {
            None
        }
    }

    pub fn on_session_unlock(
        &mut self,
        is_playing: bool,
        cfg: &AutoPauseConfig,
    ) -> Option<PlayerControlCommand> {
        let was_paused_by_lock = self.paused_by_lock;
        self.paused_by_lock = false;
        if was_paused_by_lock && cfg.enabled && cfg.resume_on_unlock && !is_playing && !self.paused_by_mic {
            Some(PlayerControlCommand::Play)
        } else {
            None
        }
    }

    pub fn on_mic_state(
        &mut self,
        mic_active: bool,
        is_playing: bool,
        cfg: &AutoPauseConfig,
    ) -> Option<PlayerControlCommand> {
        if !cfg.enabled || !cfg.pause_on_mic_active {
            self.paused_by_mic = false;
            return None;
        }
        if mic_active {
            if is_playing {
                self.paused_by_mic = true;
                return Some(PlayerControlCommand::Pause);
            }
            return None;
        }
        let was_paused_by_mic = self.paused_by_mic;
        self.paused_by_mic = false;
        if was_paused_by_mic && cfg.resume_on_mic_idle && !is_playing && !self.paused_by_lock {
            Some(PlayerControlCommand::Play)
        } else {
            None
        }
    }
}

#[cfg(windows)]
pub fn is_any_microphone_active() -> bool {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_QWORD, RRF_RT_REG_QWORD, RegCloseKey,
        RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
    };
    use windows::core::PCWSTR;

    fn encode_wide(s: &str) -> Vec<u16> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn read_qword(hkey: HKEY, name: &str) -> Option<u64> {
        let wname = encode_wide(name);
        let mut val: u64 = 0;
        let mut size = std::mem::size_of::<u64>() as u32;
        let mut ty = REG_QWORD;
        let status = unsafe {
            RegGetValueW(
                hkey,
                None,
                PCWSTR(wname.as_ptr()),
                RRF_RT_REG_QWORD,
                Some(&mut ty),
                Some(&mut val as *mut u64 as *mut std::ffi::c_void),
                Some(&mut size),
            )
        };
        if status.is_ok() { Some(val) } else { None }
    }

    fn check_subkeys(parent_path: &str, depth: u8) -> bool {
        let wpath = encode_wide(parent_path);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wpath.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hkey,
            )
        };
        if status.is_err() {
            return false;
        }
        let mut active = false;
        let mut idx: u32 = 0;
        let mut name_buf = [0u16; 256];
        loop {
            let mut name_len = name_buf.len() as u32;
            let enum_res = unsafe {
                RegEnumKeyExW(
                    hkey,
                    idx,
                    Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if enum_res.is_err() {
                break;
            }
            idx += 1;
            let subname = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            if subname == "NonPackaged" && depth == 0 {
                let nested = format!(r"{parent_path}\{subname}");
                if check_subkeys(&nested, 1) {
                    active = true;
                    break;
                }
                continue;
            }
            let full = format!(r"{parent_path}\{subname}");
            let wfull = encode_wide(&full);
            let mut sub_hkey = HKEY::default();
            if unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(wfull.as_ptr()),
                    Some(0),
                    KEY_READ,
                    &mut sub_hkey,
                )
            }
            .is_ok()
            {
                let start = read_qword(sub_hkey, "LastUsedTimeStart").unwrap_or(0);
                let stop = read_qword(sub_hkey, "LastUsedTimeStop").unwrap_or(0);
                unsafe {
                    let _ = RegCloseKey(sub_hkey);
                }
                if start > 0 && stop == 0 {
                    active = true;
                    break;
                }
            }
        }
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        active
    }

    check_subkeys(
        r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone",
        0,
    )
}

#[cfg(not(windows))]
pub fn is_any_microphone_active() -> bool {
    false
}

#[cfg(windows)]
pub struct SessionMonitorGuard {
    hwnd_raw: usize,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(windows)]
impl Drop for SessionMonitorGuard {
    fn drop(&mut self) {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

        if self.hwnd_raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.hwnd_raw as *mut std::ffi::c_void)),
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(windows)]
pub fn start_windows_session_monitor(
    tx: tokio::sync::mpsc::Sender<SessionEvent>,
) -> Option<SessionMonitorGuard> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::mpsc as std_mpsc;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
        GetMessageW, GetWindowLongPtrW, HWND_MESSAGE, MSG, PBT_APMSUSPEND, PostQuitMessage,
        RegisterClassW, SetWindowLongPtrW, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
        WM_CLOSE, WM_DESTROY, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WNDCLASSW,
        WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
    };
    use windows::core::PCWSTR;

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_WTSSESSION_CHANGE => {
                let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) }
                    as *const tokio::sync::mpsc::Sender<SessionEvent>;
                if !ptr.is_null() {
                    let tx = unsafe { &*ptr };
                    let ev = match wparam.0 as u32 {
                        WTS_SESSION_LOCK => Some(SessionEvent::LockedOrSuspended),
                        WTS_SESSION_UNLOCK => Some(SessionEvent::Unlocked),
                        _ => None,
                    };
                    if let Some(e) = ev {
                        let _ = tx.try_send(e);
                    }
                }
                LRESULT(0)
            }
            WM_POWERBROADCAST => {
                if wparam.0 as u32 == PBT_APMSUSPEND {
                    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) }
                        as *const tokio::sync::mpsc::Sender<SessionEvent>;
                    if !ptr.is_null() {
                        let tx = unsafe { &*ptr };
                        let _ = tx.try_send(SessionEvent::LockedOrSuspended);
                    }
                }
                LRESULT(1)
            }
            WM_CLOSE => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                unsafe {
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    let (ready_tx, ready_rx) = std_mpsc::channel::<usize>();
    let thread = std::thread::Builder::new()
        .name("pear-session-monitor".to_string())
        .spawn(move || {
            let class_name: Vec<u16> = OsStr::new("PearDesktopSessionMonitor")
                .encode_wide()
                .chain(Some(0))
                .collect();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            unsafe {
                RegisterClassW(&wc);
            }
            let hwnd = match unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    PCWSTR(class_name.as_ptr()),
                    PCWSTR(class_name.as_ptr()),
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
            } {
                Ok(h) => h,
                Err(_) => {
                    let _ = ready_tx.send(0);
                    return;
                }
            };

            let boxed_tx = Box::new(tx);
            let tx_ptr = Box::into_raw(boxed_tx);
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, tx_ptr as isize);
                let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
            }
            let _ = ready_tx.send(hwnd.0 as usize);

            let mut msg = MSG::default();
            while unsafe { GetMessageW(&mut msg, None, 0, 0).as_bool() } {
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            unsafe {
                let _ = WTSUnRegisterSessionNotification(hwnd);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(tx_ptr));
            }
        })
        .ok()?;

    let hwnd_raw = ready_rx.recv().ok()?;
    if hwnd_raw == 0 {
        let _ = thread.join();
        return None;
    }
    Some(SessionMonitorGuard {
        hwnd_raw,
        thread: Some(thread),
    })
}

#[cfg(not(windows))]
pub struct SessionMonitorGuard;

#[cfg(not(windows))]
pub fn start_windows_session_monitor(
    _tx: tokio::sync::mpsc::Sender<SessionEvent>,
) -> Option<SessionMonitorGuard> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_lock_and_unlock_respect_manual_pause_and_resume_flag() {
        let cfg = AutoPauseConfig {
            enabled: true,
            pause_on_lock: true,
            resume_on_unlock: true,
            pause_on_mic_active: true,
            resume_on_mic_idle: false,
        };
        let mut st = AutoPauseState::default();

        // Already paused manually: locking does nothing, unlocking does not resume.
        assert_eq!(st.on_session_lock(false, &cfg), None);
        assert_eq!(st.on_session_unlock(false, &cfg), None);

        // Playing: lock pauses, unlock resumes.
        assert_eq!(st.on_session_lock(true, &cfg), Some(PlayerControlCommand::Pause));
        assert!(st.paused_by_lock);
        assert_eq!(st.on_session_unlock(false, &cfg), Some(PlayerControlCommand::Play));
        assert!(!st.paused_by_lock);

        // Mic active while locked: unlock should NOT resume while mic is active.
        assert_eq!(st.on_session_lock(true, &cfg), Some(PlayerControlCommand::Pause));
        st.paused_by_mic = true;
        assert_eq!(st.on_session_unlock(false, &cfg), None);
    }

    #[test]
    fn mic_state_transitions_and_manual_play_reset() {
        let cfg = AutoPauseConfig {
            enabled: true,
            pause_on_lock: true,
            resume_on_unlock: false,
            pause_on_mic_active: true,
            resume_on_mic_idle: true,
        };
        let mut st = AutoPauseState::default();

        assert_eq!(st.on_mic_state(true, true, &cfg), Some(PlayerControlCommand::Pause));
        assert!(st.paused_by_mic);

        // User manually presses play while mic is still active.
        st.on_manual_play();
        assert!(!st.paused_by_mic);
        assert_eq!(st.on_mic_state(false, true, &cfg), None);

        // Normal mic cycle: active pauses, idle resumes.
        assert_eq!(st.on_mic_state(true, true, &cfg), Some(PlayerControlCommand::Pause));
        assert_eq!(st.on_mic_state(false, false, &cfg), Some(PlayerControlCommand::Play));
    }
}
