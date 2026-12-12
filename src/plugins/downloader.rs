use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tracing::{info, warn};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DownloaderConfig {
    pub enabled: bool,
    pub download_folder: String,
    pub format: String,
    pub template: String,
}

impl Default for DownloaderConfig {
    fn default() -> Self {
        let default_dir = directories::UserDirs::new()
            .and_then(|u| u.audio_dir().or_else(|| u.download_dir()).map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("downloads"));
        Self {
            enabled: false,
            download_folder: default_dir.to_string_lossy().into_owned(),
            format: "mp3".to_string(),
            template: "{artist} - {title}".to_string(),
        }
    }
}

pub fn is_valid_video_id(id: &str) -> bool {
    let v = id.trim();
    (1..=32).contains(&v.len())
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Replaces filesystem-unsafe characters in track filenames.
pub fn sanitize_filename(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '%')
            || ch.is_control()
        {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let truncated: String = out.chars().take(180).collect();
    let trimmed = truncated.trim_matches(|c: char| c.is_whitespace() || c == '.');
    if trimmed.is_empty() {
        return "track".to_string();
    }
    let stem = trimmed.split('.').next().unwrap_or("");
    let upper = stem.to_ascii_uppercase();
    let is_windows_reserved = matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_windows_reserved {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

pub fn render_filename(template: &str, artist: &str, title: &str) -> String {
    let raw = template
        .replace("{artist}", if artist.trim().is_empty() { "Unknown Artist" } else { artist.trim() })
        .replace("{title}", if title.trim().is_empty() { "Unknown Title" } else { title.trim() });
    sanitize_filename(&raw)
}

pub async fn download_with_yt_dlp(
    video_id: &str,
    title: &str,
    artist: &str,
    cfg: &DownloaderConfig,
) -> Result<PathBuf, String> {
    if !is_valid_video_id(video_id) {
        return Err("invalid videoId".to_string());
    }
    let folder = PathBuf::from(&cfg.download_folder);
    std::fs::create_dir_all(&folder).map_err(|e| format!("failed to create folder: {e}"))?;

    let base_name = render_filename(&cfg.template, artist, title);
    let output_template = folder.join(format!("{base_name}.%(ext)s"));
    let url = format!("https://music.youtube.com/watch?v={}", video_id.trim());

    let fmt = match cfg.format.as_str() {
        "opus" | "m4a" | "flac" | "mp3" | "wav" => cfg.format.as_str(),
        _ => "mp3",
    };

    let mut cmd = tokio::process::Command::new("yt-dlp");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let output = cmd
        .args([
            "--no-playlist",
            "--extract-audio",
            "--audio-format",
            fmt,
            "--embed-thumbnail",
            "--add-metadata",
            "-o",
            &output_template.to_string_lossy(),
            &url,
        ])
        .output()
        .await
        .map_err(|e| format!("yt-dlp not available on PATH: {e}"))?;

    if output.status.success() {
        let final_path = folder.join(format!("{base_name}.{fmt}"));
        info!("Downloaded track to {:?}", final_path);
        Ok(final_path)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        warn!("yt-dlp failed: {}", stderr);
        Err(format!("yt-dlp exited with {}: {}", output.status, stderr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_sanitization_removes_illegal_windows_chars() {
        assert_eq!(
            render_filename("{artist} - {title}", "AC/DC", "Back: In *Black*?"),
            "AC_DC - Back_ In _Black__"
        );
    }

    #[test]
    fn filename_sanitization_blocks_percent_reserved_names_and_overlong() {
        assert_eq!(sanitize_filename("%(ext)s"), "_(ext)s");
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("aux.mp3"), "_aux.mp3");
        assert_eq!(sanitize_filename("...  ..."), "track");
        let long = "a".repeat(250);
        assert_eq!(sanitize_filename(&long).len(), 180);
    }

    #[test]
    fn video_id_validation_rejects_malicious_inputs() {
        assert!(is_valid_video_id("dQw4w9WgXcQ"));
        assert!(is_valid_video_id("MV_3Dpw-BRY"));
        assert!(!is_valid_video_id(""));
        assert!(!is_valid_video_id("   "));
        assert!(!is_valid_video_id("--exec calc"));
        assert!(!is_valid_video_id("../secret"));
        assert!(!is_valid_video_id(&"a".repeat(33)));
    }
}
