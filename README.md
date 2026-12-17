# Pear Desktop (Rust)

[![Release](https://img.shields.io/github/v/release/YaPrivetik/pear-desktop-rs)](https://github.com/YaPrivetik/pear-desktop-rs/releases/latest)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D6.svg)](#requirements)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](#requirements)

Native Rust rewrite of [pear-devs/pear-desktop](https://github.com/pear-devs/pear-desktop): a lightweight YouTube Music desktop client built on native OS WebViews (`tao` + `wry`) with 50 built-in plugins, custom CSS themes, an async HTTP/WebSocket remote control API, Discord Rich Presence, Last.fm/ListenBrainz scrobbling, SponsorBlock, synced lyrics, and OS media controls.

> **Early Release Notice:** `pear-desktop-rs` is under active development (`v0.3.0`). If YouTube Music changes its web UI and something breaks, please [open an issue](https://github.com/YaPrivetik/pear-desktop-rs/issues) with reproduction steps.

## Quick Download

1. Download `pear-desktop-rs.exe` (~5 MB) from [GitHub Releases](https://github.com/YaPrivetik/pear-desktop-rs/releases/latest).
2. Run the executable directly on Windows 10/11 (uses the built-in Microsoft Edge WebView2 Runtime).

## Pear Desktop vs Pear Desktop Rust

| Feature | Pear Desktop (Electron) | Pear Desktop Rust |
|---|---|---|
| **Core Stack** | Electron (Node.js + bundled Chromium) | Rust (`tao` + `wry` + `tokio` + `axum`) |
| **WebView Engine** | Bundled Chromium | OS native WebView (Edge WebView2 on Windows) |
| **Executable Size** | Bundled Electron runtime | Single ~5 MB binary |
| **Plugins** | JS/TS in Node.js | Native async Rust (`tokio`) + 50 built-in plugins |
| **Audio DSP Overhead** | Depends on loaded scripts | Lazy `AudioContext` (initialized only when EQ/Compressor/Normalization/Visualizer/Skip-Silences are enabled) |
| **Remote API (`26538`)** | Fastify / Node.js | `axum` HTTP + WebSocket with `--api-only` headless mode |
| **License** | MIT | Apache-2.0 |

## Benchmarks & Resource Usage (Measured on `v0.2.0`)

> Windows 11 Pro, Ryzen 5 5500, 16 GB RAM, GTX 1070 (`--release`, `5.12 MB` binary).

| Scenario | Rust Host RAM (WS / Private) | WebView2 RAM (WS / Private) | Total RAM (WS / Private) | CPU |
|---|---|---|---|---|
| **Headless `--api-only`** | `10.89 MB` / `4.27 MB` | `0 MB` | `10.89 MB` / `4.27 MB` | `0.00%` |
| **GUI + `music.youtube.com` (Active)** | `44.62 MB` / `9.80 MB` | `650.82 MB` / `460.23 MB` | `695.44 MB` / `470.03 MB` | `1.00%` |
| **GUI (Tray Playing)** | `3.54 MB` / `9.84 MB` | `108.87 MB` / `441.66 MB` | `112.41 MB` / `451.50 MB` | `0.00%` |
| **GUI (Tray Paused / `TrySuspend`)** | `8.25 MB` / `9.64 MB` | `196.01 MB` / `333.57 MB` | `204.26 MB` / `343.21 MB` | `0.00%` |

- **Headless API throughput (`--api-only`)**: `1,194.6 req/s`, avg `0.812 ms` (p95 `1.175 ms`, p99 `1.478 ms`).

## Architecture

- **Window & WebView**: `tao` + `wry` using native Edge WebView2 with tray memory trimming (`MemoryUsageLevel::Low`, `TrySuspend`).
- **Event-Driven Backend**: Multi-threaded `tokio` runtime with `broadcast::Sender<PlayerEvent>` and `Arc<RwLock<PlayerState>>`.
- **Trusted-Types-Safe Frontend**: Embedded vanilla JS/CSS (`innerHTML`-free), lazy `AudioContext`, and a two-pane Settings modal (`Ctrl+,`).
- **Hardened IPC & API**: Origin-validated WebView IPC, secret-redacted frontend bootstrap, per-install HMAC-SHA256 secret for `api-server`, and native WinRT toast notifications.

## Requirements & Build

- **OS**: Windows 10/11 with Edge WebView2 Runtime
- **Toolchain**: Rust **1.88+** (Edition 2024)
- **Optional**: `yt-dlp` and `ffmpeg` on `PATH` for **Downloader**; Last.fm API Key/Secret or ListenBrainz token for **Scrobbler**

```powershell
cargo build --release
.\target\release\pear-desktop-rs.exe
```

### CLI Options

```text
Usage: pear-desktop-rs [OPTIONS] [URL]

Options:
  --url <URL>               Open specific YouTube Music or test URL
  --config-dir <PATH>       Override config & webview storage directory
  --devtools                Open WebView DevTools on startup
  --smoke-test              Run automated WebView2/IPC/plugin smoke test and exit
  --smoke-timeout <SECS>    Smoke test timeout in seconds (default: 25)
  --api-only                Run headless backend/API server without GUI window
  -v, --version             Print version
  -h, --help                Print help
```

## Built-in Plugins (50)

- **Privacy & Performance (3)**: `do-not-track` *(default)*, `performance-improvement`, `auth-proxy-adapter`
- **Core & UI (19)**: `navigation` *(default)*, `in-app-menu` *(default)*, `notifications`, `shortcuts` *(default)*, `taskbar-mediacontrol` *(default)*, `album-color-theme`, `ambient-mode`, `blur-nav-bar`, `transparent-player`, `unobtrusive-player`, `picture-in-picture`, `visualizer`, `clock`, `album-actions`, `video-toggle`, `captions-selector`, `mini-player`, `command-palette`, `quick-track-actions`, `playlist-search`
- **Audio & Playback (21)**: `sponsorblock`, `synced-lyrics`, `equalizer`, `audio-compressor`, `exponential-volume`, `precise-volume`, `playback-speed`, `quality-changer`, `skip-disliked-songs`, `skip-silences`, `crossfade`, `disable-autoplay`, `custom-output-device`, `sleep-timer`, `auto-pause`, `resume-position`, `audio-profiles`, `ab-loop`, `loudness-normalization`, `auto-confirm-when-paused` *(default)*
- **Integrations (7)**: `discord`, `api-server`, `scrobbler`, `downloader`, `tuna-obs`, `lumiastream`, `local-history`

Press `Ctrl+,` (or click `Settings` in the navbar) to browse, search (`/`), and configure all plugins, options, and local `.css` themes.

## Remote Control API (`api-server`)

When `api-server` is enabled (or with `--api-only`), the server listens on `127.0.0.1:26538`:

1. Request a token (under `AUTH_AT_FIRST`, or copy one directly in Settings):
   ```powershell
   curl.exe -X POST http://127.0.0.1:26538/auth/my-client
   ```
2. Use `Authorization: Bearer <accessToken>` with:
   - `GET /api/v1/health`, `/api/v1/song` (includes `elapsedMilliseconds`), `/api/v1/queue`, `/api/v1/volume`, `/api/v1/repeat-mode`, `/api/v1/shuffle`, `/api/v1/like-state`, `/api/v1/plugins`
   - `POST /api/v1/play`, `/pause`, `/toggle-play`, `/next`, `/previous`, `/like`, `/dislike`, `/toggle-mute`, `/shuffle`, `/seek-to`, `/volume`, `/switch-repeat`, `/search`, `/play-playlist`, `/queue`, `DELETE /api/v1/queue/{index}`
   - `GET /api/v1/ws` (real-time event stream & WebSocket control)

## Configuration & Verification

- **Config path (Windows)**: `%APPDATA%\pear-devs\pear-desktop-rs\config\config.json` (override via `--config-dir` or `PEAR_CONFIG_DIR`).

```powershell
cargo clippy --all-targets -- -D warnings
cargo test --no-fail-fast
cargo run -- --smoke-test --config-dir "$env:TEMP\pear-smoke" --smoke-timeout 25
```

## Attribution & License

Inspired by [pear-devs/pear-desktop](https://github.com/pear-devs/pear-desktop) (MIT). Licensed under **Apache-2.0** ([LICENSE](LICENSE)).
