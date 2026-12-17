use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

use crate::song_info::{MediaType, SongInfo};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct LastFmConfig {
    pub enabled: bool,
    pub token: Option<String>,
    pub session_key: Option<String>,
    pub api_root: String,
    pub api_key: String,
    pub secret: String,
}

impl Default for LastFmConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            token: None,
            session_key: None,
            api_root: "https://ws.audioscrobbler.com/2.0/".to_string(),
            api_key: std::env::var("LASTFM_API_KEY").unwrap_or_default(),
            secret: std::env::var("LASTFM_API_SECRET").unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ListenBrainzConfig {
    pub enabled: bool,
    pub token: Option<String>,
    pub api_root: String,
}

impl Default for ListenBrainzConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            token: None,
            api_root: "https://api.listenbrainz.org/1/submit-listens".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ScrobblersGroup {
    pub lastfm: LastFmConfig,
    pub listenbrainz: ListenBrainzConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ScrobblerConfig {
    pub enabled: bool,
    pub scrobble_other_media: bool,
    pub scrobble_percentage: u8,
    pub alternative_titles: bool,
    pub alternative_artist: bool,
    pub scrobblers: ScrobblersGroup,
}

impl Default for ScrobblerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            scrobble_other_media: false,
            scrobble_percentage: 50,
            alternative_titles: true,
            alternative_artist: true,
            scrobblers: ScrobblersGroup::default(),
        }
    }
}

/// Computes Last.fm `api_sig`: MD5(sorted_k1v1k2v2... + secret).
pub fn lastfm_api_sig(params: &BTreeMap<String, String>, secret: &str) -> String {
    let mut raw = String::new();
    for (k, v) in params {
        if k == "format" || k == "callback" {
            continue;
        }
        raw.push_str(k);
        raw.push_str(v);
    }
    raw.push_str(secret);
    format!("{:x}", md5::compute(raw.as_bytes()))
}

pub fn should_scrobble_media(song: &SongInfo, cfg: &ScrobblerConfig) -> bool {
    if !song.is_valid() || !song.song_duration.is_finite() || song.song_duration < 30.0 {
        return false;
    }
    if cfg.scrobble_other_media {
        return true;
    }
    matches!(
        song.media_type,
        MediaType::Audio | MediaType::OriginalMusicVideo
    )
}

pub fn scrobble_threshold_seconds(song_duration: f64, percentage: u8) -> f64 {
    let pct = (percentage.clamp(10, 100) as f64) / 100.0;
    (song_duration * pct).min(240.0)
}

/// Tracks scrobble progress so each track is scrobbled at most once per play.
#[derive(Debug, Default)]
pub struct ScrobbleTracker {
    current_key: Option<(String, String, String)>,
    now_playing_sent: bool,
    scrobbled: bool,
    accumulated_play_secs: f64,
    last_position: Option<f64>,
}

impl ScrobbleTracker {
    pub fn on_track_changed(&mut self, video_id: &str) {
        self.on_track_changed_with_meta(video_id, "", "");
    }

    pub fn on_track_changed_with_meta(&mut self, video_id: &str, title: &str, artist: &str) {
        let key = (video_id.to_string(), title.to_string(), artist.to_string());
        if self.current_key.as_ref() != Some(&key) {
            self.current_key = Some(key);
            self.now_playing_sent = false;
            self.scrobbled = false;
            self.accumulated_play_secs = 0.0;
            self.last_position = None;
        }
    }

    pub fn mark_now_playing_needed(&mut self) -> bool {
        if self.now_playing_sent {
            false
        } else {
            self.now_playing_sent = true;
            true
        }
    }

    /// Advances play accumulation; returns true once when scrobble threshold is reached.
    pub fn on_position(&mut self, position: f64, song: &SongInfo, cfg: &ScrobblerConfig) -> bool {
        if let Some(prev) = self.last_position
            && self.scrobbled
            && prev > 30.0
            && position < 3.0
        {
            // RepeatMode::One loops the same track without emitting VideoChanged.
            self.scrobbled = false;
            self.accumulated_play_secs = 0.0;
            self.now_playing_sent = false;
        }

        if self.scrobbled || !should_scrobble_media(song, cfg) {
            self.last_position = Some(position);
            return false;
        }
        if let Some(prev) = self.last_position {
            let delta = position - prev;
            if delta > 0.0 && delta <= 5.0 {
                self.accumulated_play_secs += delta;
            }
        }
        self.last_position = Some(position);

        let threshold = scrobble_threshold_seconds(song.song_duration, cfg.scrobble_percentage);
        if self.accumulated_play_secs >= threshold {
            self.scrobbled = true;
            true
        } else {
            false
        }
    }
}

