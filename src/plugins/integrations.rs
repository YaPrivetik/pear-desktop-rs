use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::song_info::SongInfo;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct TunaObsConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
}

impl Default for TunaObsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            host: "127.0.0.1".to_string(),
            port: 1608,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct LumiaStreamConfig {
    pub enabled: bool,
    pub endpoint: String,
}

impl Default for LumiaStreamConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoint: "http://127.0.0.1:39231".to_string(),
        }
    }
}

pub fn build_tuna_payload(song: &SongInfo, is_playing: bool, elapsed: f64) -> serde_json::Value {
    let safe_elapsed_ms = if elapsed.is_finite() {
        (elapsed.max(0.0) * 1000.0).min(u64::MAX as f64) as u64
    } else {
        0
    };
    let safe_duration_ms = if song.song_duration.is_finite() {
        (song.song_duration.max(0.0) * 1000.0).min(u64::MAX as f64) as u64
    } else {
        0
    };
    serde_json::json!({
        "data": {
            "cover": song.image_src.as_deref().unwrap_or(""),
            "title": song.title,
            "artists": [song.artist],
            "status": if is_playing { "playing" } else { "stopped" },
            "progress": safe_elapsed_ms,
            "duration": safe_duration_ms,
            "album": song.album.as_deref().unwrap_or(""),
            "lyrics": "",
        },
        "hostname": "Pear Desktop",
        "date": chrono_timestamp_secs(),
    })
}

pub fn build_lumiastream_payload(song: &SongInfo, is_playing: bool) -> serde_json::Value {
    serde_json::json!({
        "origin": "pear-desktop-rs",
        "data": {
            "isPlaying": is_playing,
            "title": song.title,
            "artist": song.artist,
            "album": song.album,
            "cover": song.image_src,
            "videoId": song.video_id,
            "duration": song.song_duration,
        }
    })
}

fn chrono_timestamp_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub async fn push_tuna_obs(
    http: &reqwest::Client,
    cfg: &TunaObsConfig,
    song: &SongInfo,
    is_playing: bool,
    elapsed: f64,
) -> bool {
    let url = format!("http://{}:{}/", cfg.host, cfg.port);
    let payload = build_tuna_payload(song, is_playing, elapsed);
    match http
        .post(&url)
        .timeout(std::time::Duration::from_secs(2))
        .json(&payload)
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => true,
        Ok(resp) => {
            debug!("Tuna OBS HTTP {} ({})", resp.status(), url);
            false
        }
        Err(e) => {
            debug!("Tuna OBS push skipped/failed ({}): {}", url, e);
            false
        }
    }
}

pub async fn push_lumiastream(
    http: &reqwest::Client,
    cfg: &LumiaStreamConfig,
    song: &SongInfo,
    is_playing: bool,
) -> bool {
    let url = cfg.endpoint.trim_end_matches('/');
    let payload = build_lumiastream_payload(song, is_playing);
    match http
        .post(url)
        .timeout(std::time::Duration::from_secs(2))
        .json(&payload)
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => true,
        Ok(resp) => {
            debug!("Lumia Stream HTTP {} ({})", resp.status(), url);
            false
        }
        Err(e) => {
            debug!("Lumia Stream push skipped/failed ({}): {}", url, e);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tuna_and_lumia_payloads_match_expected_fields() {
        let song = SongInfo {
            title: "Midnight".into(),
            artist: "Synthwave".into(),
            album: Some("Neon".into()),
            song_duration: 210.0,
            video_id: "abc".into(),
            ..Default::default()
        };
        let tuna = build_tuna_payload(&song, true, 12.5);
        assert_eq!(tuna["data"]["status"], "playing");
        assert_eq!(tuna["data"]["progress"], 12500);
        assert_eq!(tuna["data"]["duration"], 210000);

        let lumia = build_lumiastream_payload(&song, false);
        assert_eq!(lumia["data"]["isPlaying"], false);
        assert_eq!(lumia["data"]["title"], "Midnight");
    }
}
