# Changelog

All notable changes to `pear-desktop-rs` are documented in this file.

## [0.3.0] - 2026-12-17

### Added
- **50 Built-in Plugins**: Added Sleep Timer, Mini Player, Auto-Pause (lock/sleep & mic), Resume Playback Position, Audio Profiles per Device, Command Palette (`Ctrl+K`), A-B Loop & Bookmarks, Loudness Normalization, Local History & Export (`JSON`/`CSV`/`M3U`), Quick Track Actions, Auto-Confirm When Paused, and Playlist Searcher.
- **Built-in Auto-Updater**: Automatic GitHub Releases check on startup (`src/updater.rs`) with one-click download, self-replace, and restart from Settings -> Status.
- **Head-to-Head Benchmarks**: Added clean-session comparison against official `pear-desktop` `v3.12.1` in `README.md`.

### Changed
- **Redesigned Settings UI (`Ctrl+,`)**: Two-pane layout with left navigation rail, category counters, `/` search shortcut, progressive-disclosure `Configure` drawers, and custom-styled controls.
- **10 Plugin UX Upgrades**: Key-capture UI for Shortcuts, Equalizer presets + Preamp + dB readouts, Last.fm browser OAuth + custom API URLs, Downloader progress/cancel/folder picker/quality selector, draggable/dockable Synced Lyrics + YTM fallback, native WinRT Toasts with cover art, SponsorBlock category colors + Undo, Crossfade Fade-Out/Fade-In, player-bar Video Toggle, and API Server status/token copy.

### Fixed
- **12 Upstream Issue Fixes**: Resolved keybind conflicts, audio/DSP edge cases, lyrics matching, downloader reliability, and UI polish items ported from upstream issues.

## [0.2.0] - 2026-12-16

### Added
- **WebView2 & Tray Memory Diet**: Added `TrySuspend` / `Resume`, `MemoryUsageLevel::Low`, throttled `K32EmptyWorkingSet` trim during tray playback, `--disable-gpu` option, and capped Tokio worker threads (`2` workers, `4` blocking).
- **Chaos & Lifecycle Test Suite**: Added `tests/chaos_and_lifecycle_test.rs` covering config fuzzing, metadata fuzzing, network chaos, single-instance locking, and soak tests (52 total automated tests).

### Fixed
- **Zero-Panic Hardening (`panic = abort`)**: Eliminated runtime panics on `Duration::from_secs_f64`, `Instant::now() - 5s`, `ConfigStore` lock poisoning, missing HWND in `souvlaki`, and non-UTF-16 args; added HTTP body limits (`2 MiB`), bounded channels (`256`), and graceful plugin shutdown.
- **Frontend & DSP**: Fixed `isPaused` playback-state drift, guarded script injection to top-frame `music.youtube.com`, bypassed idle Web Audio DSP nodes, suspended `AudioContext` on pause, and throttled hidden DOM/CSS work.
- **Win32 Lifecycle**: Enforced single-instance lock before Tokio/EventLoop with loopback wake, fixed UTF-16 autostart registry writes, switched to `run_return` + `Event::LoopDestroyed` tray cleanup, and fixed multi-monitor DPI geometry.

## [0.1.0] - 2026-12-12

### Added
- Initial release of `pear-desktop-rs` (Apache-2.0): native Rust + Win32 + WebView2 YouTube Music desktop client (`4.99 MB` x86_64 Windows binary).
- Core plugin architecture, IPC bridge, HTTP/WebSocket remote control API (`--api-only` headless support), system tray, global media keys, and initial plugin set.
