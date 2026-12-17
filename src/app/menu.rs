use std::collections::HashMap;

use muda::{CheckMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tracing::warn;

use crate::config::AppConfig;
use crate::i18n::{Language, tr};
use crate::plugins::registry;

#[derive(Debug, Clone)]
pub enum MenuAction {
    OpenSettings,
    TogglePlugin(String),
    ToggleOption(&'static str),
    AddTheme,
    Reload,
    ToggleDevTools,
    ToggleFullscreen,
    GoBack,
    GoForward,
    GoHome,
    About,
    Quit,
}

pub struct AppMenuBar {
    pub menu: Menu,
    pub actions: HashMap<MenuId, MenuAction>,
    plugin_checks: HashMap<String, CheckMenuItem>,
    option_checks: HashMap<&'static str, CheckMenuItem>,
}

impl AppMenuBar {
    pub fn build(cfg: &AppConfig) -> Self {
        let lang = Language::from_opt(cfg.options.language.as_deref());
        let menu = Menu::new();
        let mut actions = HashMap::new();
        let mut plugin_checks = HashMap::new();
        let mut option_checks = HashMap::new();

        // Plugins submenu
        let plugins_sub = Submenu::new(tr(lang, "menu.plugins"), true);
        let open_settings_item = MenuItem::new(tr(lang, "menu.open_settings"), true, None);
        actions.insert(open_settings_item.id().clone(), MenuAction::OpenSettings);
        let _ = plugins_sub.append(&open_settings_item);
        let _ = plugins_sub.append(&PredefinedMenuItem::separator());

        for p in registry::catalog() {
            let checked = cfg.is_plugin_enabled(p.id);
            let item = CheckMenuItem::new(p.name, true, checked, None);
            actions.insert(item.id().clone(), MenuAction::TogglePlugin(p.id.to_string()));
            plugin_checks.insert(p.id.to_string(), item.clone());
            let _ = plugins_sub.append(&item);
        }
        let _ = plugins_sub.append(&PredefinedMenuItem::separator());
        let quit_item = MenuItem::new(tr(lang, "menu.quit"), true, None);
        actions.insert(quit_item.id().clone(), MenuAction::Quit);
        let _ = plugins_sub.append(&quit_item);
        let _ = menu.append(&plugins_sub);

        // Options submenu
        let opts_sub = Submenu::new(tr(lang, "menu.options"), true);
        let opt_defs: &[(&'static str, &'static str, bool)] = &[
            ("alwaysOnTop", "menu.always_on_top", cfg.options.always_on_top),
            ("tray", "menu.tray", cfg.options.tray),
            ("startMinimized", "menu.start_minimized", !cfg.options.app_visible),
            ("startAtLogin", "menu.start_at_login", cfg.options.start_at_login),
            ("resumeOnStart", "menu.resume_on_start", cfg.options.resume_on_start),
            (
                "removeUpgradeButton",
                "menu.remove_upgrade_button",
                cfg.options.remove_upgrade_button,
            ),
            ("hideMenu", "menu.hide_menu", cfg.options.hide_menu),
        ];
        for &(key, label_key, checked) in opt_defs {
            let item = CheckMenuItem::new(tr(lang, label_key), true, checked, None);
            actions.insert(item.id().clone(), MenuAction::ToggleOption(key));
            option_checks.insert(key, item.clone());
            let _ = opts_sub.append(&item);
        }
        let _ = opts_sub.append(&PredefinedMenuItem::separator());
        let add_theme = MenuItem::new(tr(lang, "menu.themes"), true, None);
        actions.insert(add_theme.id().clone(), MenuAction::AddTheme);
        let _ = opts_sub.append(&add_theme);
        let _ = menu.append(&opts_sub);

        // View submenu
        let view_sub = Submenu::new(tr(lang, "menu.view"), true);
        let reload = MenuItem::new(tr(lang, "menu.reload"), true, None);
        let devtools = MenuItem::new(tr(lang, "menu.devtools"), true, None);
        let fullscreen = MenuItem::new(tr(lang, "menu.fullscreen"), true, None);
        actions.insert(reload.id().clone(), MenuAction::Reload);
        actions.insert(devtools.id().clone(), MenuAction::ToggleDevTools);
        actions.insert(fullscreen.id().clone(), MenuAction::ToggleFullscreen);
        let _ = view_sub.append_items(&[&reload, &devtools, &fullscreen]);
        let _ = menu.append(&view_sub);

        // Navigation submenu
        let nav_sub = Submenu::new(tr(lang, "menu.navigation"), true);
        let back = MenuItem::new(tr(lang, "menu.back"), true, None);
        let fwd = MenuItem::new(tr(lang, "menu.forward"), true, None);
        let home = MenuItem::new(tr(lang, "menu.home"), true, None);
        actions.insert(back.id().clone(), MenuAction::GoBack);
        actions.insert(fwd.id().clone(), MenuAction::GoForward);
        actions.insert(home.id().clone(), MenuAction::GoHome);
        let _ = nav_sub.append_items(&[&back, &fwd, &home]);
        let _ = menu.append(&nav_sub);

        // Help submenu
        let help_sub = Submenu::new(tr(lang, "menu.help"), true);
        let about = MenuItem::new(tr(lang, "menu.about"), true, None);
        actions.insert(about.id().clone(), MenuAction::About);
        let _ = help_sub.append(&about);
        let _ = menu.append(&help_sub);

        Self {
            menu,
            actions,
            plugin_checks,
            option_checks,
        }
    }

    pub fn attach_to_window(&self, window: &tao::window::Window) {
        #[cfg(windows)]
        {
            use tao::platform::windows::WindowExtWindows;
            let hwnd = window.hwnd();
            unsafe {
                if let Err(e) = self.menu.init_for_hwnd(hwnd) {
                    warn!("Failed to attach muda menu to HWND: {}", e);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = window;
        }
    }

    pub fn set_visible(&self, window: &tao::window::Window, visible: bool) {
        #[cfg(windows)]
        {
            use tao::platform::windows::WindowExtWindows;
            let hwnd = window.hwnd();
            let _ = unsafe {
                if visible {
                    self.menu.show_for_hwnd(hwnd)
                } else {
                    self.menu.hide_for_hwnd(hwnd)
                }
            };
        }
        #[cfg(not(windows))]
        {
            let _ = (window, visible);
        }
    }

    pub fn sync_checks(&self, cfg: &AppConfig) {
        for (id, item) in &self.plugin_checks {
            item.set_checked(cfg.is_plugin_enabled(id));
        }
        if let Some(c) = self.option_checks.get("alwaysOnTop") {
            c.set_checked(cfg.options.always_on_top);
        }
        if let Some(c) = self.option_checks.get("tray") {
            c.set_checked(cfg.options.tray);
        }
        if let Some(c) = self.option_checks.get("startMinimized") {
            c.set_checked(!cfg.options.app_visible);
        }
        if let Some(c) = self.option_checks.get("startAtLogin") {
            c.set_checked(cfg.options.start_at_login);
        }
        if let Some(c) = self.option_checks.get("resumeOnStart") {
            c.set_checked(cfg.options.resume_on_start);
        }
        if let Some(c) = self.option_checks.get("removeUpgradeButton") {
            c.set_checked(cfg.options.remove_upgrade_button);
        }
        if let Some(c) = self.option_checks.get("hideMenu") {
            c.set_checked(cfg.options.hide_menu);
        }
    }
}
