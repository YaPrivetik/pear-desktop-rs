use std::collections::HashMap;

use tracing::warn;
use tray_icon::menu::{Menu, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{TrayIcon, TrayIconBuilder};

use crate::app::icon;
use crate::i18n::{Language, tr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    PlayPause,
    Previous,
    Next,
    Like,
    Dislike,
    ShowHide,
    Settings,
    Quit,
}

pub struct AppTray {
    pub _tray: TrayIcon,
    pub actions: HashMap<MenuId, TrayAction>,
}

impl AppTray {
    pub fn create(lang: Language) -> Option<Self> {
        let Some(ico) = icon::tray_icon_image() else {
            warn!("Failed to build tray icon image");
            return None;
        };

        let menu = Menu::new();
        let mut actions = HashMap::new();

        let play_pause = MenuItem::new(tr(lang, "tray.play_pause"), true, None);
        let prev = MenuItem::new(tr(lang, "tray.previous"), true, None);
        let next = MenuItem::new(tr(lang, "tray.next"), true, None);
        let like = MenuItem::new(tr(lang, "tray.like"), true, None);
        let dislike = MenuItem::new(tr(lang, "tray.dislike"), true, None);
        let show_hide = MenuItem::new(tr(lang, "tray.show_hide"), true, None);
        let settings = MenuItem::new(tr(lang, "tray.settings"), true, None);
        let quit = MenuItem::new(tr(lang, "tray.quit"), true, None);

        actions.insert(play_pause.id().clone(), TrayAction::PlayPause);
        actions.insert(prev.id().clone(), TrayAction::Previous);
        actions.insert(next.id().clone(), TrayAction::Next);
        actions.insert(like.id().clone(), TrayAction::Like);
        actions.insert(dislike.id().clone(), TrayAction::Dislike);
        actions.insert(show_hide.id().clone(), TrayAction::ShowHide);
        actions.insert(settings.id().clone(), TrayAction::Settings);
        actions.insert(quit.id().clone(), TrayAction::Quit);

        let _ = menu.append_items(&[
            &play_pause,
            &prev,
            &next,
            &PredefinedMenuItem::separator(),
            &like,
            &dislike,
            &PredefinedMenuItem::separator(),
            &show_hide,
            &settings,
            &PredefinedMenuItem::separator(),
            &quit,
        ]);

        match TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("Pear Desktop")
            .with_icon(ico)
            .build()
        {
            Ok(tray) => Some(Self {
                _tray: tray,
                actions,
            }),
            Err(e) => {
                warn!("Failed to create tray icon: {}", e);
                None
            }
        }
    }
}
