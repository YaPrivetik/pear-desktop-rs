use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};
use serde::{Deserialize, Serialize};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, PlatformConfig};
use tokio::sync::mpsc;
use tracing::{debug, warn};

use crate::ipc::PlayerControlCommand;
use crate::song_info::SongInfo;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ShortcutMapping {
    pub previous: String,
    pub play_pause: String,
    pub next: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutError {
    pub action: String,
    pub accelerator: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ShortcutsConfig {
    pub enabled: bool,
    pub override_media_keys: bool,
    pub global: ShortcutMapping,
    pub local: ShortcutMapping,
}

impl Default for ShortcutsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            override_media_keys: false,
            global: ShortcutMapping::default(),
            local: ShortcutMapping::default(),
        }
    }
}

/// Parses an Electron-style accelerator string like `"Ctrl+Shift+Right"` or `"MediaPlayPause"`.
pub fn parse_accelerator(spec: &str) -> Option<HotKey> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut mods = Modifiers::empty();
    let mut key_part: Option<&str> = None;

    for token in trimmed.split('+').map(str::trim) {
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "commandorcontrol" | "cmdorctrl" => mods |= Modifiers::CONTROL,
            "shift" => mods |= Modifiers::SHIFT,
            "alt" | "option" => mods |= Modifiers::ALT,
            "super" | "meta" | "cmd" | "command" | "win" => mods |= Modifiers::META,
            _ => key_part = Some(token),
        }
    }

    let code = parse_key_code(key_part?)?;
    let mods_opt = if mods.is_empty() { None } else { Some(mods) };
    Some(HotKey::new(mods_opt, code))
}

fn parse_key_code(token: &str) -> Option<Code> {
    let lower = token.to_ascii_lowercase();
    let code = match lower.as_str() {
        "a" => Code::KeyA,
        "b" => Code::KeyB,
        "c" => Code::KeyC,
        "d" => Code::KeyD,
        "e" => Code::KeyE,
        "f" => Code::KeyF,
        "g" => Code::KeyG,
        "h" => Code::KeyH,
        "i" => Code::KeyI,
        "j" => Code::KeyJ,
        "k" => Code::KeyK,
        "l" => Code::KeyL,
        "m" => Code::KeyM,
        "n" => Code::KeyN,
        "o" => Code::KeyO,
        "p" => Code::KeyP,
        "q" => Code::KeyQ,
        "r" => Code::KeyR,
        "s" => Code::KeyS,
        "t" => Code::KeyT,
        "u" => Code::KeyU,
        "v" => Code::KeyV,
        "w" => Code::KeyW,
        "x" => Code::KeyX,
        "y" => Code::KeyY,
        "z" => Code::KeyZ,
        "0" => Code::Digit0,
        "1" => Code::Digit1,
        "2" => Code::Digit2,
        "3" => Code::Digit3,
        "4" => Code::Digit4,
        "5" => Code::Digit5,
        "6" => Code::Digit6,
        "7" => Code::Digit7,
        "8" => Code::Digit8,
        "9" => Code::Digit9,
        "f1" => Code::F1,
        "f2" => Code::F2,
        "f3" => Code::F3,
        "f4" => Code::F4,
        "f5" => Code::F5,
        "f6" => Code::F6,
        "f7" => Code::F7,
        "f8" => Code::F8,
        "f9" => Code::F9,
        "f10" => Code::F10,
        "f11" => Code::F11,
        "f12" => Code::F12,
        "space" => Code::Space,
        "left" | "arrowleft" => Code::ArrowLeft,
        "right" | "arrowright" => Code::ArrowRight,
        "up" | "arrowup" => Code::ArrowUp,
        "down" | "arrowdown" => Code::ArrowDown,
        "mediaplaypause" => Code::MediaPlayPause,
        "medianexttrack" => Code::MediaTrackNext,
        "mediaprevioustrack" => Code::MediaTrackPrevious,
        "mediastop" => Code::MediaStop,
        _ => return None,
    };
    Some(code)
}

fn finite_duration(secs: f64) -> Option<std::time::Duration> {
    if secs.is_finite() && secs >= 0.0 {
        std::time::Duration::try_from_secs_f64(secs).ok()
    } else {
        None
    }
}

pub struct GlobalShortcutsBridge {
    manager: Option<GlobalHotKeyManager>,
    registered: Vec<(HotKey, PlayerControlCommand)>,
    last_errors: Vec<ShortcutError>,
}

impl Default for GlobalShortcutsBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl GlobalShortcutsBridge {
    pub fn new() -> Self {
        let manager = match GlobalHotKeyManager::new() {
            Ok(m) => Some(m),
            Err(e) => {
                warn!("GlobalHotKeyManager unavailable: {}", e);
                None
            }
        };
        Self {
            manager,
            registered: Vec::new(),
            last_errors: Vec::new(),
        }
    }

    pub fn last_errors(&self) -> &[ShortcutError] {
        &self.last_errors
    }

    pub fn unregister_all(&mut self) {
        let Some(manager) = self.manager.as_ref() else {
            self.registered.clear();
            return;
        };
        for (hk, _) in self.registered.drain(..) {
            let _ = manager.unregister(hk);
        }
    }

