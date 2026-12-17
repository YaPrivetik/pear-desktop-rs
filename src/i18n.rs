use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    En,
    Ru,
}

impl Language {
    pub fn from_opt(opt: Option<&str>) -> Self {
        if let Some(code) = opt {
            let lower = code.trim().to_ascii_lowercase();
            if lower.starts_with("ru") {
                return Self::Ru;
            }
            if lower.starts_with("en") {
                return Self::En;
            }
        }
        Self::detect_system()
    }

    pub fn detect_system() -> Self {
        #[cfg(windows)]
        {
            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;
            use windows::Win32::System::Registry::{
                HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW,
            };
            use windows::core::PCWSTR;

            let subkey: Vec<u16> = OsStr::new(r"Control Panel\International")
                .encode_wide()
                .chain(Some(0))
                .collect();
            let val_name: Vec<u16> = OsStr::new("LocaleName")
                .encode_wide()
                .chain(Some(0))
                .collect();
            let mut buf = [0u16; 64];
            let mut byte_len = (buf.len() * std::mem::size_of::<u16>()) as u32;
            let status = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    PCWSTR(subkey.as_ptr()),
                    PCWSTR(val_name.as_ptr()),
                    RRF_RT_REG_SZ,
                    None,
                    Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
                    Some(&mut byte_len),
                )
            };
            if status.is_ok() && byte_len >= 2 {
                let len = (byte_len as usize / 2).saturating_sub(1);
                let locale = String::from_utf16_lossy(&buf[..len]).to_ascii_lowercase();
                if locale.starts_with("ru") {
                    return Self::Ru;
                }
                if locale.starts_with("en") {
                    return Self::En;
                }
            }
        }
        for var in ["LANG", "LC_ALL", "LC_MESSAGES"] {
            if let Ok(val) = std::env::var(var)
                && val.to_ascii_lowercase().starts_with("ru")
            {
                return Self::Ru;
            }
        }
        Self::En
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ru => "ru",
        }
    }
}

