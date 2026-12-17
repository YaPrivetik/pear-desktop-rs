use std::collections::HashMap;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::warn;

pub const DEFAULT_LRCLIB_API: &str = "https://lrclib.net";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncedLyricsConfig {
    pub enabled: bool,
    pub precise_timing: bool,
    pub show_lyrics_even_if_inexact: bool,
    pub show_time_codes: bool,
    pub default_text_string: String,
    pub line_effect: String,
    pub romanization: bool,
    #[serde(rename = "apiURL")]
    pub api_url: String,
}

impl Default for SyncedLyricsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            precise_timing: true,
            show_lyrics_even_if_inexact: true,
            show_time_codes: false,
            default_text_string: "♪".to_string(),
            line_effect: "fancy".to_string(),
            romanization: true,
            api_url: DEFAULT_LRCLIB_API.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub time_secs: f64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct LyricsResult {
    pub video_id: String,
    pub synced: bool,
    pub lines: Vec<LyricLine>,
    #[serde(default)]
    pub plain_lyrics: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibRecord {
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

/// Parses an LRC document supporting `[mm:ss.xx]`, `[mm:ss.xxx]`, multi-timestamps, and `[offset:ms]`.
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut offset_ms: f64 = 0.0;
    let mut entries: Vec<LyricLine> = Vec::new();

    for raw_line in lrc.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(inner) = line.strip_prefix("[offset:").and_then(|s| s.strip_suffix(']'))
            && let Ok(ms) = inner.trim().parse::<f64>()
            && ms.is_finite()
        {
            offset_ms = ms;
            continue;
        }

        let mut rest = line;
        let mut timestamps = Vec::new();
        while let Some(after_open) = rest.strip_prefix('[') {
            let Some(close_idx) = after_open.find(']') else {
                break;
            };
            let tag = &after_open[..close_idx];
            if let Some(secs) = parse_lrc_timestamp(tag) {
                timestamps.push(secs);
                rest = &after_open[close_idx + 1..];
            } else {
                // Metadata tag like [ar:Artist] or [ti:Title]
                if timestamps.is_empty() {
                    rest = &after_open[close_idx + 1..];
                    if rest.trim().is_empty() {
                        break;
                    }
                } else {
                    break;
                }
            }
        }

        let text = rest.trim().to_string();
        for ts in timestamps {
            let adjusted = (ts + offset_ms / 1000.0).max(0.0);
            entries.push(LyricLine {
                time_secs: adjusted,
                text: text.clone(),
            });
        }
    }

    entries.sort_by(|a, b| a.time_secs.total_cmp(&b.time_secs));
    entries
}

fn parse_lrc_timestamp(tag: &str) -> Option<f64> {
    let (min_str, sec_str) = tag.trim().split_once(':')?;
    let mins: f64 = min_str.parse().ok()?;
    let secs: f64 = sec_str.parse().ok()?;
    if mins.is_finite() && secs.is_finite() && mins >= 0.0 && secs >= 0.0 {
        Some(mins * 60.0 + secs)
    } else {
        None
    }
}

#[derive(Clone)]
pub struct LyricsClient {
    http: reqwest::Client,
    cache: Arc<RwLock<HashMap<String, LyricsResult>>>,
}

