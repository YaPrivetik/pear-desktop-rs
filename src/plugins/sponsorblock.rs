use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::debug;

pub const DEFAULT_SPONSORBLOCK_API: &str = "https://sponsor.ajay.app";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SponsorBlockConfig {
    pub enabled: bool,
    #[serde(rename = "apiURL")]
    pub api_url: String,
    pub categories: Vec<String>,
    pub auto_skip: bool,
    pub show_skip_toast: bool,
}

impl Default for SponsorBlockConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            api_url: DEFAULT_SPONSORBLOCK_API.to_string(),
            categories: vec![
                "sponsor".into(),
                "intro".into(),
                "outro".into(),
                "interaction".into(),
                "selfpromo".into(),
                "music_offtopic".into(),
            ],
            auto_skip: true,
            show_skip_toast: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SkipSegment {
    pub segment: (f64, f64),
    pub category: String,
    #[serde(rename = "UUID")]
    pub uuid: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MergedSegment {
    pub start: f64,
    pub end: f64,
    pub category: String,
}

/// Sorts segments chronologically and merges overlapping ranges (matching pear-desktop).
pub fn sort_and_merge_segments(raw: &[SkipSegment]) -> Vec<MergedSegment> {
    if raw.is_empty() {
        return Vec::new();
    }
    let mut items: Vec<MergedSegment> = raw
        .iter()
        .filter(|s| s.segment.1 > s.segment.0 && s.segment.0.is_finite() && s.segment.1.is_finite())
        .map(|s| MergedSegment {
            start: s.segment.0,
            end: s.segment.1,
            category: s.category.clone(),
        })
        .collect();

    items.sort_by(|a, b| a.start.total_cmp(&b.start).then_with(|| a.end.total_cmp(&b.end)));

    let mut merged: Vec<MergedSegment> = Vec::with_capacity(items.len());
    for seg in items {
        if let Some(last) = merged.last_mut()
            && seg.start <= last.end
        {
            if seg.end > last.end {
                last.end = seg.end;
            }
            continue;
        }
        merged.push(seg);
    }
    merged
}

#[derive(Clone)]
pub struct SponsorBlockClient {
    http: reqwest::Client,
    cache: Arc<RwLock<HashMap<String, Vec<MergedSegment>>>>,
}

impl SponsorBlockClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            cache: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn fetch_segments(
        &self,
        video_id: &str,
        cfg: &SponsorBlockConfig,
    ) -> Result<Vec<MergedSegment>, String> {
        let vid = video_id.trim();
        if vid.is_empty() {
            return Ok(Vec::new());
        }

        let mut sorted_cats = cfg.categories.clone();
        sorted_cats.sort();
        sorted_cats.dedup();
        let cache_key = format!(
            "{}|{}|{}",
            vid,
            cfg.api_url.trim().trim_end_matches('/'),
            sorted_cats.join(",")
        );
        if let Some(cached) = self.cache.read().await.get(&cache_key) {
            return Ok(cached.clone());
        }

        let base = cfg.api_url.trim_end_matches('/');
        let categories_json =
            serde_json::to_string(&cfg.categories).unwrap_or_else(|_| "[\"sponsor\"]".into());
        let url = format!("{base}/api/skipSegments");

        let resp = self
            .http
            .get(&url)
            .query(&[("videoID", vid), ("categories", categories_json.as_str())])
            .send()
            .await
            .map_err(|e| format!("SponsorBlock request failed: {e}"))?;

        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            self.insert_cache(cache_key, Vec::new()).await;
            return Ok(Vec::new());
        }

        if !resp.status().is_success() {
            return Err(format!("SponsorBlock HTTP {}", resp.status()));
        }

        if let Some(len) = resp.content_length()
            && len > 2 * 1024 * 1024
        {
            return Err("SponsorBlock response exceeded 2 MiB limit".to_string());
        }
        let mut resp = resp;
        let mut body = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("SponsorBlock read failed: {e}"))?
        {
            if body.len().saturating_add(chunk.len()) > 2 * 1024 * 1024 {
                return Err("SponsorBlock response exceeded 2 MiB limit".to_string());
            }
            body.extend_from_slice(&chunk);
        }

        let raw: Vec<SkipSegment> = serde_json::from_slice(&body)
            .map_err(|e| format!("SponsorBlock JSON decode failed: {e}"))?;

        let merged = sort_and_merge_segments(&raw);
        debug!("SponsorBlock loaded {} merged segments for {}", merged.len(), vid);
        self.insert_cache(cache_key, merged.clone()).await;
        Ok(merged)
    }

    async fn insert_cache(&self, key: String, val: Vec<MergedSegment>) {
        let mut guard = self.cache.write().await;
        if guard.len() >= 256 {
            guard.clear();
        }
        guard.insert(key, val);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_overlapping_and_unordered_segments() {
        let raw = vec![
            SkipSegment {
                segment: (12.0, 25.0),
                category: "sponsor".into(),
                uuid: "b".into(),
            },
            SkipSegment {
                segment: (0.0, 14.0),
                category: "intro".into(),
                uuid: "a".into(),
            },
            SkipSegment {
                segment: (90.0, 105.0),
                category: "outro".into(),
                uuid: "c".into(),
            },
        ];
        let merged = sort_and_merge_segments(&raw);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].start, 0.0);
        assert_eq!(merged[0].end, 25.0);
        assert_eq!(merged[1].start, 90.0);
        assert_eq!(merged[1].end, 105.0);
    }

    #[tokio::test]
    async fn cache_key_varies_by_categories() {
        let client = SponsorBlockClient::new(reqwest::Client::new());
        client
            .insert_cache(
                "vid1|https://sponsor.ajay.app|sponsor".into(),
                vec![MergedSegment {
                    start: 0.0,
                    end: 5.0,
                    category: "sponsor".into(),
                }],
            )
            .await;
        let guard = client.cache.read().await;
        assert!(guard.contains_key("vid1|https://sponsor.ajay.app|sponsor"));
        assert!(!guard.contains_key("vid1|https://sponsor.ajay.app|intro,sponsor"));
    }
}