    pub fn apply_config(&mut self, cfg: &ShortcutsConfig) -> Vec<ShortcutError> {
        self.unregister_all();
        self.last_errors.clear();
        if !cfg.enabled {
            return Vec::new();
        }

        let pairs = [
            ("previous", &cfg.global.previous, PlayerControlCommand::Previous),
            ("playPause", &cfg.global.play_pause, PlayerControlCommand::TogglePlay),
            ("next", &cfg.global.next, PlayerControlCommand::Next),
        ];

        for (action, spec, cmd) in pairs {
            let trimmed = spec.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Some(hk) = parse_accelerator(trimmed) else {
                self.last_errors.push(ShortcutError {
                    action: action.to_string(),
                    accelerator: trimmed.to_string(),
                    reason: "Invalid shortcut syntax".to_string(),
                });
                continue;
            };
            let Some(manager) = self.manager.as_ref() else {
                self.last_errors.push(ShortcutError {
                    action: action.to_string(),
                    accelerator: trimmed.to_string(),
                    reason: "Global hotkey manager unavailable".to_string(),
                });
                continue;
            };
            if let Err(e) = manager.register(hk) {
                warn!("Failed to register global hotkey '{}': {}", trimmed, e);
                self.last_errors.push(ShortcutError {
                    action: action.to_string(),
                    accelerator: trimmed.to_string(),
                    reason: format!("Registration failed: {e}"),
                });
            } else {
                debug!("Registered global hotkey '{}'", trimmed);
                self.registered.push((hk, cmd));
            }
        }
        self.last_errors.clone()
    }

    pub fn command_for_event(&self, event: &GlobalHotKeyEvent) -> Option<PlayerControlCommand> {
        if event.state != global_hotkey::HotKeyState::Pressed {
            return None;
        }
        self.registered
            .iter()
            .find(|(hk, _)| hk.id() == event.id)
            .map(|(_, cmd)| cmd.clone())
    }
}

impl Drop for GlobalShortcutsBridge {
    fn drop(&mut self) {
        self.unregister_all();
    }
}

pub struct OsMediaControls {
    controls: Option<MediaControls>,
}

impl OsMediaControls {
    pub fn new(
        hwnd: Option<*mut std::ffi::c_void>,
        cmd_tx: mpsc::Sender<PlayerControlCommand>,
    ) -> Self {
        #[cfg(windows)]
        if hwnd.is_none() {
            warn!("OS MediaControls skipped: missing HWND on Windows");
            return Self { controls: None };
        }
        let config = PlatformConfig {
            dbus_name: "pear_desktop_rs",
            display_name: "Pear Desktop",
            hwnd,
        };
        let mut controls = match MediaControls::new(config) {
            Ok(c) => Some(c),
            Err(e) => {
                warn!("OS MediaControls unavailable: {:?}", e);
                None
            }
        };
        if let Some(c) = controls.as_mut()
            && let Err(e) = c.attach(move |event: MediaControlEvent| {
                let cmd = match event {
                    MediaControlEvent::Play => Some(PlayerControlCommand::Play),
                    MediaControlEvent::Pause => Some(PlayerControlCommand::Pause),
                    MediaControlEvent::Toggle => Some(PlayerControlCommand::TogglePlay),
                    MediaControlEvent::Next => Some(PlayerControlCommand::Next),
                    MediaControlEvent::Previous => Some(PlayerControlCommand::Previous),
                    MediaControlEvent::Stop => Some(PlayerControlCommand::Pause),
                    MediaControlEvent::SetPosition(pos) => {
                        Some(PlayerControlCommand::SeekTo(pos.0.as_secs_f64()))
                    }
                    _ => None,
                };
                if let Some(c) = cmd
                    && cmd_tx.try_send(c).is_err()
                {
                    warn!("OS MediaControls dropped command: channel full or closed");
                }
            })
        {
            warn!("Failed to attach OS MediaControls handler: {:?}", e);
        }
        Self { controls }
    }

    pub fn update_song(&mut self, song: &SongInfo) {
        let Some(c) = self.controls.as_mut() else {
            return;
        };
        let duration = if song.song_duration > 0.0 {
            finite_duration(song.song_duration)
        } else {
            None
        };
        let _ = c.set_metadata(MediaMetadata {
            title: Some(&song.title),
            artist: Some(&song.artist),
            album: song.album.as_deref(),
            cover_url: song.image_src.as_deref(),
            duration,
        });
    }

    pub fn update_playback(&mut self, is_playing: bool, elapsed_secs: f64) {
        let Some(c) = self.controls.as_mut() else {
            return;
        };
        let progress = finite_duration(elapsed_secs.max(0.0)).map(souvlaki::MediaPosition);
        let pb = if is_playing {
            MediaPlayback::Playing { progress }
        } else {
            MediaPlayback::Paused { progress }
        };
        let _ = c.set_playback(pb);
    }

    pub fn detach(&mut self) {
        if let Some(mut c) = self.controls.take() {
            let _ = c.detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_accelerators_into_hotkeys() {
        let hk1 = parse_accelerator("Ctrl+Shift+Right").unwrap();
        let hk2 = parse_accelerator("Alt+P").unwrap();
        let hk3 = parse_accelerator("MediaPlayPause").unwrap();
        assert_ne!(hk1.id(), hk2.id());
        assert_ne!(hk2.id(), hk3.id());
        assert!(parse_accelerator("").is_none());
        assert!(parse_accelerator("Ctrl+UnknownKey999").is_none());
    }

    #[test]
    fn invalid_accelerator_reports_shortcut_error() {
        let mut bridge = GlobalShortcutsBridge {
            manager: None,
            registered: Vec::new(),
            last_errors: Vec::new(),
        };
        let cfg = ShortcutsConfig {
            enabled: true,
            override_media_keys: false,
            global: ShortcutMapping {
                previous: "Ctrl+NotAKey".to_string(),
                play_pause: String::new(),
                next: String::new(),
            },
            local: ShortcutMapping::default(),
        };
        let errs = bridge.apply_config(&cfg);
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].action, "previous");
        assert_eq!(errs[0].accelerator, "Ctrl+NotAKey");
        assert!(errs[0].reason.contains("Invalid"));
    }
}
