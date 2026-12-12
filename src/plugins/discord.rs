use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tracing::{debug, info, warn};

use crate::song_info::SongInfo;

pub const DISCORD_CLIENT_ID: &str = "463151177836658699";
pub const GITHUB_URL: &str = "https://github.com/YaPrivetik/pear-desktop-rs";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[repr(u8)]
pub enum StatusDisplayType {
    Name = 0,
    State = 1,
    #[default]
    Details = 2,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DiscordPluginConfig {
    pub enabled: bool,
    pub auto_reconnect: bool,
    pub activity_timeout_enabled: bool,
    pub activity_timeout_time: u64,
    #[serde(rename = "playOnYouTubeMusic")]
    pub play_on_youtube_music: bool,
    #[serde(rename = "hideGitHubButton")]
    pub hide_github_button: bool,
    pub hide_duration_left: bool,
    pub status_display_type: u8,
}

impl Default for DiscordPluginConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_reconnect: true,
            activity_timeout_enabled: true,
            activity_timeout_time: 10 * 60 * 1000,
            play_on_youtube_music: true,
            hide_github_button: false,
            hide_duration_left: false,
            status_display_type: StatusDisplayType::Details as u8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum IpcOpcode {
    Handshake = 0,
    Frame = 1,
    Close = 2,
    Ping = 3,
    Pong = 4,
}

/// Encodes a Discord RPC IPC frame: `[opcode: u32 LE][length: u32 LE][utf8 json]`.
pub fn encode_ipc_frame(opcode: IpcOpcode, payload: &serde_json::Value) -> Vec<u8> {
    let body = serde_json::to_vec(payload).unwrap_or_default();
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&(opcode as u32).to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// Decodes a Discord RPC IPC frame header + JSON payload.
pub fn decode_ipc_frame(bytes: &[u8]) -> Option<(u32, serde_json::Value)> {
    if bytes.len() < 8 {
        return None;
    }
    let opcode = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
    let len = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if bytes.len() < 8 + len {
        return None;
    }
    let val = serde_json::from_slice(&bytes[8..8 + len]).ok()?;
    Some((opcode, val))
}

pub fn build_handshake_payload(client_id: &str) -> serde_json::Value {
    serde_json::json!({
        "v": 1,
        "client_id": client_id,
    })
}

pub fn build_set_activity_payload(
    song: Option<&SongInfo>,
    is_playing: bool,
    elapsed_seconds: f64,
    cfg: &DiscordPluginConfig,
    nonce: u64,
) -> serde_json::Value {
    let pid = std::process::id();
    let Some(song) = song else {
        return serde_json::json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": pid, "activity": serde_json::Value::Null },
            "nonce": nonce.to_string(),
        });
    };

    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);

    let mut activity = serde_json::Map::new();
    // Discord ActivityType::Listening = 2
    activity.insert("type".to_string(), serde_json::json!(2));
    activity.insert(
        "details".to_string(),
        serde_json::json!(truncate_discord_field(&song.title, 128)),
    );
    let state_text = if song.artist.is_empty() {
        "YouTube Music".to_string()
    } else {
        truncate_discord_field(&song.artist, 128)
    };
    activity.insert("state".to_string(), serde_json::json!(state_text));
    activity.insert(
        "status_display_type".to_string(),
        serde_json::json!(cfg.status_display_type),
    );

    if is_playing && !cfg.hide_duration_left && song.song_duration > 0.0 {
        let start = (now_secs - elapsed_seconds.max(0.0)).max(0.0) as u64;
        let end = start + (song.song_duration.max(1.0) as u64);
        activity.insert(
            "timestamps".to_string(),
            serde_json::json!({ "start": start, "end": end }),
        );
    }

    let mut assets = serde_json::Map::new();
    let large_image = song
        .image_src
        .as_deref()
        .filter(|s| s.starts_with("http"))
        .unwrap_or("youtube_music");
    assets.insert("large_image".to_string(), serde_json::json!(large_image));
    if let Some(album) = &song.album
        && !album.is_empty()
    {
        assets.insert(
            "large_text".to_string(),
            serde_json::json!(truncate_discord_field(album, 128)),
        );
    }
    assets.insert(
        "small_image".to_string(),
        serde_json::json!(if is_playing { "play" } else { "pause" }),
    );
    assets.insert(
        "small_text".to_string(),
        serde_json::json!(if is_playing { "Playing" } else { "Paused" }),
    );
    activity.insert("assets".to_string(), serde_json::Value::Object(assets));

    let mut buttons = Vec::new();
    if cfg.play_on_youtube_music {
        let target_url = song
            .url
            .clone()
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| format!("https://music.youtube.com/watch?v={}", song.video_id));
        if !target_url.is_empty() {
            buttons.push(serde_json::json!({
                "label": "Play on YouTube Music",
                "url": target_url,
            }));
        }
    }
    if !cfg.hide_github_button {
        buttons.push(serde_json::json!({
            "label": "View App On GitHub",
            "url": GITHUB_URL,
        }));
    }
    if !buttons.is_empty() {
        activity.insert("buttons".to_string(), serde_json::Value::Array(buttons));
    }

    serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": serde_json::Value::Object(activity),
        },
        "nonce": nonce.to_string(),
    })
}