pub fn build_listenbrainz_payload(
    listen_type: &str,
    song: &SongInfo,
    timestamp_unix: Option<u64>,
) -> serde_json::Value {
    let mut track_meta = serde_json::Map::new();
    track_meta.insert("artist_name".into(), serde_json::json!(song.artist));
    track_meta.insert("track_name".into(), serde_json::json!(song.title));
    if let Some(album) = &song.album
        && !album.is_empty()
    {
        track_meta.insert("release_name".into(), serde_json::json!(album));
    }
    if song.song_duration > 0.0 {
        track_meta.insert(
            "additional_info".into(),
            serde_json::json!({
                "duration_ms": (song.song_duration * 1000.0) as u64,
                "media_player": "Pear Desktop (Rust)",
                "origin_url": song.url,
            }),
        );
    }

    let mut entry = serde_json::Map::new();
    if let Some(ts) = timestamp_unix {
        entry.insert("listened_at".into(), serde_json::json!(ts));
    }
    entry.insert("track_metadata".into(), serde_json::Value::Object(track_meta));

    serde_json::json!({
        "listen_type": listen_type,
        "payload": [serde_json::Value::Object(entry)],
    })
}

pub struct ScrobblerClient {
    http: reqwest::Client,
}

impl ScrobblerClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub async fn send_now_playing(&self, song: &SongInfo, cfg: &ScrobblerConfig) {
        if !should_scrobble_media(song, cfg) {
            return;
        }
        if cfg.scrobblers.lastfm.enabled
            && let Some(sk) = &cfg.scrobblers.lastfm.session_key
        {
            self.lastfm_call("track.updateNowPlaying", song, &cfg.scrobblers.lastfm, sk, None)
                .await;
        }
        if cfg.scrobblers.listenbrainz.enabled
            && let Some(token) = &cfg.scrobblers.listenbrainz.token
        {
            self.listenbrainz_submit("playing_now", song, &cfg.scrobblers.listenbrainz.api_root, token, None)
                .await;
        }
    }

    pub async fn send_scrobble(&self, song: &SongInfo, cfg: &ScrobblerConfig) -> Option<(bool, String)> {
        if !should_scrobble_media(song, cfg) {
            return None;
        }
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let mut results: Vec<(bool, String)> = Vec::new();
        if cfg.scrobblers.lastfm.enabled
            && let Some(sk) = &cfg.scrobblers.lastfm.session_key
            && !sk.trim().is_empty()
        {
            let res = self
                .lastfm_call("track.scrobble", song, &cfg.scrobblers.lastfm, sk, Some(ts))
                .await;
            results.push(res);
        }
        if cfg.scrobblers.listenbrainz.enabled
            && let Some(token) = &cfg.scrobblers.listenbrainz.token
            && !token.trim().is_empty()
        {
            let res = self
                .listenbrainz_submit(
                    "single",
                    song,
                    &cfg.scrobblers.listenbrainz.api_root,
                    token,
                    Some(ts),
                )
                .await;
            results.push(res);
        }
        if results.is_empty() {
            return None;
        }
        let all_ok = results.iter().all(|(ok, _)| *ok);
        let summary = results
            .into_iter()
            .map(|(_, msg)| msg)
            .collect::<Vec<_>>()
            .join(" | ");
        Some((all_ok, summary))
    }

    pub fn lastfm_auth_url(api_key: &str, token: &str) -> String {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("api_key", api_key.trim())
            .append_pair("token", token.trim())
            .finish();
        format!("https://www.last.fm/api/auth/?{query}")
    }

    pub async fn fetch_lastfm_auth_token(&self, lfm: &LastFmConfig) -> Result<String, String> {
        if lfm.api_key.trim().is_empty() || lfm.secret.trim().is_empty() {
            return Err("Last.fm API Key and API Secret are required".to_string());
        }
        let mut params = BTreeMap::new();
        params.insert("api_key".into(), lfm.api_key.trim().to_string());
        params.insert("method".into(), "auth.getToken".to_string());
        let sig = lastfm_api_sig(&params, lfm.secret.trim());
        params.insert("api_sig".into(), sig);
        params.insert("format".into(), "json".into());

        let val = self.lastfm_signed_request(&lfm.api_root, &params).await?;
        val.get("token")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Last.fm response missing token".to_string())
    }

    pub async fn exchange_lastfm_session(
        &self,
        lfm: &LastFmConfig,
        token: &str,
    ) -> Result<String, String> {
        if lfm.api_key.trim().is_empty() || lfm.secret.trim().is_empty() {
            return Err("Last.fm API Key and API Secret are required".to_string());
        }
        if token.trim().is_empty() {
            return Err("Missing Last.fm auth token".to_string());
        }
        let mut params = BTreeMap::new();
        params.insert("api_key".into(), lfm.api_key.trim().to_string());
        params.insert("method".into(), "auth.getSession".to_string());
        params.insert("token".into(), token.trim().to_string());
        let sig = lastfm_api_sig(&params, lfm.secret.trim());
        params.insert("api_sig".into(), sig);
        params.insert("format".into(), "json".into());

        let val = self.lastfm_signed_request(&lfm.api_root, &params).await?;
        val.get("session")
            .and_then(|s| s.get("key"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Last.fm authorization not completed yet".to_string())
    }

    async fn lastfm_signed_request(
        &self,
        api_root: &str,
        params: &BTreeMap<String, String>,
    ) -> Result<serde_json::Value, String> {
        let mut resp = self
            .http
            .post(api_root)
            .form(params)
            .send()
            .await
            .map_err(|e| format!("Last.fm request failed: {e}"))?;
        let status = resp.status();
        let mut body = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("Last.fm read failed: {e}"))?
        {
            if body.len().saturating_add(chunk.len()) > 64 * 1024 {
                return Err("Last.fm response exceeded 64 KiB".to_string());
            }
            body.extend_from_slice(&chunk);
        }
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&body) {
            if let Some(err_code) = val.get("error") {
                let msg = val
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown error");
                return Err(format!("Last.fm error {err_code}: {msg}"));
            }
            if status.is_success() {
                return Ok(val);
            }
        }
        Err(format!("Last.fm HTTP {status}"))
    }

    async fn lastfm_call(
        &self,
        method: &str,
        song: &SongInfo,
        lfm: &LastFmConfig,
        session_key: &str,
        timestamp: Option<u64>,
    ) -> (bool, String) {
        if lfm.api_key.trim().is_empty() || lfm.secret.trim().is_empty() || session_key.trim().is_empty() {
            debug!("Skipping Last.fm {}: missing api_key, secret, or session_key", method);
            return (false, "Last.fm: missing credentials".to_string());
        }
        let mut params = BTreeMap::new();
        params.insert("api_key".into(), lfm.api_key.clone());
        params.insert("artist".into(), song.artist.clone());
        params.insert("method".into(), method.to_string());
        params.insert("sk".into(), session_key.to_string());
        params.insert("track".into(), song.title.clone());
        if let Some(album) = &song.album
            && !album.is_empty()
        {
            params.insert("album".into(), album.clone());
        }
        if song.song_duration > 0.0 {
            params.insert("duration".into(), (song.song_duration as u64).to_string());
        }
        if let Some(ts) = timestamp {
            params.insert("timestamp".into(), ts.to_string());
        }
        let sig = lastfm_api_sig(&params, &lfm.secret);
        params.insert("api_sig".into(), sig);
        params.insert("format".into(), "json".into());

        for attempt in 0..2 {
            match self.http.post(&lfm.api_root).form(&params).send().await {
                Ok(mut resp) if resp.status().is_success() => {
                    let mut body = Vec::new();
                    while let Ok(Some(chunk)) = resp.chunk().await {
                        if body.len().saturating_add(chunk.len()) > 64 * 1024 {
                            break;
                        }
                        body.extend_from_slice(&chunk);
                    }
                    if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&body)
                        && let Some(err_code) = val.get("error")
                    {
                        let msg = val
                            .get("message")
                            .and_then(|v| v.as_str())
                            .unwrap_or("unknown");
                        warn!(
                            "Last.fm {} API error {} ({}) for {}",
                            method, err_code, msg, song.title
                        );
                        return (false, format!("Last.fm error {err_code}: {msg}"));
                    }
                    debug!("Last.fm {} succeeded for {}", method, song.title);
                    return (true, format!("Last.fm: {}", song.title));
                }
                Ok(resp) if resp.status().is_server_error() && attempt == 0 => {
                    warn!(
                        "Last.fm {} returned {}, retrying once",
                        method,
                        resp.status()
                    );
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                Ok(resp) => {
                    warn!("Last.fm {} returned {}", method, resp.status());
                    return (false, format!("Last.fm HTTP {}", resp.status()));
                }
                Err(e) if attempt == 0 => {
                    warn!("Last.fm {} failed ({}), retrying once", method, e);
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                Err(e) => {
                    warn!("Last.fm {} failed: {}", method, e);
                    return (false, format!("Last.fm network error: {e}"));
                }
            }
        }
        (false, "Last.fm request failed".to_string())
    }

    async fn listenbrainz_submit(
        &self,
        listen_type: &str,
        song: &SongInfo,
        api_root: &str,
        token: &str,
        timestamp: Option<u64>,
    ) -> (bool, String) {
        let body = build_listenbrainz_payload(listen_type, song, timestamp);
        match self
            .http
            .post(api_root)
            .header("Authorization", format!("Token {token}"))
            .json(&body)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                debug!("ListenBrainz {} succeeded for {}", listen_type, song.title);
                (true, format!("ListenBrainz: {}", song.title))
            }
            Ok(resp) => {
                warn!("ListenBrainz {} returned {}", listen_type, resp.status());
                (false, format!("ListenBrainz HTTP {}", resp.status()))
            }
            Err(e) => {
                warn!("ListenBrainz {} failed: {}", listen_type, e);
                (false, format!("ListenBrainz network error: {e}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lastfm_signature_excludes_format_and_sorts_keys() {
        let mut params = BTreeMap::new();
        params.insert("method".into(), "track.scrobble".into());
        params.insert("api_key".into(), "abc".into());
        params.insert("track".into(), "Song".into());
        params.insert("format".into(), "json".into());
        let sig = lastfm_api_sig(&params, "sec");
        let expected = format!("{:x}", md5::compute("api_keyabcmethodtrack.scrobbletrackSongsec"));
        assert_eq!(sig, expected);
    }

    #[test]
    fn tracker_scrobbles_once_at_threshold() {
        let cfg = ScrobblerConfig {
            enabled: true,
            scrobble_percentage: 50,
            ..Default::default()
        };
        let song = SongInfo {
            title: "Track".into(),
            artist: "Artist".into(),
            video_id: "v1".into(),
            song_duration: 100.0,
            media_type: MediaType::Audio,
            ..Default::default()
        };
        let mut tracker = ScrobbleTracker::default();
        tracker.on_track_changed("v1");
        assert!(tracker.mark_now_playing_needed());
        assert!(!tracker.mark_now_playing_needed());

        let mut triggered = 0;
        for t in (0..=60).step_by(2) {
            if tracker.on_position(t as f64, &song, &cfg) {
                triggered += 1;
            }
        }
        assert_eq!(triggered, 1);
    }

    #[test]
    fn tracker_resets_and_rescrobbles_on_repeat_one_loop() {
        let cfg = ScrobblerConfig {
            enabled: true,
            scrobble_percentage: 50,
            ..Default::default()
        };
        let song = SongInfo {
            title: "Loop Track".into(),
            artist: "Artist".into(),
            video_id: "v_loop".into(),
            song_duration: 100.0,
            media_type: MediaType::Audio,
            ..Default::default()
        };
        let mut tracker = ScrobbleTracker::default();
        tracker.on_track_changed("v_loop");

        for t in (0..=98).step_by(2) {
            tracker.on_position(t as f64, &song, &cfg);
        }
        // Loop back to 0.5s after 98s (RepeatMode::One)
        let mut second_play_scrobbled = false;
        for t in (0..=60).step_by(2) {
            if tracker.on_position(t as f64 + 0.5, &song, &cfg) {
                second_play_scrobbled = true;
            }
        }
        assert!(second_play_scrobbled);
    }

    #[test]
    fn lastfm_default_contains_no_hardcoded_credentials() {
        if std::env::var("LASTFM_API_KEY").is_err() && std::env::var("LASTFM_API_SECRET").is_err() {
            let def = LastFmConfig::default();
            assert!(def.api_key.is_empty());
            assert!(def.secret.is_empty());
        }
    }
}
