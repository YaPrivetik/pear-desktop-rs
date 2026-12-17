use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginCategory {
    CoreUi,
    AudioPlayback,
    Integrations,
    PrivacyPerformance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginRuntime {
    Backend,
    Frontend,
    Hybrid,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginDescriptor {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub category: PluginCategory,
    pub runtime: PluginRuntime,
    pub default_enabled: bool,
}

/// Full catalog of plugins ported from `pear-devs/pear-desktop`.
pub fn catalog() -> &'static [PluginDescriptor] {
    static CATALOG: &[PluginDescriptor] = &[
        // Privacy & Performance
        PluginDescriptor {
            id: "do-not-track",
            name: "Adblocker & Do Not Track",
            description: "Blocks YouTube Music ads, tracking scripts, and player ad payloads.",
            category: PluginCategory::PrivacyPerformance,
            runtime: PluginRuntime::Hybrid,
            default_enabled: true,
        },
        PluginDescriptor {
            id: "performance-improvement",
            name: "Performance Improvement",
            description: "Reduces heavy CSS blurs, shadows, and animations for smoother playback.",
            category: PluginCategory::PrivacyPerformance,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "auth-proxy-adapter",
            name: "Proxy Adapter",
            description: "Routes app and plugin network traffic through HTTP/HTTPS/SOCKS5 proxy.",
            category: PluginCategory::PrivacyPerformance,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        // Core & UI
        PluginDescriptor {
            id: "navigation",
            name: "Navigation Buttons",
            description: "Adds Back and Forward navigation buttons directly to the top navbar.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: true,
        },
        PluginDescriptor {
            id: "in-app-menu",
            name: "In-App Menu",
            description: "Adds a Pear Settings button and quick control bar inside the web UI.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: true,
        },
        PluginDescriptor {
            id: "notifications",
            name: "Notifications",
            description: "Shows native desktop notifications when tracks change.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "shortcuts",
            name: "Shortcuts & Media Keys",
            description: "Registers global hotkeys and OS media control keys (SMTC / MPRIS).",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Backend,
            default_enabled: true,
        },
        PluginDescriptor {
            id: "taskbar-mediacontrol",
            name: "Taskbar Media Controls",
            description: "Integrates playback state with OS taskbar / media session controls.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Backend,
            default_enabled: true,
        },
        PluginDescriptor {
            id: "album-color-theme",
            name: "Album Color Theme",
            description: "Dynamically tints the UI using the dominant color of the current album art.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "ambient-mode",
            name: "Ambient Mode",
            description: "Adds a soft ambient glow behind the player artwork.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "blur-nav-bar",
            name: "Blur Navigation Bar",
            description: "Applies a translucent frosted-glass blur to the top navigation bar.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "transparent-player",
            name: "Transparent Player",
            description: "Makes player surfaces sleek and semi-transparent.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "unobtrusive-player",
            name: "Unobtrusive Player",
            description: "Compacts the player bar and removes non-essential chrome.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "picture-in-picture",
            name: "Picture-in-Picture",
            description: "Adds a quick Picture-in-Picture toggle button to the player bar.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "visualizer",
            name: "Audio Visualizer",
            description: "Renders a lightweight spectrum visualizer synced to playback.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "clock",
            name: "Navbar Clock",
            description: "Displays a live digital clock in the top bar.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "album-actions",
            name: "Album Actions",
            description: "Adds quick shuffle/queue helpers to album and playlist pages.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "video-toggle",
            name: "Video Toggle",
            description: "Quick toggle between Song and Video modes or hide video completely.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "captions-selector",
            name: "Captions Selector",
            description: "Remembers and automatically selects preferred video caption language.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        // Audio & Playback
        PluginDescriptor {
            id: "sponsorblock",
            name: "SponsorBlock",
            description: "Automatically skips sponsor, intro, outro, and non-music segments.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Hybrid,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "synced-lyrics",
            name: "Synced Lyrics",
            description: "Fetches time-synced lyrics from LRCLIB with click-to-seek panel.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Hybrid,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "equalizer",
            name: "Equalizer",
            description: "10-band Web Audio equalizer (32Hz–16kHz) with presets.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "audio-compressor",
            name: "Audio Compressor",
            description: "Balances dynamic range using Web Audio DynamicsCompressorNode.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "exponential-volume",
            name: "Exponential Volume",
            description: "Applies a natural logarithmic volume curve to the volume slider.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "precise-volume",
            name: "Precise Volume",
            description: "Scroll wheel volume control over the player bar with step HUD.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "playback-speed",
            name: "Playback Speed",
            description: "Adds adjustable playback rate (0.25x–2.0x) to the player bar.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "quality-changer",
            name: "Quality Changer",
            description: "Automatically prefers your selected video/audio stream quality.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "skip-disliked-songs",
            name: "Skip Disliked Songs",
            description: "Automatically skips tracks that you previously disliked.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "skip-silences",
            name: "Skip Silences",
            description: "Fast-forwards quiet silent sections in tracks and podcasts.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "crossfade",
            name: "Crossfade",
            description: "Smoothly fades volume out/in across track transitions.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "disable-autoplay",
            name: "Disable Autoplay",
            description: "Prevents YouTube Music from automatically playing on launch.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "custom-output-device",
            name: "Custom Output Device",
            description: "Lets you choose a specific audio output device via setSinkId.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        // Integrations
        PluginDescriptor {
            id: "discord",
            name: "Discord Rich Presence",
            description: "Shows the currently playing track in your Discord profile status.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "api-server",
            name: "API Server",
            description: "Exposes HTTP REST & WebSocket remote control API (port 26538).",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "scrobbler",
            name: "Scrobbler (Last.fm / ListenBrainz)",
            description: "Scrobbles played tracks to Last.fm and ListenBrainz.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "downloader",
            name: "Downloader",
            description: "Downloads tracks via yt-dlp with clean metadata filenames.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Hybrid,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "tuna-obs",
            name: "Tuna OBS",
            description: "Sends live song info updates to the Tuna OBS plugin HTTP server.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "lumiastream",
            name: "Lumia Stream",
            description: "Sends playback and song updates to Lumia Stream.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        // New convenience & UX plugins
        PluginDescriptor {
            id: "sleep-timer",
            name: "Sleep Timer",
            description: "Pauses playback after a countdown or at the end of the current track.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "mini-player",
            name: "Mini Player",
            description: "Switches the window into a compact always-on-top mini player.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Hybrid,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "auto-pause",
            name: "Auto-Pause on Lock & Calls",
            description: "Pauses playback when Windows locks, sleeps, or a microphone becomes active.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "resume-position",
            name: "Resume Playback Position",
            description: "Remembers playback timestamp for long tracks, mixes, and podcasts.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "audio-profiles",
            name: "Audio Profiles per Device",
            description: "Automatically switches equalizer presets and volume per audio output device.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "command-palette",
            name: "Command Palette (Ctrl+K)",
            description: "Quick keyboard search for player actions, presets, and plugins.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "ab-loop",
            name: "A-B Loop & Bookmarks",
            description: "Loops selected track segments and saves quick timestamp bookmarks.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "loudness-normalization",
            name: "Loudness Normalization",
            description: "Smooths volume differences between tracks, music videos, and uploads.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "local-history",
            name: "Local History & Export",
            description: "Records local play history with search and JSON, CSV, or M3U export.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Hybrid,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "quick-track-actions",
            name: "Quick Track Actions",
            description: "One-click copy of track title, timestamped URL, lyrics, or cover art.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        // Issue-driven additions
        PluginDescriptor {
            id: "auto-confirm-when-paused",
            name: "Auto-Confirm When Paused",
            description: "Automatically dismisses YouTube Music 'Continue watching?' pause dialogs.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: true,
        },
        PluginDescriptor {
            id: "playlist-search",
            name: "Playlist Searcher",
            description: "Adds an instant search filter bar to playlist and Liked Music pages.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
    ];
    CATALOG
}

pub fn find_plugin(id: &str) -> Option<&'static PluginDescriptor> {
    catalog().iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_has_unique_ids_and_core_plugins() {
        let mut ids = HashSet::new();
        for p in catalog() {
            assert!(ids.insert(p.id), "duplicate plugin id: {}", p.id);
        }
        assert_eq!(catalog().len(), 50);
        assert!(find_plugin("api-server").is_some());
        assert!(find_plugin("discord").is_some());
        assert!(find_plugin("sponsorblock").is_some());
        assert!(find_plugin("synced-lyrics").is_some());
        assert!(find_plugin("do-not-track").is_some());
        for new_id in [
            "sleep-timer",
            "mini-player",
            "auto-pause",
            "resume-position",
            "audio-profiles",
            "command-palette",
            "ab-loop",
            "loudness-normalization",
            "local-history",
            "quick-track-actions",
            "auto-confirm-when-paused",
            "playlist-search",
        ] {
            assert!(find_plugin(new_id).is_some(), "missing plugin: {new_id}");
        }
    }
}
