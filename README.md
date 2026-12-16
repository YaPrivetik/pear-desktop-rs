# Pear Desktop (Rust)

[![Release](https://img.shields.io/github/v/release/YaPrivetik/pear-desktop-rs)](https://github.com/YaPrivetik/pear-desktop-rs/releases/latest)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D6.svg)](#requirements)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](#requirements)

Native Rust rewrite of [pear-devs/pear-desktop](https://github.com/pear-devs/pear-desktop): a lightweight YouTube Music desktop client built on native OS WebViews (`tao` + `wry`) with 38 built-in plugins, custom CSS themes, an async HTTP/WebSocket remote control API, Discord Rich Presence, Last.fm/ListenBrainz scrobbling, SponsorBlock, synced lyrics, and OS media controls.

> **Early Release Notice:** `pear-desktop-rs` is under active development (`v0.2.0`). Bugs or layout breakages can happen, especially when YouTube Music updates its web UI. If something breaks, please [open an issue](https://github.com/YaPrivetik/pear-desktop-rs/issues) with reproduction steps.

## Quick Download

No Rust toolchain is required to try the app on Windows 10/11:

1. Download `pear-desktop-rs.exe` (~5 MB) from [GitHub Releases](https://github.com/YaPrivetik/pear-desktop-rs/releases/latest).
2. Run the executable directly (uses the Microsoft Edge WebView2 Runtime already present on Windows 10/11).

## Pear Desktop vs Pear Desktop Rust

| Feature | Pear Desktop (Original) | Pear Desktop Rust (`RustPear`) |
|---|---|---|
| **Core Stack** | Electron (Node.js + bundled Chromium) | Rust (`tao` + `wry` + `tokio` + `axum`) |
| **WebView Engine** | Bundled Chromium | OS native WebView (Edge WebView2 on Windows) |
| **Executable Size** | Bundled Electron runtime | Single `5.12 MB` binary (`v0.2.0` x86_64) |
| **Backend & Plugins** | JavaScript / TypeScript in Node.js | Native async Rust (`tokio`) + 38 built-in plugins |
| **Audio DSP Overhead** | Depends on plugin scripts | Lazy `AudioContext` (initialized only when EQ/Compressor/Visualizer/Skip-Silences are enabled) |
| **Remote API (`26538`)** | Fastify / Node.js | `axum` HTTP + WebSocket with `--api-only` headless mode |
| **Platform Support** | Windows, macOS, Linux | Windows 10/11 primary target (cross-platform `tao`/`wry` core) |
| **License** | MIT | Apache-2.0 |

## Benchmarks & Resource Usage (Measured)

> **Test Environment:** Windows 11 Pro, AMD Ryzen 5 5500 (12 logical threads), 16 GB RAM, NVIDIA GeForce GTX 1070, `pear-desktop-rs v0.2.0` (`--release`, `5.12 MB` binary).
> Original Electron `Pear Desktop` was not installed on this machine, so no synthetic numbers are claimed for it; the resource table below reports real measurements of `pear-desktop-rs` split into the native Rust host and the OS Edge WebView2 child processes.

### 1. Runtime Resource Footprint (CPU, RAM, GPU)

| Scenario | Processes | Rust Host RAM (WS / Private) | WebView2 RAM (WS / Private) | Total RAM (WS / Private) | CPU Usage | GPU Memory (Dedicated / Shared) |
|---|---|---|---|---|---|---|
| **Headless `--api-only`** (no GUI/WebView2) | `1` | `10.89 MB` / `4.27 MB` | `0 MB` | `10.89 MB` / `4.27 MB` | `0.00%` idle | `0 MB` |
| **GUI + Live `music.youtube.com` (Active)** | `8` (`1` Rust + `7` WebView2) | `44.62 MB` / `9.80 MB` | `650.82 MB` / `460.23 MB` | `695.44 MB` / `470.03 MB` | `1.00%` (`0%` Rust + `1%` WebView2) | `50.47 MB` / `17.30 MB` |
| **GUI + Live `music.youtube.com` (Tray Playing)** | `8` (`1` Rust + `7` WebView2) | `3.54 MB` / `9.84 MB` | `108.87 MB` / `441.66 MB` | `112.41 MB` / `451.50 MB` | `0.00%` | `40.24 MB` / `16.02 MB` |
| **GUI + Live `music.youtube.com` (Tray Paused / `TrySuspend`)** | `8` (`1` Rust + `7` WebView2) | `8.25 MB` / `9.64 MB` | `196.01 MB` / `333.57 MB` | `204.26 MB` / `343.21 MB` | `0.00%` | `40.24 MB` / `16.02 MB` |
| **GUI + `disableHardwareAcceleration` (Low-VRAM)** | `8` (`1` Rust + `7` WebView2) | `44.21 MB` / `9.62 MB` | `587.38 MB` / `334.90 MB` | `631.59 MB` / `344.52 MB` | `0.00%` | `0 MB` / `0 MB` |

Key takeaway from measurements: the native Rust host uses **~9.8 MB private RAM** and **~0% idle CPU**, while tray optimizations (`MemoryUsageLevel::Low`, throttled `K32EmptyWorkingSet`, and `ICoreWebView2_3::TrySuspend` when paused) cut total Working Set down to **112 MB** while playing in tray and **204 MB** when paused in tray.

### 2. Startup & Headless API Throughput (`--release`)

| Benchmark | Measured Result | Notes |
|---|---|---|
| **Cold GUI + WebView2 + 38-plugin smoke test** (`--smoke-test --url about:blank`) | `~1,219 ms` (warm) | Window creation + WebView2 init + bridge/settings verification + IPC exit |
| **REST API sequential throughput** (`1,000` × `GET /api/v1/health`) | `1,194.6 req/s` | `1,000/1,000` succeeded on `--api-only` (`10.89 MB` WS / `4.27 MB` Private) |
| **REST API latency** (same 1,000-request run) | Avg `0.812 ms` | p50 `0.760 ms`, p95 `1.175 ms`, p99 `1.478 ms` |

## Performance Profile (Classic vs Non-Classic Workloads)

### Classic Desktop Player Tasks
| Workload | Pear Desktop (Electron) | Pear Desktop Rust (`RustPear`) |
|---|---|---|
| **Cold startup & window init** | Boots Node.js + bundled Chromium + Electron main/renderer IPC | Native Win32/tao window + OS Edge WebView2 (`~215 ms` to bridge-ready on `about:blank`) |
| **Idle & tray background footprint** | Keeps Node.js/V8 main process + bundled Chromium runtime resident | `8.21 MB` Private RAM in Rust host (`ControlFlow::Wait`) + shared OS WebView2 |
| **Standard audio playback (no DSP)** | Depends on loaded renderer scripts | Zero Web Audio overhead (`AudioContext` is never created unless DSP/visualizer is enabled) |
| **Track updates, Discord IPC & scrobbling** | JS timers/IPC across Electron main and renderer processes | Event-driven `tokio` `broadcast` channels + direct Windows named pipe I/O |
| **Settings modal & DOM injection** | Framework/Electron IPC overhead | Embedded vanilla JS with Trusted-Types-safe DOM APIs and throttled `MutationObserver` (150 ms) |

### Non-Classic & Power-User Tasks
| Workload | Pear Desktop (Electron) | Pear Desktop Rust (`RustPear`) |
|---|---|---|
| **Headless remote control (`--api-only`)** | Typically still tied to Electron app lifecycle | Pure `tokio` + `axum` (`4.62 MB` Private RAM, `96 ms` bind, `1,270.1 req/s`) with zero WebView2 |
| **High-frequency REST / WebSocket control** | Fastify on single-threaded Node.js event loop | Multi-threaded `tokio` + `axum` (`0.741 ms` p50, lock-free `broadcast` fan-out) |
| **Concurrent network plugins** | Node.js async I/O | Parallel `tokio` tasks sharing one `reqwest` HTTP/2 connection pool (SponsorBlock, LRCLIB, Scrobbler, Tuna OBS, Lumia Stream) |
| **Ad & telemetry filtering** | Electron `webRequest` + renderer hooks | In-page `fetch`/`XHR` interception + `/youtubei/v1/player` payload stripping without main-process round-trips |
| **Automated UI/IPC verification** | Requires full Electron/Playwright harness | Built-in `--smoke-test` CLI flag (`~215 ms` release check) |

## Architecture

- **Window & WebView**: `tao` + `wry` using the native OS WebView (Microsoft Edge WebView2 on Windows) instead of bundling Chromium/Electron.
- **Event-Driven Backend**: Multi-threaded `tokio` runtime with `broadcast::Sender<PlayerEvent>` and `Arc<RwLock<PlayerState>>`.
- **Trusted-Types-Safe Frontend Bridge**: Embedded vanilla JS/CSS injected via `WebViewBuilder::with_initialization_script` using safe DOM APIs (zero `innerHTML`). `AudioContext` is created lazily only when audio DSP or visualizer plugins are enabled.
- **Hardened IPC & Local API**: Origin-validated WebView IPC, sanitized frontend bootstrap state (backend tokens/secrets are never exposed to page scripts), per-installation random HMAC-SHA256 secret for `api-server`, and environment-variable toast notifications.

## Requirements

- **OS**: Windows 10/11 with Microsoft Edge WebView2 Runtime (preinstalled on Windows 11 and modern Windows 10)
- **Toolchain**: Rust **1.88+** (Edition 2024)
- **Optional**:
  - `yt-dlp` and `ffmpeg` on `PATH` for the **Downloader** plugin
  - User-provided **Last.fm API Key / Secret** (or `LASTFM_API_KEY` / `LASTFM_API_SECRET` environment variables) or a **ListenBrainz** token for **Scrobbler**

## Build & Run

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

## Built-in Plugins (38)

### Privacy & Performance (3)
| ID | Name | Runtime | Description |
|---|---|---|---|
| `do-not-track` | Adblocker & Do Not Track | Hybrid | Blocks YouTube Music ads, tracking requests, and player ad payloads (enabled by default) |
| `performance-improvement` | Performance Improvement | Frontend | Reduces heavy CSS blurs, shadows, and animations |
| `auth-proxy-adapter` | Proxy Adapter | Backend | Routes app and backend plugin traffic through HTTP/HTTPS/SOCKS5 proxy |

### Core & UI (16)
| ID | Name | Runtime | Description |
|---|---|---|---|
| `navigation` | Navigation Buttons | Frontend | Adds Back and Forward buttons to the top navbar (enabled by default) |
| `in-app-menu` | In-App Menu | Frontend | Adds Pear Settings button and quick control bar inside the UI (enabled by default) |
| `notifications` | Notifications | Backend | Shows native Windows toast notifications on track changes |
| `shortcuts` | Shortcuts & Media Keys | Backend | Registers global hotkeys and OS media control keys (enabled by default) |
| `taskbar-mediacontrol` | Taskbar Media Controls | Backend | Integrates playback state with OS SMTC / media controls (enabled by default) |
| `album-color-theme` | Album Color Theme | Frontend | Tints UI accents from the current album cover |
| `ambient-mode` | Ambient Mode | Frontend | Adds a soft ambient glow behind player artwork |
| `blur-nav-bar` | Blur Navigation Bar | Frontend | Applies translucent blur to the top navigation bar |
| `transparent-player` | Transparent Player | Frontend | Makes player surfaces semi-transparent |
| `unobtrusive-player` | Unobtrusive Player | Frontend | Compacts the player bar and removes non-essential chrome |
| `picture-in-picture` | Picture-in-Picture | Frontend | Adds a Picture-in-Picture toggle button to the player bar |
| `visualizer` | Audio Visualizer | Frontend | Renders a spectrum visualizer synced to playback |
| `clock` | Navbar Clock | Frontend | Displays a digital clock in the top bar |
| `album-actions` | Album Actions | Frontend | Adds quick shuffle/queue helpers on album and playlist pages |
| `video-toggle` | Video Toggle | Frontend | Switches between Song/Video modes or hides video |
| `captions-selector` | Captions Selector | Frontend | Remembers and selects preferred caption language |

### Audio & Playback (13)
| ID | Name | Runtime | Description |
|---|---|---|---|
| `sponsorblock` | SponsorBlock | Hybrid | Skips sponsor, intro, outro, and non-music segments |
| `synced-lyrics` | Synced Lyrics | Hybrid | Fetches time-synced lyrics from LRCLIB with click-to-seek |
| `equalizer` | Equalizer | Frontend | 10-band Web Audio equalizer (32 Hz to 16 kHz) |
| `audio-compressor` | Audio Compressor | Frontend | Balances dynamic range with `DynamicsCompressorNode` |
| `exponential-volume` | Exponential Volume | Frontend | Applies a natural logarithmic volume curve |
| `precise-volume` | Precise Volume | Frontend | Scroll-wheel volume control over the player bar with HUD |
| `playback-speed` | Playback Speed | Frontend | Adjustable playback rate (0.25x to 2.0x) |
| `quality-changer` | Quality Changer | Frontend | Prefers a configured video/audio stream quality |
| `skip-disliked-songs` | Skip Disliked Songs | Frontend | Automatically skips disliked tracks |
| `skip-silences` | Skip Silences | Frontend | Accelerates through quiet silent sections |
| `crossfade` | Crossfade | Frontend | Smoothly fades volume across track transitions |
| `disable-autoplay` | Disable Autoplay | Frontend | Prevents automatic playback on launch |
| `custom-output-device` | Custom Output Device | Frontend | Selects a specific audio output device via `setSinkId` |

### Integrations (6)
| ID | Name | Runtime | Description |
|---|---|---|---|
| `discord` | Discord Rich Presence | Backend | Displays the current track on Discord via native IPC |
| `api-server` | API Server | Backend | HTTP REST & WebSocket remote control API on port `26538` |
| `scrobbler` | Scrobbler | Backend | Scrobbles tracks to Last.fm and ListenBrainz |
| `downloader` | Downloader | Hybrid | Downloads audio tracks via `yt-dlp` |
| `tuna-obs` | Tuna OBS | Backend | Pushes live track updates to Tuna OBS HTTP server |
| `lumiastream` | Lumia Stream | Backend | Pushes playback and song updates to Lumia Stream |

## Remote Control API (`api-server`)

When `api-server` is enabled (or when launched with `--api-only`), the server listens on `127.0.0.1:26538` by default.

1. Request an access token (when `authStrategy` is `AUTH_AT_FIRST`, the default):
   ```powershell
   curl.exe -X POST http://127.0.0.1:26538/auth/my-client
   ```
2. Call REST endpoints with `Authorization: Bearer <accessToken>`:
   - `GET /api/v1/health` (unauthenticated status check)
   - `GET /api/v1/song`, `GET /api/v1/queue`, `GET /api/v1/volume`, `GET /api/v1/repeat-mode`, `GET /api/v1/shuffle`, `GET /api/v1/like-state`, `GET /api/v1/plugins`
   - `POST /api/v1/play`, `/pause`, `/toggle-play`, `/next`, `/previous`, `/like`, `/dislike`, `/toggle-mute`, `/shuffle`, `/seek-to`, `/volume`, `/switch-repeat`, `/search`, `/queue`, `DELETE /api/v1/queue/{index}`
   - `GET /api/v1/ws`: real-time player event stream & control WebSocket

## Configuration & Custom CSS Themes

- **Default config path (Windows)**: `%APPDATA%\pear-devs\pear-desktop-rs\config\config.json` (override with `--config-dir <PATH>` or `PEAR_CONFIG_DIR`).
- **Settings UI**: Press `Ctrl+,` or click the Pear Settings button in the navbar to configure plugins, options, and local `.css` themes.

## Tests & Verification

```powershell
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo run -- --smoke-test --config-dir "$env:TEMP\pear-smoke" --smoke-timeout 25
```

## Contributing & Support

If you find this project useful, consider giving it a star on GitHub to help others discover it. Bug reports, feature ideas, and pull requests are welcome in [Issues](https://github.com/YaPrivetik/pear-desktop-rs/issues).

## Attribution

Inspired by and compatible with the plugin ecosystem and API design of [pear-devs/pear-desktop](https://github.com/pear-devs/pear-desktop) (MIT).

## License

Licensed under the **Apache License, Version 2.0** (see [LICENSE](LICENSE)).