pub fn tr(lang: Language, key: &str) -> &'static str {
    match (lang, key) {
        (Language::Ru, "app.title") => "Pear Desktop",
        (Language::Ru, "menu.plugins") => "Плагины",
        (Language::Ru, "menu.options") => "Настройки",
        (Language::Ru, "menu.view") => "Вид",
        (Language::Ru, "menu.navigation") => "Навигация",
        (Language::Ru, "menu.help") => "Справка",
        (Language::Ru, "menu.open_settings") => "Открыть настройки плагинов...",
        (Language::Ru, "menu.always_on_top") => "Поверх всех окон",
        (Language::Ru, "menu.tray") => "Иконка в трее",
        (Language::Ru, "menu.start_minimized") => "Запускать свёрнутым в трей",
        (Language::Ru, "menu.start_at_login") => "Запуск при входе в систему",
        (Language::Ru, "menu.resume_on_start") => "Продолжать с последнего трека",
        (Language::Ru, "menu.remove_upgrade_button") => "Скрыть кнопку Upgrade",
        (Language::Ru, "menu.hide_menu") => "Скрыть меню (Alt)",
        (Language::Ru, "menu.themes") => "Добавить CSS тему...",
        (Language::Ru, "menu.reload") => "Перезагрузить",
        (Language::Ru, "menu.devtools") => "DevTools",
        (Language::Ru, "menu.fullscreen") => "Полный экран",
        (Language::Ru, "menu.back") => "Назад",
        (Language::Ru, "menu.forward") => "Вперёд",
        (Language::Ru, "menu.home") => "Главная",
        (Language::Ru, "menu.about") => "О программе Pear Desktop (Rust)",
        (Language::Ru, "menu.quit") => "Выход",
        (Language::Ru, "tray.play_pause") => "Пауза / Воспроизведение",
        (Language::Ru, "tray.previous") => "Предыдущий трек",
        (Language::Ru, "tray.next") => "Следующий трек",
        (Language::Ru, "tray.like") => "Лайк треку",
        (Language::Ru, "tray.dislike") => "Дизлайк треку",
        (Language::Ru, "tray.show_hide") => "Показать / Скрыть окно",
        (Language::Ru, "tray.settings") => "Настройки",
        (Language::Ru, "tray.quit") => "Выход",
        (Language::Ru, "settings.title") => "Настройки Pear Desktop",
        (Language::Ru, "settings.plugins") => "Плагины",
        (Language::Ru, "settings.options") => "Опции",
        (Language::Ru, "settings.themes") => "Темы CSS",
        (Language::Ru, "settings.about") => "Статус",
        (Language::Ru, "settings.search_placeholder") => "Поиск плагинов...",
        (Language::Ru, "settings.all_categories") => "Все категории",
        (Language::Ru, "settings.enabled_only") => "Включённые",
        (Language::Ru, "settings.add_css") => "+ Добавить CSS файл",
        (Language::Ru, "settings.remove") => "Удалить",

        (_, "app.title") => "Pear Desktop",
        (_, "menu.plugins") => "Plugins",
        (_, "menu.options") => "Options",
        (_, "menu.view") => "View",
        (_, "menu.navigation") => "Navigation",
        (_, "menu.help") => "Help",
        (_, "menu.open_settings") => "Open Plugin Settings...",
        (_, "menu.always_on_top") => "Always on top",
        (_, "menu.tray") => "System tray",
        (_, "menu.start_minimized") => "Start minimized to tray",
        (_, "menu.start_at_login") => "Start at login",
        (_, "menu.resume_on_start") => "Resume last song on start",
        (_, "menu.remove_upgrade_button") => "Remove Upgrade button",
        (_, "menu.hide_menu") => "Hide menu",
        (_, "menu.themes") => "Add CSS theme...",
        (_, "menu.reload") => "Reload",
        (_, "menu.devtools") => "Toggle DevTools",
        (_, "menu.fullscreen") => "Fullscreen",
        (_, "menu.back") => "Back",
        (_, "menu.forward") => "Forward",
        (_, "menu.home") => "Home",
        (_, "menu.about") => "About Pear Desktop (Rust)",
        (_, "menu.quit") => "Quit",
        (_, "tray.play_pause") => "Play / Pause",
        (_, "tray.previous") => "Previous",
        (_, "tray.next") => "Next",
        (_, "tray.like") => "Like track",
        (_, "tray.dislike") => "Dislike track",
        (_, "tray.show_hide") => "Show / Hide",
        (_, "tray.settings") => "Settings",
        (_, "tray.quit") => "Quit",
        (_, "settings.title") => "Pear Desktop Settings",
        (_, "settings.plugins") => "Plugins",
        (_, "settings.options") => "Options",
        (_, "settings.themes") => "CSS Themes",
        (_, "settings.about") => "Status",
        (_, "settings.search_placeholder") => "Search plugins...",
        (_, "settings.all_categories") => "All Categories",
        (_, "settings.enabled_only") => "Enabled",
        (_, "settings.add_css") => "+ Add CSS File",
        (_, "settings.remove") => "Remove",
        _ => "",
    }
}

pub fn ui_strings(lang: Language) -> HashMap<&'static str, &'static str> {
    let keys = [
        "settings.title",
        "settings.plugins",
        "settings.options",
        "settings.themes",
        "settings.about",
        "settings.search_placeholder",
        "settings.all_categories",
        "settings.enabled_only",
        "settings.add_css",
        "settings.remove",
        "menu.quit",
    ];
    keys.into_iter().map(|k| (k, tr(lang, k))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_selection_and_translation() {
        assert_eq!(Language::from_opt(Some("ru")), Language::Ru);
        assert_eq!(Language::from_opt(Some("en-US")), Language::En);
        assert_eq!(tr(Language::Ru, "tray.quit"), "Выход");
        assert_eq!(tr(Language::En, "tray.quit"), "Quit");
    }
}
