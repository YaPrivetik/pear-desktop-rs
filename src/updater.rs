use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

pub const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/YaPrivetik/pear-desktop-rs/releases/latest";
pub const ALLOWED_DOWNLOAD_PREFIX: &str =
    "https://github.com/YaPrivetik/pear-desktop-rs/releases/download/";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub download_url: String,
    pub html_url: String,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(latest_tag: &str, current_version: &str) -> bool {
    match (parse_semver(latest_tag), parse_semver(current_version)) {
        (Some(latest), Some(cur)) => latest > cur,
        _ => false,
    }
}

pub fn is_allowed_release_download(url: &str) -> bool {
    url.starts_with(ALLOWED_DOWNLOAD_PREFIX)
}

pub async fn check_latest_release(
    http: &reqwest::Client,
    current_version: &str,
) -> Result<Option<UpdateInfo>, String> {
    let mut resp = http
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| format!("Update check failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub API HTTP {}", resp.status()));
    }
    if let Some(len) = resp.content_length()
        && len > 512 * 1024
    {
        return Err("GitHub release metadata exceeded 512 KiB".to_string());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Update check read failed: {e}"))?
    {
        if body.len().saturating_add(chunk.len()) > 512 * 1024 {
            return Err("GitHub release metadata exceeded 512 KiB".to_string());
        }
        body.extend_from_slice(&chunk);
    }

    let rel: GitHubRelease =
        serde_json::from_slice(&body).map_err(|e| format!("Release JSON decode failed: {e}"))?;
    if rel.draft || rel.prerelease {
        return Ok(None);
    }
    if !is_newer_version(&rel.tag_name, current_version) {
        return Ok(None);
    }

    let exe_asset = rel
        .assets
        .into_iter()
        .find(|a| {
            a.name.eq_ignore_ascii_case("pear-desktop-rs.exe")
                || a.name.to_ascii_lowercase().ends_with(".exe")
        })
        .filter(|a| is_allowed_release_download(&a.browser_download_url));

    let Some(asset) = exe_asset else {
        return Ok(None);
    };

    let version = rel
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();

    Ok(Some(UpdateInfo {
        version,
        tag: rel.tag_name,
        download_url: asset.browser_download_url,
        html_url: rel.html_url,
    }))
}

pub async fn download_and_stage_update(
    http: &reqwest::Client,
    download_url: &str,
) -> Result<PathBuf, String> {
    if !is_allowed_release_download(download_url) {
        return Err("Blocked untrusted update download URL".to_string());
    }
    let current_exe =
        std::env::current_exe().map_err(|e| format!("Cannot locate current executable: {e}"))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "Missing executable parent directory".to_string())?;

    let mut resp = http
        .get(download_url)
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .map_err(|e| format!("Update download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Update download HTTP {}", resp.status()));
    }
    if let Some(len) = resp.content_length()
        && len > 64 * 1024 * 1024
    {
        return Err("Update binary exceeded 64 MiB limit".to_string());
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Update stream failed: {e}"))?
    {
        if bytes.len().saturating_add(chunk.len()) > 64 * 1024 * 1024 {
            return Err("Update binary exceeded 64 MiB limit".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }

    if bytes.len() < 512 * 1024 || !bytes.starts_with(b"MZ") {
        return Err("Downloaded file is not a valid Windows executable".to_string());
    }

    let new_path = exe_dir.join("pear-desktop-rs.new.exe");
    let old_path = old_backup_path(&current_exe);
    let current_clone = current_exe.clone();
    let new_clone = new_path.clone();

    tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
        fs::write(&new_clone, &bytes).map_err(|e| format!("Failed to write update file: {e}"))?;
        if old_path.exists() {
            let _ = fs::remove_file(&old_path);
        }
        fs::rename(&current_clone, &old_path)
            .map_err(|e| format!("Failed to stage running executable: {e}"))?;
        if let Err(e) = fs::rename(&new_clone, &current_clone) {
            let _ = fs::rename(&old_path, &current_clone);
            return Err(format!("Failed to activate new executable: {e}"));
        }
        info!("Staged self-update at {:?}", current_clone);
        Ok(current_clone)
    })
    .await
    .map_err(|e| format!("Update task panicked: {e}"))?
}

fn old_backup_path(current_exe: &Path) -> PathBuf {
    let mut name = current_exe
        .file_name()
        .unwrap_or_default()
        .to_os_string();
    name.push(".old");
    current_exe.with_file_name(name)
}

pub fn cleanup_old_executable() {
    if let Ok(exe) = std::env::current_exe() {
        let old = old_backup_path(&exe);
        if old.exists() {
            match fs::remove_file(&old) {
                Ok(()) => debug!("Removed previous executable backup {:?}", old),
                Err(e) => warn!("Could not remove old executable {:?}: {}", old, e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_tags_and_prereleases() {
        assert!(is_newer_version("v0.3.1", "0.3.0"));
        assert!(is_newer_version("v1.0.0", "0.9.9"));
        assert!(!is_newer_version("v0.3.0", "0.3.0"));
        assert!(!is_newer_version("v0.2.9", "0.3.0"));
        assert!(is_newer_version("0.3.1-rc.1", "0.3.0"));
    }

    #[test]
    fn download_url_allowlist_blocks_untrusted_hosts() {
        assert!(is_allowed_release_download(
            "https://github.com/YaPrivetik/pear-desktop-rs/releases/download/v0.3.1/pear-desktop-rs.exe"
        ));
        assert!(!is_allowed_release_download("https://evil.example/pear.exe"));
        assert!(!is_allowed_release_download("http://github.com/YaPrivetik/pear-desktop-rs/releases/download/v0.3.1/pear.exe"));
    }
}