fn truncate_discord_field(input: &str, max_chars: usize) -> String {
    let trimmed = input.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub struct DiscordClient {
    nonce: u64,
    #[cfg(windows)]
    pipe: Option<tokio::net::windows::named_pipe::NamedPipeClient>,
    #[cfg(not(windows))]
    stream: Option<tokio::net::UnixStream>,
}

impl Default for DiscordClient {
    fn default() -> Self {
        Self::new()
    }
}

impl DiscordClient {
    pub fn new() -> Self {
        Self {
            nonce: 1,
            #[cfg(windows)]
            pipe: None,
            #[cfg(not(windows))]
            stream: None,
        }
    }

    pub fn is_connected(&self) -> bool {
        #[cfg(windows)]
        {
            self.pipe.is_some()
        }
        #[cfg(not(windows))]
        {
            self.stream.is_some()
        }
    }

    pub fn disconnect(&mut self) {
        #[cfg(windows)]
        {
            self.pipe = None;
        }
        #[cfg(not(windows))]
        {
            self.stream = None;
        }
    }

    pub async fn connect(&mut self) -> Result<(), String> {
        #[cfg(windows)]
        {
            use tokio::net::windows::named_pipe::ClientOptions;
            for i in 0..10 {
                let path = format!(r"\\.\pipe\discord-ipc-{i}");
                if let Ok(mut client) = ClientOptions::new().open(&path) {
                    let hs = encode_ipc_frame(
                        IpcOpcode::Handshake,
                        &build_handshake_payload(DISCORD_CLIENT_ID),
                    );
                    if client.write_all(&hs).await.is_ok() {
                        let mut buf = [0u8; 4096];
                        if let Ok(Ok(read_bytes)) = tokio::time::timeout(
                            std::time::Duration::from_secs(2),
                            client.read(&mut buf),
                        )
                        .await
                            && read_bytes >= 8
                            && decode_ipc_frame(&buf[..read_bytes])
                                .is_some_and(|(op, _)| op != IpcOpcode::Close as u32)
                        {
                            info!("Connected to Discord IPC pipe {}", path);
                            self.pipe = Some(client);
                            return Ok(());
                        }
                    }
                }
            }
            Err("Discord IPC named pipe not found".to_string())
        }

        #[cfg(not(windows))]
        {
            let mut dirs = Vec::new();
            for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
                if let Ok(val) = std::env::var(var) {
                    dirs.push(val);
                }
            }
            dirs.push("/tmp".to_string());
            for dir in dirs {
                for i in 0..10 {
                    let path = format!("{}/discord-ipc-{}", dir.trim_end_matches('/'), i);
                    if let Ok(mut stream) = tokio::net::UnixStream::connect(&path).await {
                        let hs = encode_ipc_frame(
                            IpcOpcode::Handshake,
                            &build_handshake_payload(DISCORD_CLIENT_ID),
                        );
                        if stream.write_all(&hs).await.is_ok() {
                            let mut buf = [0u8; 4096];
                            if let Ok(Ok(n)) = tokio::time::timeout(
                                std::time::Duration::from_secs(2),
                                stream.read(&mut buf),
                            )
                            .await
                                && n >= 8
                            {
                                info!("Connected to Discord IPC socket {}", path);
                                self.stream = Some(stream);
                                return Ok(());
                            }
                        }
                    }
                }
            }
            Err("Discord IPC socket not found".to_string())
        }
    }

    pub async fn send_activity(
        &mut self,
        song: Option<&SongInfo>,
        is_playing: bool,
        elapsed_seconds: f64,
        cfg: &DiscordPluginConfig,
    ) -> Result<(), String> {
        if !self.is_connected() {
            self.connect().await?;
        }
        self.nonce += 1;
        let payload =
            build_set_activity_payload(song, is_playing, elapsed_seconds, cfg, self.nonce);
        let frame = encode_ipc_frame(IpcOpcode::Frame, &payload);

        #[cfg(windows)]
        let io_res = if let Some(pipe) = self.pipe.as_mut() {
            let res = pipe.write_all(&frame).await;
            if res.is_ok() {
                let mut drain = [0u8; 4096];
                let _ = tokio::time::timeout(
                    std::time::Duration::from_millis(60),
                    pipe.read(&mut drain),
                )
                .await;
            }
            res
        } else {
            return Err("not connected".into());
        };

        #[cfg(not(windows))]
        let io_res = if let Some(stream) = self.stream.as_mut() {
            let res = stream.write_all(&frame).await;
            if res.is_ok() {
                let mut drain = [0u8; 4096];
                let _ = tokio::time::timeout(
                    std::time::Duration::from_millis(60),
                    stream.read(&mut drain),
                )
                .await;
            }
            res
        } else {
            return Err("not connected".into());
        };

        if let Err(e) = io_res {
            warn!("Discord IPC write error: {}", e);
            self.disconnect();
            return Err(e.to_string());
        }
        debug!("Updated Discord Rich Presence (playing={})", is_playing);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_frame_roundtrip() {
        let payload = build_handshake_payload(DISCORD_CLIENT_ID);
        let encoded = encode_ipc_frame(IpcOpcode::Handshake, &payload);
        let (op, decoded) = decode_ipc_frame(&encoded).unwrap();
        assert_eq!(op, 0);
        assert_eq!(decoded["client_id"], DISCORD_CLIENT_ID);
        assert_eq!(decoded["v"], 1);
    }

    #[test]
    fn activity_payload_includes_listening_type_and_buttons() {
        let song = SongInfo {
            title: "Bohemian Rhapsody".into(),
            artist: "Queen".into(),
            album: Some("A Night at the Opera".into()),
            video_id: "fJ9rUzIMcZQ".into(),
            song_duration: 354.0,
            image_src: Some("https://lh3.googleusercontent.com/cover".into()),
            ..Default::default()
        };
        let cfg = DiscordPluginConfig {
            enabled: true,
            ..Default::default()
        };
        let payload = build_set_activity_payload(Some(&song), true, 42.0, &cfg, 7);
        assert_eq!(payload["cmd"], "SET_ACTIVITY");
        let act = &payload["args"]["activity"];
        assert_eq!(act["type"], 2);
        assert_eq!(act["details"], "Bohemian Rhapsody");
        assert_eq!(act["state"], "Queen");
        assert!(act["timestamps"]["start"].is_u64());
        assert_eq!(act["buttons"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn clear_activity_sends_null() {
        let cfg = DiscordPluginConfig::default();
        let payload = build_set_activity_payload(None, false, 0.0, &cfg, 3);
        assert!(payload["args"]["activity"].is_null());
    }
}
