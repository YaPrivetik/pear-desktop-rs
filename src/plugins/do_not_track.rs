use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DoNotTrackConfig {
    pub enabled: bool,
    pub cache: bool,
    pub blocker: String,
    pub additional_block_lists: Vec<String>,
    pub disable_default_lists: bool,
}

impl Default for DoNotTrackConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            cache: true,
            blocker: "In player".to_string(),
            additional_block_lists: Vec::new(),
            disable_default_lists: false,
        }
    }
}

const DEFAULT_BLOCKED_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "google-analytics.com",
    "googletagmanager.com",
    "imasdk.googleapis.com",
];

const DEFAULT_BLOCKED_PATH_MARKERS: &[&str] = &[
    "/api/stats/ads",
    "/pagead/",
    "/ptracking",
    "/get_midroll_info",
    "/youtubei/v1/log_event",
];

const SAFE_ALLOWLIST_HOSTS: &[&str] = &[
    "music.youtube.com",
    "accounts.google.com",
    "accounts.youtube.com",
    "consent.youtube.com",
    "lh3.googleusercontent.com",
    "i.ytimg.com",
    "yt3.ggpht.com",
];

/// Returns true if a URL should be blocked when Do-Not-Track / Adblocker is enabled.
pub fn should_block_url(raw_url: &str, cfg: &DoNotTrackConfig) -> bool {
    if !cfg.enabled {
        return false;
    }
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower_host = host.to_ascii_lowercase();
    let lower_path = parsed.path().to_ascii_lowercase();

    if !cfg.disable_default_lists {
        if DEFAULT_BLOCKED_DOMAINS
            .iter()
            .any(|d| lower_host == *d || lower_host.ends_with(&format!(".{d}")))
        {
            return true;
        }
        if DEFAULT_BLOCKED_PATH_MARKERS
            .iter()
            .any(|m| lower_path.contains(m))
        {
            return true;
        }
    }

    // Never block critical YTM/Google auth/media hosts by user substring accident unless exact path match
    if SAFE_ALLOWLIST_HOSTS.iter().any(|h| lower_host == *h)
        && !DEFAULT_BLOCKED_PATH_MARKERS
            .iter()
            .any(|m| lower_path.contains(m))
    {
        return false;
    }

    for rule in &cfg.additional_block_lists {
        let trimmed = rule.trim().trim_start_matches("||").trim_end_matches('^');
        if trimmed.len() >= 4
            && !trimmed.starts_with("http://")
            && !trimmed.starts_with("https://")
            && raw_url.contains(trimmed)
        {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_ads_and_telemetry_but_allows_music_and_auth() {
        let cfg = DoNotTrackConfig::default();
        assert!(should_block_url(
            "https://googleads.g.doubleclick.net/pagead/id",
            &cfg
        ));
        assert!(should_block_url(
            "https://music.youtube.com/api/stats/ads?foo=1",
            &cfg
        ));
        assert!(should_block_url(
            "https://music.youtube.com/youtubei/v1/log_event",
            &cfg
        ));
        assert!(!should_block_url(
            "https://music.youtube.com/youtubei/v1/player",
            &cfg
        ));
        assert!(!should_block_url(
            "https://accounts.google.com/ServiceLogin",
            &cfg
        ));
        assert!(!should_block_url(
            "https://rr2---sn-4g5e6nsz.googlevideo.com/videoplayback",
            &cfg
        ));
    }
}
