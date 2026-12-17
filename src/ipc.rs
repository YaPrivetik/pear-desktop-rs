use serde::{Deserialize, Serialize};

use crate::song_info::{LikeState, QueueItem, RepeatMode, SongInfo, VolumeState};

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FrontendMessage {
    BridgeReady {
        url: String,
        #[serde(default)]
        plugins_loaded: usize,
    },
    UrlChanged {
        url: String,
    },
    SongInfoUpdate {
        song: SongInfo,
    },
    TimeUpdate {
        elapsed: f64,
    },
    PlaybackStateUpdate {
        #[serde(rename = "isPlaying")]
        is_playing: bool,
        #[serde(default)]
        elapsed: Option<f64>,
    },
    VolumeUpdate {
        volume: VolumeState,
    },
    QueueUpdate {
        items: Vec<QueueItem>,
    },
    LikeStateUpdate {
        state: LikeState,
    },
    RepeatModeUpdate {
        mode: RepeatMode,
    },
    ShuffleUpdate {
        shuffle: bool,
    },
    RequestInitState,
    SetAppOption {
        key: String,
        value: serde_json::Value,
    },
    SetPluginEnabled {
        plugin_id: String,
        enabled: bool,
    },
    UpdatePluginConfig {
        plugin_id: String,
        patch: serde_json::Value,
    },
    AddThemeFile,
    RemoveThemeFile {
        path: String,
    },
    OpenExternal {
        url: String,
    },
    SponsorBlockLookup {
        video_id: String,
    },
    LyricsLookup {
        title: String,
        artist: String,
        #[serde(default)]
        album: Option<String>,
        #[serde(default)]
        duration: f64,
        video_id: String,
    },
    DownloadSong {
        video_id: String,
        title: String,
        artist: String,
    },
    PickDownloadFolder,
    CancelDownload {
        video_id: String,
    },
    LastFmStartAuth,
    LastFmFinishAuth,
    CopyApiToken {
        #[serde(default)]
        client_id: Option<String>,
    },
    RevokeApiClient {
        client_id: String,
    },
    ClearApiClients,
    CopyText {
        text: String,
    },
    SetMiniPlayer {
        enabled: bool,
    },
    RequestHistory {
        #[serde(default)]
        query: Option<String>,
        #[serde(default)]
        limit: Option<usize>,
    },
    ExportHistory {
        format: String,
    },
    ClearHistory,
    CheckForUpdates,
    InstallUpdate {
        download_url: String,
    },
    SmokeTestReport {
        passed: bool,
        details: serde_json::Value,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "action", content = "payload", rename_all = "camelCase")]
pub enum PlayerControlCommand {
    Play,
    Pause,
    TogglePlay,
    Next,
    Previous,
    SeekTo(f64),
    SetVolume(u8),
    ToggleMute,
    Like,
    Dislike,
    Shuffle,
    SwitchRepeat(Option<RepeatMode>),
    GoBack,
    GoForward,
    SetFullscreen(bool),
    PlayQueueIndex(usize),
    AddToQueue {
        video_id: String,
        #[serde(default)]
        insert_next: bool,
    },
    RemoveFromQueue(usize),
    Search(String),
    Navigate(String),
    PlayPlaylist(String),
    Reload,
    ForceReload,
    OpenSettings,
    SyncConfig,
    InjectThemes,
    RunSmokeCheck,
}

