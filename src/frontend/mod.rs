use serde::Serialize;

use crate::config::{AppConfig, ThemeCss};
use crate::i18n::{self, Language};
use crate::plugins::registry;

const MUSIC_PLAYER_CSS: &str = include_str!("music_player.css");
const PLUGINS_CSS: &str = include_str!("plugins.css");
const SETTINGS_UI_CSS: &str = include_str!("settings_ui.css");
const BRIDGE_JS: &str = include_str!("bridge.js");
const PLUGINS_JS: &str = include_str!("plugins.js");
const PLUGINS_EXTRA_JS: &str = include_str!("plugins_extra.js");
const SETTINGS_UI_JS: &str = include_str!("settings_ui.js");

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BootstrapPayload<'a> {
    config: &'a AppConfig,
    catalog: &'static [registry::PluginDescriptor],
    themes: Vec<ThemeCssPayload>,
    i18n: std::collections::HashMap<&'static str, &'static str>,
    version: &'static str,
}

#[derive(Serialize)]
struct ThemeCssPayload {
    path: String,
    css: String,
}

pub fn build_sync_state_js(config: &AppConfig, themes: &[ThemeCss]) -> String {
    let lang = Language::from_opt(config.options.language.as_deref());
    let sanitized = config.sanitized_for_frontend();
    let payload = BootstrapPayload {
        config: &sanitized,
        catalog: registry::catalog(),
        themes: themes
            .iter()
            .map(|t| ThemeCssPayload {
                path: t.path.clone(),
                css: t.css.clone(),
            })
            .collect(),
        i18n: i18n::ui_strings(lang),
        version: env!("CARGO_PKG_VERSION"),
    };
    let json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
    format!(
        "if (window.__PEAR_CONTROL__ && typeof window.__PEAR_CONTROL__.syncConfig === 'function') {{ window.__PEAR_CONTROL__.syncConfig({json}); }}"
    )
}

/// Composes the full initialization script injected into WebView2 before page scripts run.
pub fn build_initialization_script(config: &AppConfig, themes: &[ThemeCss]) -> String {
    build_initialization_script_with_options(config, themes, false)
}

/// Composes the initialization script with explicit local/about origin allowance (for `--smoke-test` / `--url`).
pub fn build_initialization_script_with_options(
    config: &AppConfig,
    themes: &[ThemeCss],
    allow_local_and_about: bool,
) -> String {
    let lang = Language::from_opt(config.options.language.as_deref());
    let sanitized = config.sanitized_for_frontend();
    let payload = BootstrapPayload {
        config: &sanitized,
        catalog: registry::catalog(),
        themes: themes
            .iter()
            .map(|t| ThemeCssPayload {
                path: t.path.clone(),
                css: t.css.clone(),
            })
            .collect(),
        i18n: i18n::ui_strings(lang),
        version: env!("CARGO_PKG_VERSION"),
    };
    let bootstrap_json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
    let core_css_json = serde_json::to_string(&format!(
        "{MUSIC_PLAYER_CSS}\n{PLUGINS_CSS}\n{SETTINGS_UI_CSS}"
    ))
    .unwrap_or_else(|_| "\"\"".to_string());

    format!(
        "(function() {{\n\
  if (window !== window.top) return;\n\
  const __pearHost = (location && location.hostname ? location.hostname : \"\").toLowerCase();\n\
  const __pearProto = (location && location.protocol ? location.protocol : \"\").toLowerCase();\n\
  const __pearAllowLocal = {allow_local_and_about};\n\
  const __pearAllowed = __pearHost === \"music.youtube.com\" || (__pearAllowLocal && (__pearProto === \"about:\" || __pearHost === \"127.0.0.1\" || __pearHost === \"localhost\"));\n\
  if (!__pearAllowed) return;\n\
  const __PEAR_BOOTSTRAP__ = {bootstrap_json};\n\
  const __PEAR_CORE_CSS__ = {core_css_json};\n\
  {BRIDGE_JS}\n\
  {PLUGINS_JS}\n\
  {PLUGINS_EXTRA_JS}\n\
  {SETTINGS_UI_JS}\n\
}})();"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialization_script_contains_bootstrap_and_never_uses_inner_html() {
        let cfg = AppConfig::default();
        let script = build_initialization_script(&cfg, &[]);
        assert!(script.contains("__PEAR_BOOTSTRAP__"));
        assert!(script.contains("__PEAR_CONTROL__"));
        assert!(script.contains("__PEAR_PLUGINS__"));
        assert!(script.contains("__PEAR_SETTINGS__"));
        assert!(
            !BRIDGE_JS.contains(".innerHTML")
                && !PLUGINS_JS.contains(".innerHTML")
                && !PLUGINS_EXTRA_JS.contains(".innerHTML")
                && !SETTINGS_UI_JS.contains(".innerHTML")
                && !BRIDGE_JS.contains("outerHTML")
                && !PLUGINS_JS.contains("outerHTML")
                && !PLUGINS_EXTRA_JS.contains("outerHTML")
                && !SETTINGS_UI_JS.contains("outerHTML")
                && !BRIDGE_JS.contains("insertAdjacentHTML")
                && !PLUGINS_JS.contains("insertAdjacentHTML")
                && !PLUGINS_EXTRA_JS.contains("insertAdjacentHTML")
                && !SETTINGS_UI_JS.contains("insertAdjacentHTML"),
            "Frontend JS must never use innerHTML/outerHTML/insertAdjacentHTML due to YouTube Music Trusted Types CSP"
        );
    }

    #[test]
    fn bootstrap_and_sync_scripts_never_expose_backend_secrets() {
        let mut cfg = AppConfig::default();
        cfg.merge_plugin_patch("api-server", &serde_json::json!({ "enabled": true, "secret": "TOP_SECRET_HMAC_KEY_999" }));
        cfg.merge_plugin_patch("scrobbler", &serde_json::json!({
            "scrobblers": {
                "lastfm": { "secret": "TOP_SECRET_LFM_123", "sessionKey": "TOP_SECRET_SK_456" },
                "listenbrainz": { "token": "TOP_SECRET_LB_789" }
            }
        }));
        let init_js = build_initialization_script(&cfg, &[]);
        let sync_js = build_sync_state_js(&cfg, &[]);
        for js in [&init_js, &sync_js] {
            assert!(!js.contains("TOP_SECRET_HMAC_KEY_999"));
            assert!(!js.contains("TOP_SECRET_LFM_123"));
            assert!(!js.contains("TOP_SECRET_SK_456"));
            assert!(!js.contains("TOP_SECRET_LB_789"));
        }
    }
}
