use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tracing::{debug, warn};

pub const DEFAULT_YTM_URL: &str = "https://music.youtube.com";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct WindowSizeConfig {
    pub width: u32,
    pub height: u32,
}

impl Default for WindowSizeConfig {
    fn default() -> Self {
        Self {
            width: 1100,
            height: 550,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct WindowPositionConfig {
    pub x: i32,
    pub y: i32,
}

impl Default for WindowPositionConfig {
    fn default() -> Self {
        Self { x: -1, y: -1 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub tray: bool,
    pub app_visible: bool,
    pub auto_updates: bool,
    pub always_on_top: bool,
    pub hide_menu: bool,
    pub hide_menu_warned: bool,
    pub start_at_login: bool,
    pub disable_hardware_acceleration: bool,
    pub remove_upgrade_button: bool,
    pub restart_on_config_changes: bool,
    pub tray_click_play_pause: bool,
    pub auto_reset_app_cache: bool,
    pub resume_on_start: bool,
    pub like_buttons: String,
    pub swap_like_buttons_order: bool,
    pub proxy: String,
    pub starting_page: String,
    pub override_user_agent: bool,
    pub use_podcast_participant_as_artist: bool,
    pub themes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_window_title: Option<String>,
}

impl Default for AppOptions {
    fn default() -> Self {
        Self {
            language: None,
            tray: false,
            app_visible: true,
            auto_updates: true,
            always_on_top: false,
            hide_menu: false,
            hide_menu_warned: false,
            start_at_login: false,
            disable_hardware_acceleration: false,
            remove_upgrade_button: false,
            restart_on_config_changes: false,
            tray_click_play_pause: false,
            auto_reset_app_cache: false,
            resume_on_start: true,
            like_buttons: String::new(),
            swap_like_buttons_order: false,
            proxy: String::new(),
            starting_page: String::new(),
            override_user_agent: false,
            use_podcast_participant_as_artist: false,
            themes: Vec::new(),
            custom_window_title: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppConfig {
    #[serde(rename = "window-size")]
    pub window_size: WindowSizeConfig,
    #[serde(rename = "window-maximized")]
    pub window_maximized: bool,
    #[serde(rename = "window-position")]
    pub window_position: WindowPositionConfig,
    pub url: String,
    pub options: AppOptions,
    pub plugins: BTreeMap<String, serde_json::Value>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut cfg = Self {
            window_size: WindowSizeConfig::default(),
            window_maximized: false,
            window_position: WindowPositionConfig::default(),
            url: DEFAULT_YTM_URL.to_string(),
            options: AppOptions::default(),
            plugins: BTreeMap::new(),
        };
        cfg.ensure_default_plugins();
        cfg
    }
}

fn is_valid_ytm_url(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h.eq_ignore_ascii_case("music.youtube.com"))
    })
}

impl AppConfig {
    /// Seeds missing entries for plugins marked `default_enabled` without overriding user choices.
    pub fn ensure_default_plugins(&mut self) {
        for p in crate::plugins::registry::catalog() {
            if p.default_enabled {
                self.plugins
                    .entry(p.id.to_string())
                    .or_insert_with(|| serde_json::json!({ "enabled": true }));
            }
        }
    }

    /// Returns true if the given plugin is explicitly enabled in config.
    pub fn is_plugin_enabled(&self, plugin_id: &str) -> bool {
        self.plugins
            .get(plugin_id)
            .and_then(|v| v.get("enabled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    /// Reads typed plugin configuration merged with `T::default()` for missing fields.
    pub fn plugin_config<T>(&self, plugin_id: &str) -> T
    where
        T: Default + Serialize + DeserializeOwned,
    {
        let mut base = serde_json::to_value(T::default()).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(existing) = self.plugins.get(plugin_id) {
            merge_json(&mut base, existing);
        }
        serde_json::from_value(base).unwrap_or_default()
    }

    /// Writes typed plugin configuration.
    pub fn set_plugin_config<T>(&mut self, plugin_id: &str, value: &T)
    where
        T: Serialize,
    {
        if let Ok(json_val) = serde_json::to_value(value) {
            self.plugins.insert(plugin_id.to_string(), json_val);
        }
    }

    /// Sets only the `enabled` field of a plugin, preserving its remaining settings.
    pub fn set_plugin_enabled(&mut self, plugin_id: &str, enabled: bool) {
        let entry = self
            .plugins
            .entry(plugin_id.to_string())
            .or_insert_with(|| serde_json::json!({}));
        if let Some(obj) = entry.as_object_mut() {
            obj.insert("enabled".to_string(), serde_json::Value::Bool(enabled));
        } else {
            *entry = serde_json::json!({ "enabled": enabled });
        }
    }

    /// Merges a partial JSON patch into a plugin's config object.
    pub fn merge_plugin_patch(&mut self, plugin_id: &str, patch: &serde_json::Value) {
        let entry = self
            .plugins
            .entry(plugin_id.to_string())
            .or_insert_with(|| serde_json::json!({}));
        merge_json(entry, patch);
    }

    /// Returns the startup URL taking `resumeOnStart` and `startingPage` into account.
    pub fn effective_startup_url(&self, cli_override: Option<&str>) -> String {
        if let Some(raw) = cli_override {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return normalize_ytm_url(trimmed);
            }
        }
        if !self.options.starting_page.trim().is_empty() {
            let page = self.options.starting_page.trim();
            if page.starts_with("http://") || page.starts_with("https://") {
                if is_valid_ytm_url(page) {
                    return page.to_string();
                }
            } else {
                let slash = if page.starts_with('/') { "" } else { "/" };
                return format!("{DEFAULT_YTM_URL}{slash}{page}");
            }
        }
        if self.options.resume_on_start && is_valid_ytm_url(&self.url) {
            return self.url.clone();
        }
        DEFAULT_YTM_URL.to_string()
    }

    /// Returns a clone with backend secrets redacted for injection into `window.__PEAR_BOOTSTRAP__`.
    pub fn sanitized_for_frontend(&self) -> Self {
        let mut copy = self.clone();
        if let Some(api_obj) = copy.plugins.get_mut("api-server").and_then(|v| v.as_object_mut()) {
            let has_secret = api_obj
                .get("secret")
                .and_then(|v| v.as_str())
                .is_some_and(|s| !s.trim().is_empty());
            api_obj.insert("hasSecret".to_string(), serde_json::Value::Bool(has_secret));
            api_obj.remove("secret");
        }
        if let Some(scrob_obj) = copy.plugins.get_mut("scrobbler").and_then(|v| v.as_object_mut())
            && let Some(scrobblers) = scrob_obj.get_mut("scrobblers").and_then(|v| v.as_object_mut())
        {
            if let Some(lfm) = scrobblers.get_mut("lastfm").and_then(|v| v.as_object_mut()) {
                for (field, flag) in [
                    ("secret", "hasSecret"),
                    ("sessionKey", "hasSessionKey"),
                    ("token", "hasToken"),
                ] {
                    if let Some(val) = lfm.get(field).and_then(|v| v.as_str()) {
                        let non_empty = !val.trim().is_empty();
                        lfm.insert(flag.to_string(), serde_json::Value::Bool(non_empty));
                        lfm.insert(field.to_string(), serde_json::Value::String(String::new()));
                    }
                }
            }
            if let Some(lb) = scrobblers.get_mut("listenbrainz").and_then(|v| v.as_object_mut())
                && let Some(val) = lb.get("token").and_then(|v| v.as_str())
            {
                let non_empty = !val.trim().is_empty();
                lb.insert("hasToken".to_string(), serde_json::Value::Bool(non_empty));
                lb.insert("token".to_string(), serde_json::Value::String(String::new()));
            }
        }
        copy
    }
}

pub fn normalize_ytm_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("youtubemusic://") {
        let path = rest.trim_start_matches('/');
        if path.is_empty() {
            return DEFAULT_YTM_URL.to_string();
        }
        if path.starts_with("http://") || path.starts_with("https://") {
            return path.to_string();
        }
        return format!("{DEFAULT_YTM_URL}/{path}");
    }
    trimmed.to_string()
}

pub fn merge_json(target: &mut serde_json::Value, patch: &serde_json::Value) {
    match (target, patch) {
        (serde_json::Value::Object(target_map), serde_json::Value::Object(patch_map)) => {
            for (k, v) in patch_map {
                match target_map.get_mut(k) {
                    Some(existing) if existing.is_object() && v.is_object() => {
                        merge_json(existing, v);
                    }
                    _ => {
                        target_map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (target_slot, patch_val) => {
            *target_slot = patch_val.clone();
        }
    }
}

#[derive(Debug, Clone)]
pub struct ThemeCss {
    pub path: String,
    pub css: String,
}

/// Thread-safe persistent config store backed by atomic JSON writes.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    config_dir: PathBuf,
    config_path: PathBuf,
    inner: Arc<RwLock<AppConfig>>,
    save_lock: Arc<Mutex<()>>,
}

impl ConfigStore {
    pub fn default_config_dir() -> PathBuf {
        if let Some(env_os) = std::env::var_os("PEAR_CONFIG_DIR") {
            let env_str = env_os.to_string_lossy();
            let trimmed = env_str.trim();
            let unquoted = trimmed
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .map(str::trim)
                .unwrap_or(trimmed);
            if !unquoted.is_empty() {
                return PathBuf::from(unquoted);
            }
        }
        ProjectDirs::from("com.github.pear-devs", "pear-devs", "pear-desktop-rs")
            .map(|d| d.config_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".pear-desktop-rs"))
    }

    pub fn load_default() -> Self {
        Self::load_from_dir(Self::default_config_dir())
    }

    pub fn load_from_dir(dir: impl AsRef<Path>) -> Self {
        let config_dir = dir.as_ref().to_path_buf();
        if let Err(e) = fs::create_dir_all(&config_dir) {
            warn!("Failed to create config directory {:?}: {}", config_dir, e);
        }
        let config_path = config_dir.join("config.json");
        let mut parsed = match fs::read_to_string(&config_path) {
            Ok(raw) => {
                let clean = raw.trim_start_matches('\u{FEFF}');
                match serde_json::from_str::<AppConfig>(clean) {
                    Ok(cfg) => cfg,
                    Err(e) => {
                        warn!("Corrupt config.json at {:?}, using defaults: {}", config_path, e);
                        let corrupt_path = config_dir.join("config.json.corrupt");
                        if !corrupt_path.exists() {
                            let _ = fs::rename(&config_path, &corrupt_path)
                                .or_else(|_| fs::copy(&config_path, &corrupt_path).map(|_| ()));
                        }
                        AppConfig::default()
                    }
                }
            }
            Err(_) => AppConfig::default(),
        };
        parsed.ensure_default_plugins();
        let store = Self {
            config_dir,
            config_path,
            inner: Arc::new(RwLock::new(parsed)),
            save_lock: Arc::new(Mutex::new(())),
        };
        if !store.config_path.exists() {
            let _ = store.save();
        }
        store
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn webview_data_dir(&self) -> PathBuf {
        self.config_dir.join("webview")
    }

    pub fn get(&self) -> AppConfig {
        self.inner
            .read()
            .unwrap_or_else(|e| {
                warn!("config RwLock poisoned on read; recovering inner state");
                e.into_inner()
            })
            .clone()
    }

    pub fn update<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&mut AppConfig) -> R,
    {
        let result = {
            let mut guard = self.inner.write().unwrap_or_else(|e| {
                warn!("config RwLock poisoned on write; recovering inner state");
                e.into_inner()
            });
            f(&mut guard)
        };
        if let Err(e) = self.save() {
            warn!("Failed to persist config.json: {}", e);
        }
        result
    }

    pub fn save(&self) -> std::io::Result<()> {
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};

        static SAVE_SEQ: AtomicU64 = AtomicU64::new(0);

        let _save_guard = self.save_lock.lock().unwrap_or_else(|e| {
            warn!("config save Mutex poisoned; recovering inner guard");
            e.into_inner()
        });
        fs::create_dir_all(&self.config_dir)?;
        let snapshot = self.get();
        let json = serde_json::to_string_pretty(&snapshot)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = self
            .config_dir
            .join(format!("config.json.{}.{}.tmp", std::process::id(), seq));
        {
            let mut file = fs::File::create(&tmp_path)?;
            file.write_all(json.as_bytes())?;
            file.sync_all()?;
        }

        let mut last_err = None;
        for attempt in 0..5 {
            match fs::rename(&tmp_path, &self.config_path) {
                Ok(()) => {
                    debug!("Saved config to {:?}", self.config_path);
                    return Ok(());
                }
                Err(e)
                    if attempt < 4
                        && (e.kind() == std::io::ErrorKind::PermissionDenied
                            || e.raw_os_error() == Some(32)
                            || e.raw_os_error() == Some(5)) =>
                {
                    last_err = Some(e);
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(e) => {
                    last_err = Some(e);
                    break;
                }
            }
        }
        let _ = fs::remove_file(&tmp_path);
        Err(last_err.unwrap_or_else(|| std::io::Error::other("config rename failed")))
    }

    /// Reads valid `.css` theme files referenced in `options.themes` (regular files <= 2 MiB).
    pub fn load_theme_css(&self) -> Vec<ThemeCss> {
        const MAX_THEME_BYTES: u64 = 2 * 1024 * 1024;
        let cfg = self.get();
        let mut out = Vec::new();
        for theme_path in cfg.options.themes {
            let path = Path::new(&theme_path);
            let is_css = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("css"));
            if !is_css {
                warn!("Rejected non-CSS theme path: {}", theme_path);
                continue;
            }
            match fs::metadata(path) {
                Ok(meta) if meta.is_file() && meta.len() <= MAX_THEME_BYTES => {}
                Ok(meta) => {
                    warn!(
                        "Rejected theme CSS {} (is_file={}, bytes={})",
                        theme_path,
                        meta.is_file(),
                        meta.len()
                    );
                    continue;
                }
                Err(e) => {
                    warn!("Failed to stat theme CSS {}: {}", theme_path, e);
                    continue;
                }
            }
            match fs::read_to_string(path) {
                Ok(css) => out.push(ThemeCss {
                    path: theme_path,
                    css: css.trim_start_matches('\u{FEFF}').to_string(),
                }),
                Err(e) => warn!("Failed to read theme CSS {}: {}", theme_path, e),
            }
        }
        out
    }

    /// Applies a single allowlisted option key/value update from the UI.
    pub fn set_option_value(&self, key: &str, value: &serde_json::Value) -> bool {
        const ALLOWED_UI_OPTION_KEYS: &[&str] = &[
            "alwaysOnTop",
            "appVisible",
            "autoUpdates",
            "tray",
            "trayClickPlayPause",
            "startAtLogin",
            "resumeOnStart",
            "removeUpgradeButton",
            "swapLikeButtonsOrder",
            "hideMenu",
            "language",
            "likeButtons",
            "startingPage",
            "proxy",
            "overrideUserAgent",
            "customWindowTitle",
            "disableHardwareAcceleration",
        ];
        if !ALLOWED_UI_OPTION_KEYS.contains(&key) {
            warn!("Rejected non-allowlisted option update key: {}", key);
            return false;
        }
        self.update(|cfg| {
            let Ok(mut opts_val) = serde_json::to_value(&cfg.options) else {
                return false;
            };
            let Some(obj) = opts_val.as_object_mut() else {
                return false;
            };
            obj.insert(key.to_string(), value.clone());
            match serde_json::from_value::<AppOptions>(opts_val) {
                Ok(updated) => {
                    cfg.options = updated;
                    true
                }
                Err(e) => {
                    warn!("Invalid app option {}={}: {}", key, value, e);
                    false
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn default_config_matches_pear_desktop_schema() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.window_size.width, 1100);
        assert_eq!(cfg.window_size.height, 550);
        assert_eq!(cfg.url, "https://music.youtube.com");
        assert!(cfg.options.resume_on_start);
        assert!(cfg.options.app_visible);
        assert!(!cfg.options.tray);
    }

    #[test]
    fn atomic_save_and_reload_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        store.update(|c| {
            c.options.always_on_top = true;
            c.options.like_buttons = "force".to_string();
            c.set_plugin_enabled("discord", true);
            c.merge_plugin_patch("api-server", &serde_json::json!({ "enabled": true, "port": 26539 }));
        });

        let reloaded = ConfigStore::load_from_dir(tmp.path()).get();
        assert!(reloaded.options.always_on_top);
        assert_eq!(reloaded.options.like_buttons, "force");
        assert!(reloaded.is_plugin_enabled("discord"));
        assert!(reloaded.is_plugin_enabled("api-server"));
        assert_eq!(reloaded.plugins["api-server"]["port"], 26539);
    }

    #[test]
    fn default_enabled_plugins_seeded_and_user_disable_preserved() {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        let cfg = store.get();
        assert!(cfg.is_plugin_enabled("do-not-track"));
        assert!(cfg.is_plugin_enabled("in-app-menu"));
        assert!(cfg.is_plugin_enabled("navigation"));
        assert!(cfg.is_plugin_enabled("shortcuts"));
        assert!(cfg.is_plugin_enabled("taskbar-mediacontrol"));

        store.update(|c| c.set_plugin_enabled("do-not-track", false));
        let reloaded = ConfigStore::load_from_dir(tmp.path()).get();
        assert!(!reloaded.is_plugin_enabled("do-not-track"));
    }

    #[test]
    fn handles_utf8_bom_in_config_json() {
        let tmp = TempDir::new().unwrap();
        let with_bom = "\u{FEFF}{\"url\":\"https://music.youtube.com/explore\",\"options\":{\"alwaysOnTop\":true}}";
        fs::write(tmp.path().join("config.json"), with_bom).unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        assert_eq!(store.get().url, "https://music.youtube.com/explore");
        assert!(store.get().options.always_on_top);
    }

    #[test]
    fn corrupt_config_falls_back_gracefully() {
        let tmp = TempDir::new().unwrap();
        fs::write(tmp.path().join("config.json"), "{not valid json!!!").unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        assert_eq!(store.get().url, DEFAULT_YTM_URL);
    }

    #[test]
    fn startup_url_resolution_priority() {
        let mut cfg = AppConfig {
            url: "https://music.youtube.com/watch?v=abc".to_string(),
            ..Default::default()
        };
        assert_eq!(cfg.effective_startup_url(None), "https://music.youtube.com/watch?v=abc");

        cfg.options.starting_page = "library".to_string();
        assert_eq!(cfg.effective_startup_url(None), "https://music.youtube.com/library");

        assert_eq!(
            cfg.effective_startup_url(Some("youtubemusic://watch?v=xyz")),
            "https://music.youtube.com/watch?v=xyz"
        );

        cfg.options.starting_page = "https://evil.example/phish".to_string();
        assert_eq!(cfg.effective_startup_url(None), "https://music.youtube.com/watch?v=abc");
    }

    #[test]
    fn set_option_value_rejects_themes_and_unknown_keys() {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        assert!(!store.set_option_value("themes", &serde_json::json!(["C:\\Windows\\win.ini"])));
        assert!(!store.set_option_value("unknownKey", &serde_json::json!(true)));
        assert!(store.get().options.themes.is_empty());
        assert!(store.set_option_value("alwaysOnTop", &serde_json::json!(true)));
        assert!(store.get().options.always_on_top);
    }

    #[test]
    fn load_theme_css_rejects_non_css_and_oversized_files() {
        let tmp = TempDir::new().unwrap();
        let non_css = tmp.path().join("id_rsa");
        let big_css = tmp.path().join("big.css");
        let ok_css = tmp.path().join("ok.css");
        fs::write(&non_css, "SECRET KEY").unwrap();
        fs::write(&big_css, vec![b'a'; 2 * 1024 * 1024 + 16]).unwrap();
        fs::write(&ok_css, "body { color: red; }").unwrap();

        let store = ConfigStore::load_from_dir(tmp.path());
        store.update(|c| {
            c.options.themes = vec![
                non_css.to_string_lossy().into_owned(),
                big_css.to_string_lossy().into_owned(),
                ok_css.to_string_lossy().into_owned(),
            ];
        });
        let loaded = store.load_theme_css();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].css, "body { color: red; }");
    }

    #[test]
    fn concurrent_updates_preserve_valid_config_json() {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let st = store.clone();
                std::thread::spawn(move || {
                    for j in 0..10 {
                        st.update(|c| {
                            c.window_size.width = 900 + i * 10 + j;
                        });
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let raw = fs::read_to_string(store.config_path()).unwrap();
        let parsed: AppConfig = serde_json::from_str(&raw).unwrap();
        assert!(parsed.window_size.width >= 900);
    }

    #[test]
    fn sanitized_for_frontend_strips_backend_secrets() {
        let mut cfg = AppConfig::default();
        cfg.merge_plugin_patch("api-server", &serde_json::json!({ "enabled": true, "secret": "super-secret" }));
        cfg.merge_plugin_patch("scrobbler", &serde_json::json!({
            "scrobblers": {
                "lastfm": { "secret": "lfm-secret", "sessionKey": "lfm-sk", "token": "lfm-tok" },
                "listenbrainz": { "token": "lb-secret-tok" }
            }
        }));
        let san = cfg.sanitized_for_frontend();
        assert!(san.plugins["api-server"].get("secret").is_none());
        assert_eq!(san.plugins["scrobbler"]["scrobblers"]["lastfm"]["secret"], "");
        assert_eq!(san.plugins["scrobbler"]["scrobblers"]["lastfm"]["hasSecret"], true);
        assert_eq!(san.plugins["scrobbler"]["scrobblers"]["lastfm"]["sessionKey"], "");
        assert_eq!(san.plugins["scrobbler"]["scrobblers"]["listenbrainz"]["token"], "");
        assert_eq!(san.plugins["scrobbler"]["scrobblers"]["listenbrainz"]["hasToken"], true);
    }
}