impl PlayerControlCommand {
    /// Builds a safe JS invocation targeting `window.__PEAR_CONTROL__`.
    pub fn to_js(&self) -> Option<String> {
        let call = match self {
            Self::Play => "play()".to_string(),
            Self::Pause => "pause()".to_string(),
            Self::TogglePlay => "togglePlay()".to_string(),
            Self::Next => "next()".to_string(),
            Self::Previous => "previous()".to_string(),
            Self::SeekTo(sec) => format!("seekTo({})", if sec.is_finite() { *sec } else { 0.0 }),
            Self::SetVolume(vol) => format!("setVolume({})", (*vol).min(100)),
            Self::ToggleMute => "toggleMute()".to_string(),
            Self::Like => "like()".to_string(),
            Self::Dislike => "dislike()".to_string(),
            Self::Shuffle => "shuffle()".to_string(),
            Self::SwitchRepeat(mode) => {
                let arg = serde_json::to_string(mode).unwrap_or_else(|_| "null".into());
                format!("switchRepeat({arg})")
            }
            Self::GoBack => "goBack()".to_string(),
            Self::GoForward => "goForward()".to_string(),
            Self::SetFullscreen(fs) => format!("setFullscreen({fs})"),
            Self::PlayQueueIndex(idx) => format!("playQueueIndex({idx})"),
            Self::AddToQueue {
                video_id,
                insert_next,
            } => {
                let vid = serde_json::to_string(video_id).unwrap_or_else(|_| "\"\"".into());
                format!("addToQueue({vid}, {insert_next})")
            }
            Self::RemoveFromQueue(idx) => format!("removeFromQueue({idx})"),
            Self::Search(query) => {
                let q = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".into());
                format!("search({q})")
            }
            Self::Navigate(url) => {
                let u = serde_json::to_string(url).unwrap_or_else(|_| "\"\"".into());
                format!("navigate({u})")
            }
            Self::PlayPlaylist(id) => {
                let pid = serde_json::to_string(id).unwrap_or_else(|_| "\"\"".into());
                format!("playPlaylist({pid})")
            }
            Self::OpenSettings => "openSettings()".to_string(),
            Self::RunSmokeCheck => "runSmokeCheck()".to_string(),
            Self::Reload
            | Self::ForceReload
            | Self::SyncConfig
            | Self::InjectThemes => return None,
        };
        Some(format!(
            "if (window.__PEAR_CONTROL__ && typeof window.__PEAR_CONTROL__.{method_name} === 'function') {{ window.__PEAR_CONTROL__.{call}; }}",
            method_name = call.split('(').next().unwrap_or("")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_frontend_ipc_messages() {
        let msg: FrontendMessage = serde_json::from_str(
            r#"{"type":"playbackStateUpdate","isPlaying":true,"elapsed":12.5}"#,
        )
        .unwrap();
        match msg {
            FrontendMessage::PlaybackStateUpdate { is_playing, elapsed } => {
                assert!(is_playing);
                assert_eq!(elapsed, Some(12.5));
            }
            _ => panic!("unexpected variant"),
        }

        let toggle: FrontendMessage = serde_json::from_str(
            r#"{"type":"setPluginEnabled","plugin_id":"discord","enabled":true}"#,
        )
        .unwrap();
        match toggle {
            FrontendMessage::SetPluginEnabled { plugin_id, enabled } => {
                assert_eq!(plugin_id, "discord");
                assert!(enabled);
            }
            _ => panic!("unexpected variant"),
        }

        let hist: FrontendMessage = serde_json::from_str(
            r#"{"type":"requestHistory","query":"rock","limit":50}"#,
        )
        .unwrap();
        match hist {
            FrontendMessage::RequestHistory { query, limit } => {
                assert_eq!(query.as_deref(), Some("rock"));
                assert_eq!(limit, Some(50));
            }
            _ => panic!("unexpected variant"),
        }

        let mini: FrontendMessage =
            serde_json::from_str(r#"{"type":"setMiniPlayer","enabled":true}"#).unwrap();
        assert!(matches!(mini, FrontendMessage::SetMiniPlayer { enabled: true }));

        let cancel: FrontendMessage =
            serde_json::from_str(r#"{"type":"cancelDownload","video_id":"abc123"}"#).unwrap();
        assert!(matches!(cancel, FrontendMessage::CancelDownload { video_id } if video_id == "abc123"));
    }

    #[test]
    fn command_js_escapes_strings_safely() {
        let js = PlayerControlCommand::Search("rock \"90s\"\n;alert(1)".into())
            .to_js()
            .unwrap();
        assert!(js.contains("window.__PEAR_CONTROL__.search("));
        assert!(!js.contains("\n;alert(1)"));
    }
}
