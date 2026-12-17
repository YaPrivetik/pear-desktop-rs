use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::{Semaphore, watch};
use tracing::{info, warn};

static DOWNLOAD_SEM: OnceLock<Semaphore> = OnceLock::new();

fn download_semaphore() -> &'static Semaphore {
    DOWNLOAD_SEM.get_or_init(|| Semaphore::new(2))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DownloaderConfig {
    pub enabled: bool,
    pub download_folder: String,
    pub format: String,
    pub audio_quality: String,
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
            audio_quality: "0".to_string(),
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

pub fn parse_yt_dlp_progress(line: &str) -> Option<f32> {
    let trimmed = line.trim();
    if !trimmed.contains("[download]") {
        return None;
    }
    let pct_idx = trimmed.find('%')?;
    let prefix = trimmed[..pct_idx].trim_end();
    let num_str = prefix.split_whitespace().last()?;
    let val = num_str.parse::<f32>().ok()?;
    if val.is_finite() {
        Some(val.clamp(0.0, 100.0))
    } else {
        None
    }
}

pub async fn download_with_yt_dlp(
    video_id: &str,
    title: &str,
    artist: &str,
    cfg: &DownloaderConfig,
) -> Result<PathBuf, String> {
    let (_tx, rx) = watch::channel(false);
    download_with_yt_dlp_progress(video_id, title, artist, cfg, rx, |_, _| {}).await
}

pub async fn download_with_yt_dlp_progress<F>(
    video_id: &str,
    title: &str,
    artist: &str,
    cfg: &DownloaderConfig,
    mut cancel_rx: watch::Receiver<bool>,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(f32, &str),
{
    if !is_valid_video_id(video_id) {
        return Err("invalid videoId".to_string());
    }
    let _permit = download_semaphore()
        .acquire()
        .await
        .map_err(|_| "downloader shut down".to_string())?;

    if *cancel_rx.borrow() {
        return Err("Download cancelled".to_string());
    }

    let folder_str = if cfg.download_folder.trim().is_empty() {
        DownloaderConfig::default().download_folder
    } else {
        cfg.download_folder.trim().to_string()
    };
    let folder = PathBuf::from(&folder_str);
    let folder_for_create = folder.clone();
    tokio::task::spawn_blocking(move || std::fs::create_dir_all(&folder_for_create))
        .await
        .map_err(|e| format!("failed to join create_dir_all task: {e}"))?
        .map_err(|e| format!("failed to create folder: {e}"))?;

    let mut base_name = render_filename(&cfg.template, artist, title);
    let max_stem = 240usize
        .saturating_sub(folder.to_string_lossy().chars().count())
        .saturating_sub(16)
        .clamp(24, 180);
    if base_name.chars().count() > max_stem {
        base_name = base_name.chars().take(max_stem).collect();
    }
    let output_file_tpl = format!("{base_name}.%(ext)s");
    let url = format!("https://music.youtube.com/watch?v={}", video_id.trim());

    let fmt = match cfg.format.as_str() {
        "opus" | "m4a" | "flac" | "mp3" | "wav" => cfg.format.as_str(),
        _ => "mp3",
    };
    let quality = match cfg.audio_quality.as_str() {
        "0" | "320K" | "192K" | "128K" => cfg.audio_quality.as_str(),
        _ => "0",
    };

    let mut cmd = tokio::process::Command::new("yt-dlp");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd.kill_on_drop(true);
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    cmd.arg("--newline")
        .arg("--progress")
        .arg("--no-playlist")
        .arg("--extract-audio")
        .arg("--audio-format")
        .arg(fmt)
        .arg("--audio-quality")
        .arg(quality)
        .arg("--embed-thumbnail")
        .arg("--add-metadata")
        .arg("-P")
        .arg(folder.as_os_str())
        .arg("-o")
        .arg(&output_file_tpl)
        .arg(&url);

    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "yt-dlp not found on PATH. Install yt-dlp and ffmpeg (e.g. winget install yt-dlp.yt-dlp Gyan.FFmpeg).".to_string()
        } else {
            format!("yt-dlp failed to start: {e}")
        }
    })?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(pipe) = stderr_pipe {
            let _ = pipe.take(64 * 1024).read_to_end(&mut buf).await;
        }
        buf
    });

    on_progress(0.0, "starting");
    let mut last_pct: f32 = -5.0;
    let mut lines = stdout_pipe.map(|p| BufReader::new(p).lines());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(600);

    let status = loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {
                let _ = child.kill().await;
                return Err("yt-dlp timed out after 10 minutes".to_string());
            }
            res = cancel_rx.changed() => {
                if res.is_ok() && *cancel_rx.borrow() {
                    let _ = child.kill().await;
                    return Err("Download cancelled".to_string());
                }
            }
            line_res = async {
                match &mut lines {
                    Some(reader) => reader.next_line().await,
                    None => std::future::pending().await,
                }
            } => {
                match line_res {
                    Ok(Some(line)) => {
                        if let Some(pct) = parse_yt_dlp_progress(&line) {
                            if (pct - last_pct).abs() >= 5.0 || pct >= 99.9 {
                                last_pct = pct;
                                on_progress(pct, "downloading");
                            }
                        } else if line.contains("[ExtractAudio]") || line.contains("[ffmpeg]") {
                            on_progress(99.0, "converting");
                        }
                    }
                    Ok(None) => {
                        lines = None;
                    }
                    Err(_) => {
                        lines = None;
                    }
                }
            }
            wait_res = child.wait(), if lines.is_none() => {
                break wait_res.map_err(|e| format!("yt-dlp wait failed: {e}"))?;
            }
        }
    };

    if status.success() {
        let final_path = folder.join(format!("{base_name}.{fmt}"));
        info!("Downloaded track to {:?}", final_path);
        Ok(final_path)
    } else {
        let stderr_bytes = stderr_task.await.unwrap_or_default();
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        warn!("yt-dlp failed: {}", stderr);
        Err(format!("yt-dlp exited with {}: {}", status, stderr))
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

    #[test]
    fn parses_yt_dlp_progress_lines() {
        assert_eq!(parse_yt_dlp_progress("[download]  42.3% of   3.45MiB at  1.20MiB/s"), Some(42.3));
        assert_eq!(parse_yt_dlp_progress("[download] 100% of 4.00MiB"), Some(100.0));
        assert_eq!(parse_yt_dlp_progress("[ExtractAudio] Destination: track.mp3"), None);
    }
}
