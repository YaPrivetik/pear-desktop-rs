use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tracing::{debug, warn};

use crate::song_info::SongInfo;

#[cfg(windows)]
const TOAST_PS_SCRIPT: &str = r#"[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null
$xml = [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom, ContentType = WindowsRuntime]::new()
$xml.LoadXml('<toast><visual><binding template="ToastGeneric"><text></text><text></text></binding></visual></toast>')
$nodes = $xml.GetElementsByTagName('text')
$nodes.Item(0).AppendChild($xml.CreateTextNode([string]$env:PEAR_TOAST_TITLE)) > $null
$nodes.Item(1).AppendChild($xml.CreateTextNode([string]$env:PEAR_TOAST_ARTIST)) > $null
$toast = [Windows.UI.Notifications.ToastNotification]::new($xml)
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('PearDesktopRs').Show($toast)"#;

#[cfg(windows)]
static AUMID_INIT: std::sync::Once = std::sync::Once::new();

#[cfg(windows)]
fn ensure_windows_aumid_registered() {
    AUMID_INIT.call_once(|| {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
            RegCloseKey, RegCreateKeyExW, RegSetValueExW,
        };
        use windows::core::PCWSTR;

        let subkey: Vec<u16> = OsStr::new(r"Software\Classes\AppUserModelId\PearDesktopRs")
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                Some(0),
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut hkey,
                None,
            )
        };
        if status.is_ok() {
            let val_name: Vec<u16> = OsStr::new("DisplayName")
                .encode_wide()
                .chain(Some(0))
                .collect();
            let val_data: Vec<u16> = OsStr::new("Pear Desktop")
                .encode_wide()
                .chain(Some(0))
                .collect();
            let byte_len = (val_data.len() * std::mem::size_of::<u16>()) as u32;
            unsafe {
                let _ = RegSetValueExW(
                    hkey,
                    PCWSTR(val_name.as_ptr()),
                    Some(0),
                    REG_SZ,
                    Some(std::slice::from_raw_parts(
                        val_data.as_ptr() as *const u8,
                        byte_len as usize,
                    )),
                );
                let _ = RegCloseKey(hkey);
            }
        }
    });
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct NotificationsConfig {
    pub enabled: bool,
    pub unpause_notification: bool,
    pub urgency: String,
    pub hide_button_text: bool,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            unpause_notification: false,
            urgency: "normal".to_string(),
            hide_button_text: false,
        }
    }
}

pub fn sanitize_toast_fields(song: &SongInfo) -> (String, String) {
    let clean = |raw: &str, max_chars: usize| -> String {
        raw.chars()
            .filter(|&c| !c.is_control())
            .take(max_chars)
            .collect::<String>()
            .trim()
            .to_string()
    };
    let title = clean(&song.title, 256);
    let artist_raw = clean(&song.artist, 256);
    let artist = if artist_raw.is_empty() {
        "YouTube Music".to_string()
    } else {
        artist_raw
    };
    (title, artist)
}

pub struct NotificationDispatcher {
    last_video_id: Option<String>,
    last_sent_at: Option<Instant>,
    active_toast: Arc<Semaphore>,
}

impl Default for NotificationDispatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl NotificationDispatcher {
    pub fn new() -> Self {
        Self {
            last_video_id: None,
            last_sent_at: None,
            active_toast: Arc::new(Semaphore::new(1)),
        }
    }

    pub fn should_notify(&mut self, song: &SongInfo) -> bool {
        if !song.is_valid() {
            return false;
        }
        let same_track = self.last_video_id.as_deref() == Some(song.video_id.as_str());
        if same_track
            && let Some(prev) = self.last_sent_at
            && prev.elapsed() < Duration::from_secs(3)
        {
            return false;
        }
        self.last_video_id = Some(song.video_id.clone());
        self.last_sent_at = Some(Instant::now());
        true
    }

    pub async fn notify_track(&mut self, song: &SongInfo) {
        if !self.should_notify(song) {
            return;
        }
        let (title, artist) = sanitize_toast_fields(song);
        debug!("Notification: {} — {}", artist, title);

        #[cfg(windows)]
        {
            let Ok(permit) = self.active_toast.clone().try_acquire_owned() else {
                debug!("Skipping toast notification: previous toast process still running");
                return;
            };
            ensure_windows_aumid_registered();
            let mut cmd = tokio::process::Command::new("powershell");
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            cmd.kill_on_drop(true);
            cmd.args(["-NoProfile", "-NonInteractive", "-Command", TOAST_PS_SCRIPT])
                .env("PEAR_TOAST_TITLE", &title)
                .env("PEAR_TOAST_ARTIST", &artist);
            if let Ok(mut child) = cmd.spawn() {
                tokio::spawn(async move {
                    let _permit = permit;
                    if tokio::time::timeout(Duration::from_secs(10), child.wait())
                        .await
                        .is_err()
                    {
                        warn!("Toast PowerShell process timed out; killing");
                        let _ = child.kill().await;
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_toast_fields_handles_curly_quotes_xml_and_empty_artist() {
        let song = SongInfo {
            title: "Don’t Start Now ’); calc.exe; #\n<script>&\"'".into(),
            artist: "   \t\r\n  ".into(),
            video_id: "abc123".into(),
            ..Default::default()
        };
        let (title, artist) = sanitize_toast_fields(&song);
        assert_eq!(title, "Don’t Start Now ’); calc.exe; #<script>&\"'");
        assert_eq!(artist, "YouTube Music");
    }

    #[cfg(windows)]
    #[test]
    fn powershell_toast_script_contains_no_format_placeholders() {
        assert!(!TOAST_PS_SCRIPT.contains('{'));
        assert!(!TOAST_PS_SCRIPT.contains('}'));
        assert!(TOAST_PS_SCRIPT.contains("$env:PEAR_TOAST_TITLE"));
        assert!(TOAST_PS_SCRIPT.contains("$env:PEAR_TOAST_ARTIST"));
    }
}