/// Strips common YouTube video suffixes like `(Official Video)` or `[4K]` for cleaner lyrics search.
pub fn clean_track_title(raw: &str) -> String {
    const TAGS: &[&str] = &[
        "(official music video)",
        "[official music video]",
        "(official video)",
        "[official video]",
        "(official audio)",
        "[official audio]",
        "(lyric video)",
        "[lyric video]",
        "(lyrics)",
        "[lyrics]",
        "(audio)",
        "[audio]",
        "(visualizer)",
        "[visualizer]",
        "(hd)",
        "[hd]",
        "(4k)",
        "[4k]",
    ];
    let mut s = raw.trim().to_string();
    loop {
        let lower = s.to_ascii_lowercase();
        let mut stripped = false;
        for tag in TAGS {
            if lower.ends_with(tag) {
                let new_len = s.len().saturating_sub(tag.len());
                s = s[..new_len].trim_end().to_string();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    s
}

impl LyricsClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            cache: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn fetch_lyrics(
        &self,
        video_id: &str,
        title: &str,
        artist: &str,
        album: Option<&str>,
        duration: f64,
        cfg: &SyncedLyricsConfig,
    ) -> Result<LyricsResult, String> {
        let key = format!("{}|{}|{}", cfg.api_url, artist, title);
        if let Some(cached) = self.cache.read().await.get(&key) {
            let mut copy = cached.clone();
            copy.video_id = video_id.to_string();
            return Ok(copy);
        }

        let base = cfg.api_url.trim_end_matches('/');
        let mut params = vec![
            ("track_name", title.to_string()),
            ("artist_name", artist.to_string()),
        ];
        if let Some(a) = album
            && !a.trim().is_empty()
        {
            params.push(("album_name", a.trim().to_string()));
        }
        if duration.is_finite() && duration > 0.0 {
            params.push(("duration", (duration.min(u64::MAX as f64).round() as u64).to_string()));
        }

        let resp = self
            .http
            .get(format!("{base}/api/get"))
            .query(&params)
            .send()
            .await
            .map_err(|e| format!("LRCLIB request failed: {e}"))?;

        let (record, cacheable): (Option<LrcLibRecord>, bool) = if resp.status().is_success() {
            match read_bounded_json::<LrcLibRecord>(resp, 2 * 1024 * 1024).await {
                Ok(rec) => (Some(rec), true),
                Err(e) => {
                    warn!("LRCLIB JSON decode failed: {}", e);
                    return Err(e);
                }
            }
        } else if resp.status() == reqwest::StatusCode::NOT_FOUND {
            if cfg.show_lyrics_even_if_inexact {
                let cleaned = clean_track_title(title);
                let search_title = if cleaned.is_empty() { title } else { cleaned.as_str() };
                let search_resp = self
                    .http
                    .get(format!("{base}/api/search"))
                    .query(&[("track_name", search_title), ("artist_name", artist)])
                    .send()
                    .await
                    .map_err(|e| format!("LRCLIB search failed: {e}"))?;
                if search_resp.status().is_success() {
                    match read_bounded_json::<Vec<LrcLibRecord>>(search_resp, 2 * 1024 * 1024).await
                    {
                        Ok(mut list) => (list.drain(..).next(), true),
                        Err(e) => {
                            warn!("LRCLIB search JSON decode failed: {}", e);
                            return Err(e);
                        }
                    }
                } else if search_resp.status() == reqwest::StatusCode::NOT_FOUND {
                    (None, true)
                } else {
                    return Err(format!("LRCLIB search HTTP {}", search_resp.status()));
                }
            } else {
                (None, true)
            }
        } else {
            return Err(format!("LRCLIB HTTP {}", resp.status()));
        };

        let result = match record {
            Some(rec) => {
                if let Some(synced) = rec.synced_lyrics.filter(|s| !s.trim().is_empty()) {
                    LyricsResult {
                        video_id: video_id.to_string(),
                        synced: true,
                        lines: parse_lrc(&synced),
                        plain_lyrics: rec.plain_lyrics,
                        source: Some("LRCLIB".into()),
                    }
                } else {
                    LyricsResult {
                        video_id: video_id.to_string(),
                        synced: false,
                        lines: Vec::new(),
                        plain_lyrics: rec.plain_lyrics,
                        source: Some("LRCLIB".into()),
                    }
                }
            }
            None => LyricsResult {
                video_id: video_id.to_string(),
                synced: false,
                lines: Vec::new(),
                plain_lyrics: None,
                source: None,
            },
        };

        if cacheable {
            let mut guard = self.cache.write().await;
            if guard.len() >= 128 {
                guard.clear();
            }
            guard.insert(key, result.clone());
        }
        Ok(result)
    }
}

async fn read_bounded_json<T: DeserializeOwned>(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<T, String> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err("LRCLIB response exceeded size limit".to_string());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("LRCLIB read failed: {e}"))?
    {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return Err("LRCLIB response exceeded size limit".to_string());
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|e| format!("LRCLIB JSON decode failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multi_timestamp_and_offset_lrc() {
        let lrc = "\
[ar:Tester]
[offset:500]
[00:10.00]First line
[00:12.50][00:25.00]Chorus line
[00:15.125]Third";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 4);
        assert!((lines[0].time_secs - 10.5).abs() < 1e-6);
        assert_eq!(lines[0].text, "First line");
        assert!((lines[1].time_secs - 13.0).abs() < 1e-6);
        assert_eq!(lines[1].text, "Chorus line");
        assert!((lines[2].time_secs - 15.625).abs() < 1e-6);
        assert!((lines[3].time_secs - 25.5).abs() < 1e-6);
    }

    #[test]
    fn clean_track_title_strips_youtube_video_suffixes() {
        assert_eq!(
            clean_track_title("Midnight City (Official Video) [4K]"),
            "Midnight City"
        );
        assert_eq!(
            clean_track_title("Song Name (Lyric Video)"),
            "Song Name"
        );
        assert_eq!(
            clean_track_title("Normal Song (Live at Wembley)"),
            "Normal Song (Live at Wembley)"
        );
    }
}
