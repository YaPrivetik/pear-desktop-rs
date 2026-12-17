use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::{Semaphore, mpsc};
use tracing::{debug, warn};

use crate::ipc::PlayerControlCommand;
use crate::song_info::SongInfo;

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
    pub hide_when_focused: bool,
    pub urgency: String,
    pub hide_button_text: bool,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            unpause_notification: false,
            hide_when_focused: true,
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

pub fn escape_xml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn build_toast_xml(
    title: &str,
    artist: &str,
    cover_path: Option<&Path>,
    urgency: &str,
    hide_button_text: bool,
) -> String {
    let title_xml = escape_xml(title);
    let artist_xml = escape_xml(artist);
    let image_xml = match cover_path.and_then(|p| url::Url::from_file_path(p).ok()) {
        Some(file_url) => format!(
            r#"<image placement="appLogoOverride" src="{}"/>"#,
            escape_xml(file_url.as_str())
        ),
        None => String::new(),
    };
    let audio_xml = if urgency.eq_ignore_ascii_case("low") {
        r#"<audio silent="true"/>"#
    } else {
        ""
    };
    let next_label = if hide_button_text { ">>" } else { "Next" };

    format!(
        r#"<toast><visual><binding template="ToastGeneric">{image_xml}<text>{title_xml}</text><text>{artist_xml}</text></binding></visual><actions><action content="{next_label}" arguments="action=next" activationType="foreground"/></actions>{audio_xml}</toast>"#
    )
}

async fn download_cover_to_temp(
    http: &reqwest::Client,
    image_url: Option<&str>,
) -> Option<PathBuf> {
    let raw = image_url?.trim();
    if !raw.starts_with("https://") {
        return None;
    }
    let resp = tokio::time::timeout(
        Duration::from_secs(2),
        http.get(raw).send(),
    )
    .await
    .ok()?
    .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(len) = resp.content_length()
        && len > 512 * 1024
    {
        return None;
    }
    let mut resp = resp;
    let mut buf = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        if buf.len().saturating_add(chunk.len()) > 512 * 1024 {
            return None;
        }
        buf.extend_from_slice(&chunk);
    }
    if buf.is_empty() {
        return None;
    }
    let dir = std::env::temp_dir().join("pear-desktop-rs");
    let path = dir.join("toast-cover.jpg");
    let write_res = tokio::task::spawn_blocking(move || -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&path, &buf)?;
        Ok(path)
    })
    .await
    .ok()?;
    write_res.ok()
}

#[cfg(windows)]
fn show_native_windows_toast(
    xml_str: &str,
    cmd_tx: mpsc::Sender<PlayerControlCommand>,
) -> Result<(), String> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{
        ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
    };
    use windows::core::{HSTRING, IInspectable, Interface, Ref};

    ensure_windows_aumid_registered();

    let doc = XmlDocument::new().map_err(|e| format!("XmlDocument::new failed: {e}"))?;
    doc.LoadXml(&HSTRING::from(xml_str))
        .map_err(|e| format!("XmlDocument::LoadXml failed: {e}"))?;

    let toast = ToastNotification::CreateToastNotification(&doc)
        .map_err(|e| format!("CreateToastNotification failed: {e}"))?;

    let handler = TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_sender, args: Ref<'_, IInspectable>| {
            if let Some(insp) = args.as_ref()
                && let Ok(act) = insp.cast::<ToastActivatedEventArgs>()
                && let Ok(arg_str) = act.Arguments()
                && arg_str == "action=next"
            {
                let _ = cmd_tx.try_send(PlayerControlCommand::Next);
            }
            Ok(())
        },
    );
    let _ = toast.Activated(&handler);

    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("PearDesktopRs"))
        .map_err(|e| format!("CreateToastNotifierWithId failed: {e}"))?;
    notifier
        .Show(&toast)
        .map_err(|e| format!("ToastNotification::Show failed: {e}"))?;
    Ok(())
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

    pub fn should_notify(&mut self, song: &SongInfo, force: bool) -> bool {
        if !song.is_valid() {
            return false;
        }
        if force {
            self.last_video_id = Some(song.video_id.clone());
            self.last_sent_at = Some(Instant::now());
            return true;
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

    pub async fn notify_track(
        &mut self,
        song: &SongInfo,
        cfg: &NotificationsConfig,
        http: &reqwest::Client,
        cmd_tx: &mpsc::Sender<PlayerControlCommand>,
        force: bool,
    ) {
        if !self.should_notify(song, force) {
            return;
        }
        let (title, artist) = sanitize_toast_fields(song);
        debug!("Notification: {} - {}", artist, title);

        #[cfg(windows)]
        {
            let Ok(permit) = self.active_toast.clone().try_acquire_owned() else {
                debug!("Skipping toast notification: previous toast dispatch in progress");
                return;
            };
            let cover_path = download_cover_to_temp(http, song.image_src.as_deref()).await;
            let xml = build_toast_xml(
                &title,
                &artist,
                cover_path.as_deref(),
                &cfg.urgency,
                cfg.hide_button_text,
            );
            let tx = cmd_tx.clone();
            tokio::task::spawn_blocking(move || {
                let _permit = permit;
                if let Err(e) = show_native_windows_toast(&xml, tx) {
                    warn!("Native Windows toast failed: {}", e);
                }
            });
        }
        #[cfg(not(windows))]
        {
            let _ = (cfg, http, cmd_tx);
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

    #[test]
    fn build_toast_xml_escapes_special_chars_and_includes_actions() {
        let cover = PathBuf::from(r"C:\Temp\cover & art.jpg");
        let xml = build_toast_xml(
            "Rock & Roll <Live>",
            "A\"B'C",
            Some(&cover),
            "low",
            false,
        );
        assert!(xml.contains("Rock &amp; Roll &lt;Live&gt;"));
        assert!(xml.contains("A&quot;B&apos;C"));
        assert!(xml.contains("placement=\"appLogoOverride\""));
        assert!(xml.contains("arguments=\"action=next\""));
        assert!(xml.contains("content=\"Next\""));
        assert!(xml.contains("<audio silent=\"true\"/>"));
    }
}
