use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, broadcast};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MediaType {
    #[default]
    Audio,
    OriginalMusicVideo,
    UserGeneratedContent,
    PodcastEpisode,
    OtherVideo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RepeatMode {
    #[default]
    None,
    All,
    One,
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            Self::None => Self::All,
            Self::All => Self::One,
            Self::One => Self::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LikeState {
    #[default]
    Indifferent,
    Like,
    Dislike,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SongInfo {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternative_title: Option<String>,
    pub artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist_url: Option<String>,
    #[serde(default)]
    pub views: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_src: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_paused: Option<bool>,
    #[serde(default)]
    pub song_duration: f64,
    #[serde(default)]
    pub elapsed_seconds: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default)]
    pub video_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_id: Option<String>,
    #[serde(default)]
    pub media_type: MediaType,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl SongInfo {
    pub fn is_valid(&self) -> bool {
        !self.video_id.trim().is_empty() || !self.title.trim().is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub index: usize,
    pub title: String,
    pub artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_id: Option<String>,
    #[serde(default)]
    pub selected: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VolumeState {
    pub state: u8,
    pub is_muted: bool,
}

impl Default for VolumeState {
    fn default() -> Self {
        Self {
            state: 100,
            is_muted: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlayerState {
    pub current_song: Option<SongInfo>,
    pub is_playing: bool,
    pub elapsed_seconds: f64,
    pub volume: VolumeState,
    pub repeat_mode: RepeatMode,
    pub shuffle: bool,
    pub like_state: LikeState,
    pub queue: Vec<QueueItem>,
    pub current_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PlayerEvent {
    VideoChanged {
        song: Box<SongInfo>,
    },
    PlayerStateChanged {
        #[serde(rename = "isPlaying")]
        is_playing: bool,
        position: f64,
    },
    PositionChanged {
        position: f64,
    },
    VolumeChanged {
        volume: u8,
        muted: bool,
    },
    RepeatChanged {
        mode: RepeatMode,
    },
    ShuffleChanged {
        shuffle: bool,
    },
    LikeStateChanged {
        state: LikeState,
    },
    QueueChanged {
        items: Vec<QueueItem>,
    },
}

/// Shared, lock-friendly player state + broadcast bus for zero-polling subscribers.
#[derive(Debug, Clone)]
pub struct SharedPlayerState {
    state: Arc<RwLock<PlayerState>>,
    events_tx: broadcast::Sender<PlayerEvent>,
}

impl Default for SharedPlayerState {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedPlayerState {
    pub fn new() -> Self {
        let (events_tx, _) = broadcast::channel(128);
        Self {
            state: Arc::new(RwLock::new(PlayerState::default())),
            events_tx,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<PlayerEvent> {
        self.events_tx.subscribe()
    }

    pub async fn snapshot(&self) -> PlayerState {
        self.state.read().await.clone()
    }

    pub async fn update_song(&self, mut song: SongInfo) -> bool {
        if song.title.is_empty() && song.video_id.is_empty() {
            return false;
        }
        song.title = cleanup_name(&song.title);
        song.artist = cleanup_name(&song.artist);

        let mut guard = self.state.write().await;
        let changed = guard
            .current_song
            .as_ref()
            .is_none_or(|prev| {
                prev.video_id != song.video_id
                    || prev.title != song.title
                    || prev.artist != song.artist
            });

        if let Some(paused) = song.is_paused {
            guard.is_playing = !paused;
        }
        if changed {
            guard.elapsed_seconds = song.elapsed_seconds.max(0.0);
        } else if song.elapsed_seconds > 0.0 {
            guard.elapsed_seconds = song.elapsed_seconds;
        }
        if let Some(url) = &song.url
            && !url.is_empty()
        {
            guard.current_url = url.clone();
        }
        guard.current_song = Some(song.clone());
        drop(guard);

        if changed {
            let _ = self
                .events_tx
                .send(PlayerEvent::VideoChanged { song: Box::new(song) });
        }
        changed
    }

    pub async fn update_playback(&self, is_playing: bool, position: Option<f64>) {
        let mut guard = self.state.write().await;
        let state_changed = guard.is_playing != is_playing;
        guard.is_playing = is_playing;
        if let Some(pos) = position {
            guard.elapsed_seconds = pos;
        }
        if let Some(song) = guard.current_song.as_mut() {
            song.is_paused = Some(!is_playing);
            if let Some(pos) = position {
                song.elapsed_seconds = pos;
            }
        }
        let pos = guard.elapsed_seconds;
        drop(guard);

        if state_changed {
            let _ = self.events_tx.send(PlayerEvent::PlayerStateChanged {
                is_playing,
                position: pos,
            });
        }
    }

    pub async fn update_position(&self, position: f64) {
        let mut guard = self.state.write().await;
        guard.elapsed_seconds = position;
        if let Some(song) = guard.current_song.as_mut() {
            song.elapsed_seconds = position;
        }
        drop(guard);
        let _ = self
            .events_tx
            .send(PlayerEvent::PositionChanged { position });
    }

    pub async fn update_volume(&self, volume: VolumeState) {
        let mut guard = self.state.write().await;
        if guard.volume == volume {
            return;
        }
        guard.volume = volume;
        drop(guard);
        let _ = self.events_tx.send(PlayerEvent::VolumeChanged {
            volume: volume.state,
            muted: volume.is_muted,
        });
    }

    pub async fn update_repeat(&self, mode: RepeatMode) {
        let mut guard = self.state.write().await;
        if guard.repeat_mode == mode {
            return;
        }
        guard.repeat_mode = mode;
        drop(guard);
        let _ = self.events_tx.send(PlayerEvent::RepeatChanged { mode });
    }

    pub async fn update_shuffle(&self, shuffle: bool) {
        let mut guard = self.state.write().await;
        if guard.shuffle == shuffle {
            return;
        }
        guard.shuffle = shuffle;
        drop(guard);
        let _ = self.events_tx.send(PlayerEvent::ShuffleChanged { shuffle });
    }

    pub async fn update_like_state(&self, like_state: LikeState) {
        let mut guard = self.state.write().await;
        if guard.like_state == like_state {
            return;
        }
        guard.like_state = like_state;
        drop(guard);
        let _ = self
            .events_tx
            .send(PlayerEvent::LikeStateChanged { state: like_state });
    }

    pub async fn update_queue(&self, items: Vec<QueueItem>) {
        let mut guard = self.state.write().await;
        if guard.queue == items {
            return;
        }
        guard.queue = items.clone();
        drop(guard);
        let _ = self.events_tx.send(PlayerEvent::QueueChanged { items });
    }
}

/// Normalizes track / artist names (matches pear-desktop's cleanupName behavior).
pub fn cleanup_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut cleaned = trimmed
        .replace('\u{00A0}', " ")
        .replace('\u{200B}', "");
    for suffix in [" - Topic", " (Official Audio)", " (Official Video)", " [Official Audio]"] {
        if let Some(stripped) = cleaned.strip_suffix(suffix) {
            cleaned = stripped.to_string();
        }
    }
    cleaned.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn shared_state_emits_only_on_meaningful_changes() {
        let shared = SharedPlayerState::new();
        let mut rx = shared.subscribe();

        let song = SongInfo {
            title: "Test Song (Official Audio)".into(),
            artist: "Test Artist - Topic".into(),
            video_id: "vid123".into(),
            song_duration: 180.0,
            is_paused: Some(false),
            ..Default::default()
        };

        assert!(shared.update_song(song.clone()).await);
        // Duplicate update should not emit another VideoChanged event
        assert!(!shared.update_song(song).await);

        let evt = rx.recv().await.unwrap();
        match evt {
            PlayerEvent::VideoChanged { song } => {
                assert_eq!(song.title, "Test Song");
                assert_eq!(song.artist, "Test Artist");
            }
            other => panic!("unexpected event: {:?}", other),
        }
    }

    #[tokio::test]
    async fn update_song_resets_elapsed_seconds_on_track_change() {
        let shared = SharedPlayerState::new();
        shared
            .update_song(SongInfo {
                title: "First".into(),
                artist: "Artist".into(),
                video_id: "v1".into(),
                elapsed_seconds: 215.4,
                song_duration: 220.0,
                ..Default::default()
            })
            .await;
        assert!((shared.snapshot().await.elapsed_seconds - 215.4).abs() < 1e-6);

        shared
            .update_song(SongInfo {
                title: "Second".into(),
                artist: "Artist".into(),
                video_id: "v2".into(),
                elapsed_seconds: 0.0,
                song_duration: 180.0,
                ..Default::default()
            })
            .await;
        assert_eq!(shared.snapshot().await.elapsed_seconds, 0.0);
    }

    #[test]
    fn repeat_mode_cycles_correctly() {
        assert_eq!(RepeatMode::None.next(), RepeatMode::All);
        assert_eq!(RepeatMode::All.next(), RepeatMode::One);
        assert_eq!(RepeatMode::One.next(), RepeatMode::None);
    }
}
