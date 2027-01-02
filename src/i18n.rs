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
                let clamped = (byte_len as usize).min(buf.len() * std::mem::size_of::<u16>());
                let len = (clamped / 2).saturating_sub(1);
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
        (Language::Ru, "app.title") => "RipePear",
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
        (Language::Ru, "menu.about") => "О программе RipePear",
        (Language::Ru, "menu.quit") => "Выход",
        (Language::Ru, "tray.play_pause") => "Пауза / Воспроизведение",
        (Language::Ru, "tray.previous") => "Предыдущий трек",
        (Language::Ru, "tray.next") => "Следующий трек",
        (Language::Ru, "tray.like") => "Лайк треку",
        (Language::Ru, "tray.dislike") => "Дизлайк треку",
        (Language::Ru, "tray.show_hide") => "Показать / Скрыть окно",
        (Language::Ru, "tray.settings") => "Настройки",
        (Language::Ru, "tray.quit") => "Выход",
        (Language::Ru, "settings.title") => "Настройки RipePear",
        (Language::Ru, "settings.plugins") => "Плагины",
        (Language::Ru, "settings.options") => "Опции",
        (Language::Ru, "settings.themes") => "Темы CSS",
        (Language::Ru, "settings.about") => "Статус",
        (Language::Ru, "settings.search_placeholder") => "Поиск плагинов...",
        (Language::Ru, "settings.categories") => "Категории",
        (Language::Ru, "settings.all_categories") => "Все",
        (Language::Ru, "settings.enabled_only") => "Включённые",
        (Language::Ru, "settings.cat_core_ui") => "Интерфейс",
        (Language::Ru, "settings.cat_audio") => "Звук и плеер",
        (Language::Ru, "settings.cat_integrations") => "Интеграции",
        (Language::Ru, "settings.cat_privacy") => "Приватность",
        (Language::Ru, "settings.add_css") => "Добавить CSS-файл",
        (Language::Ru, "settings.remove") => "Удалить",
        (Language::Ru, "settings.configure") => "Настроить",
        (Language::Ru, "toast.next") => "Далее",
        (Language::Ru, "toast.unknown_track") => "Неизвестный трек",
        (Language::Ru, "toast.api_token_copied") => "API Bearer токен скопирован",
        (Language::Ru, "toast.api_client_limit") => "Достигнут лимит клиентов API (64) — удалите лишний в config.json",
        (Language::Ru, "toast.mcp_token_copied") => "MCP Bearer токен скопирован",
        (Language::Ru, "toast.mcp_url_copied") => "MCP URL скопирован",
        (Language::Ru, "toast.mcp_config_copied") => "MCP JSON-конфиг скопирован",
        (Language::Ru, "toast.history_exported") => "История сохранена",
        (Language::Ru, "toast.history_export_failed") => "Ошибка экспорта истории",
        (Language::Ru, "toast.download_cancelled") => "Загрузка отменена",
        (Language::Ru, "toast.download_complete") => "Трек сохранён",
        (Language::Ru, "toast.download_failed") => "Ошибка загрузки",
        (Language::Ru, "toast.download_started") => "Загрузка трека...",
        (Language::Ru, "toast.lastfm_open_browser") => "Авторизуйтесь в Last.fm в браузере",
        (Language::Ru, "toast.lastfm_connected") => "Last.fm подключён",
        (Language::Ru, "toast.lastfm_failed") => "Ошибка подключения Last.fm",
        (Language::Ru, "toast.update_available") => "Доступно обновление RipePear",
        (Language::Ru, "toast.update_none") => "У вас последняя версия RipePear",
        (Language::Ru, "toast.update_no_cached") => "Сначала проверьте обновления",
        (Language::Ru, "toast.update_downloading") => "Загрузка обновления...",
        (Language::Ru, "toast.update_failed") => "Ошибка обновления",
        (Language::Ru, "toast.clipboard_failed") => "Не удалось скопировать в буфер обмена",
        (Language::Ru, "toast.dialog_busy") => "Диалоговое окно уже открыто",

        (_, "app.title") => "RipePear",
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
        (_, "menu.about") => "About RipePear",
        (_, "menu.quit") => "Quit",
        (_, "tray.play_pause") => "Play / Pause",
        (_, "tray.previous") => "Previous",
        (_, "tray.next") => "Next",
        (_, "tray.like") => "Like track",
        (_, "tray.dislike") => "Dislike track",
        (_, "tray.show_hide") => "Show / Hide",
        (_, "tray.settings") => "Settings",
        (_, "tray.quit") => "Quit",
        (_, "settings.title") => "RipePear Settings",
        (_, "settings.plugins") => "Plugins",
        (_, "settings.options") => "Options",
        (_, "settings.themes") => "CSS Themes",
        (_, "settings.about") => "Status",
        (_, "settings.search_placeholder") => "Search plugins...",
        (_, "settings.categories") => "Categories",
        (_, "settings.all_categories") => "All",
        (_, "settings.enabled_only") => "Enabled",
        (_, "settings.cat_core_ui") => "Core & UI",
        (_, "settings.cat_audio") => "Audio & Playback",
        (_, "settings.cat_integrations") => "Integrations",
        (_, "settings.cat_privacy") => "Privacy & Perf",
        (_, "settings.add_css") => "Add CSS File",
        (_, "settings.remove") => "Remove",
        (_, "settings.configure") => "Configure",
        (_, "toast.next") => "Next",
        (_, "toast.unknown_track") => "Unknown Track",
        (_, "toast.api_token_copied") => "API Bearer token copied to clipboard",
        (_, "toast.api_client_limit") => "API client limit (64) reached — remove one in config.json",
        (_, "toast.mcp_token_copied") => "MCP Bearer token copied to clipboard",
        (_, "toast.mcp_url_copied") => "MCP endpoint URL copied to clipboard",
        (_, "toast.mcp_config_copied") => "MCP JSON config copied to clipboard",
        (_, "toast.history_exported") => "History exported",
        (_, "toast.history_export_failed") => "History export failed",
        (_, "toast.download_cancelled") => "Download cancelled",
        (_, "toast.download_complete") => "Track downloaded",
        (_, "toast.download_failed") => "Download failed",
        (_, "toast.download_started") => "Downloading track...",
        (_, "toast.lastfm_open_browser") => "Complete Last.fm authorization in browser",
        (_, "toast.lastfm_connected") => "Last.fm connected",
        (_, "toast.lastfm_failed") => "Last.fm connection failed",
        (_, "toast.update_available") => "RipePear update available",
        (_, "toast.update_none") => "You are on the latest version of RipePear",
        (_, "toast.update_no_cached") => "Check for updates first",
        (_, "toast.update_downloading") => "Downloading update...",
        (_, "toast.update_failed") => "Update failed",
        (_, "toast.clipboard_failed") => "Failed to copy to clipboard",
        (_, "toast.dialog_busy") => "File dialog is already open",
        _ => "",
    }
}

pub fn ui_strings(lang: Language) -> HashMap<&'static str, &'static str> {
    let keys = [
        "settings.plugins",
        "settings.options",
        "settings.themes",
        "settings.about",
        "settings.search_placeholder",
        "settings.categories",
        "settings.all_categories",
        "settings.enabled_only",
        "settings.cat_core_ui",
        "settings.cat_audio",
        "settings.cat_integrations",
        "settings.cat_privacy",
        "settings.add_css",
        "settings.remove",
        "settings.configure",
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
        assert_eq!(Language::from_opt(Some("auto")), Language::detect_system());
        assert_eq!(Language::from_opt(Some("uk")), Language::detect_system());
        assert_eq!(tr(Language::Ru, "tray.quit"), "Выход");
        assert_eq!(tr(Language::En, "tray.quit"), "Quit");
    }
}
