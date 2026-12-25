use serde::Serialize;

use crate::i18n::Language;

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
    pub name_ru: &'static str,
    pub description: &'static str,
    pub description_ru: &'static str,
    pub category: PluginCategory,
    pub runtime: PluginRuntime,
    pub default_enabled: bool,
}

impl PluginDescriptor {
    pub fn localized_name(&self, lang: Language) -> &'static str {
        match lang {
            Language::Ru => self.name_ru,
            Language::En => self.name,
        }
    }

    pub fn localized_description(&self, lang: Language) -> &'static str {
        match lang {
            Language::Ru => self.description_ru,
            Language::En => self.description,
        }
    }
}

/// Full catalog of plugins ported from `pear-devs/pear-desktop`.
pub fn catalog() -> &'static [PluginDescriptor] {
    static CATALOG: &[PluginDescriptor] = &[
        // Privacy & Performance
        PluginDescriptor {
            id: "do-not-track",
            name: "Adblocker & Do Not Track",
            name_ru: "Блокировка рекламы и трекеров",
            description: "Blocks YouTube Music ads, tracking scripts, and player ad payloads.",
            description_ru: "Блокирует рекламу, скрипты отслеживания и рекламные вставки в YouTube Music.",
            category: PluginCategory::PrivacyPerformance,
            runtime: PluginRuntime::Frontend,
            default_enabled: true,
        },
        PluginDescriptor {
            id: "performance-improvement",
            name: "Performance Improvement",
            name_ru: "Режим производительности",
            description: "Reduces heavy CSS blurs, shadows, and animations for smoother playback.",
            description_ru: "Отключает тяжёлые размытия, тени и анимации для более плавной работы.",
            category: PluginCategory::PrivacyPerformance,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "auth-proxy-adapter",
            name: "Proxy Adapter",
            name_ru: "Прокси-адаптер",
            description: "Routes app and plugin network traffic through HTTP/HTTPS/SOCKS5 proxy.",
            description_ru: "Направляет сетевой трафик приложения и плагинов через HTTP/HTTPS/SOCKS5 прокси.",
            category: PluginCategory::PrivacyPerformance,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        // Core & UI
        PluginDescriptor {
            id: "navigation",
            name: "Navigation Buttons",
            name_ru: "Кнопки навигации",
            description: "Adds Back and Forward navigation buttons directly to the top navbar.",
            description_ru: "Добавляет кнопки «Назад» и «Вперёд» прямо в верхнюю панель.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: true,
        },
        PluginDescriptor {
            id: "in-app-menu",
            name: "In-App Menu",
            name_ru: "Кнопка настроек в панели",
            description: "Adds a RipePear Settings button and quick control bar inside the web UI.",
            description_ru: "Добавляет адаптивную кнопку настроек RipePear в интерфейс плеера.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: true,
        },
        PluginDescriptor {
            id: "notifications",
            name: "Notifications",
            name_ru: "Уведомления о треках",
            description: "Shows native desktop notifications when tracks change.",
            description_ru: "Показывает системные уведомления Windows при смене трека.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "shortcuts",
            name: "Shortcuts & Media Keys",
            name_ru: "Горячие и медиа-клавиши",
            description: "Registers global hotkeys and OS media control keys (SMTC / MPRIS).",
            description_ru: "Регистрирует глобальные сочетания клавиш и системные кнопки управления медиа.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Hybrid,
            default_enabled: true,
        },
        PluginDescriptor {
            id: "taskbar-mediacontrol",
            name: "Taskbar Media Controls",
            name_ru: "Управление в панели задач",
            description: "Integrates playback state with OS taskbar / media session controls.",
            description_ru: "Передаёт состояние плеера и обложку в системную медиапанель Windows.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Backend,
            default_enabled: true,
        },
        PluginDescriptor {
            id: "album-color-theme",
            name: "Album Color Theme",
            name_ru: "Цветовая тема по обложке",
            description: "Dynamically tints the UI using the dominant color of the current album art.",
            description_ru: "Плавно подкрашивает акценты плеера в основной цвет обложки альбома.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "ambient-mode",
            name: "Ambient Mode",
            name_ru: "Фоновое свечение",
            description: "Adds a soft ambient glow behind the player artwork.",
            description_ru: "Добавляет мягкое фоновое свечение за обложкой текущего трека.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "blur-nav-bar",
            name: "Blur Navigation Bar",
            name_ru: "Размытие верхней панели",
            description: "Applies a translucent frosted-glass blur to the top navigation bar.",
            description_ru: "Делает верхнюю панель полупрозрачной с эффектом матового стекла.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "transparent-player",
            name: "Transparent Player",
            name_ru: "Полупрозрачный плеер",
            description: "Makes player surfaces sleek and semi-transparent.",
            description_ru: "Делает панели плеера и фон более лёгкими и полупрозрачными.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "unobtrusive-player",
            name: "Unobtrusive Player",
            name_ru: "Компактная панель плеера",
            description: "Compacts the player bar and removes non-essential chrome.",
            description_ru: "Уменьшает высоту нижней панели плеера для большего пространства контенту.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "picture-in-picture",
            name: "Picture-in-Picture",
            name_ru: "Картинка в картинке",
            description: "Adds a quick Picture-in-Picture toggle button to the player bar.",
            description_ru: "Добавляет в панель плеера кнопку плавающего окна видео (PiP).",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "visualizer",
            name: "Audio Visualizer",
            name_ru: "Аудиовизуализатор",
            description: "Renders a lightweight spectrum visualizer synced to playback.",
            description_ru: "Отображает спектр звука (полосы или кольцевой FUI-виджет) во время воспроизведения.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "clock",
            name: "Navbar Clock",
            name_ru: "Часы в панели",
            description: "Displays a live digital clock in the top bar.",
            description_ru: "Показывает компактные цифровые часы с подсказкой даты в верхней панели.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "album-actions",
            name: "Album Actions",
            name_ru: "Действия с альбомом",
            description: "Adds quick shuffle/queue helpers to album and playlist pages.",
            description_ru: "Добавляет кнопку быстрого перемешивания на страницы альбомов и плейлистов.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "video-toggle",
            name: "Video Toggle",
            name_ru: "Переключатель аудио/видео",
            description: "Quick toggle between Song and Video modes or hide video completely.",
            description_ru: "Позволяет быстро скрывать видеопоток и переключаться между треком и клипом.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "captions-selector",
            name: "Captions Selector",
            name_ru: "Выбор субтитров",
            description: "Remembers and automatically selects preferred video caption language.",
            description_ru: "Запоминает предпочтительный язык субтитров или полностью их отключает.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        // Audio & Playback
        PluginDescriptor {
            id: "sponsorblock",
            name: "SponsorBlock",
            name_ru: "SponsorBlock",
            description: "Automatically skips sponsor, intro, outro, and non-music segments.",
            description_ru: "Автоматически пропускает рекламу, вступления, аутро и немузыкальные фрагменты.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Hybrid,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "synced-lyrics",
            name: "Synced Lyrics",
            name_ru: "Синхронный текст песен",
            description: "Fetches time-synced lyrics from LRCLIB, NetEase, Lyrics.ovh, or YouTube Music.",
            description_ru: "Загружает текст с таймкодами из LRCLIB, NetEase, Lyrics.ovh или YouTube Music.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Hybrid,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "equalizer",
            name: "Equalizer",
            name_ru: "Эквалайзер",
            description: "10-band Web Audio equalizer (32Hz-16kHz) with presets.",
            description_ru: "10-полосный Web Audio эквалайзер (32 Гц - 16 кГц) с пресетами и опцией FUI.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "audio-compressor",
            name: "Audio Compressor",
            name_ru: "Аудиокомпрессор",
            description: "Balances dynamic range using Web Audio DynamicsCompressorNode.",
            description_ru: "Выравнивает динамический диапазон звука с настройкой порога и коэффициента сжатия.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "exponential-volume",
            name: "Exponential Volume",
            name_ru: "Плавная громкость",
            description: "Applies a natural logarithmic volume curve to the volume slider.",
            description_ru: "Делает регулировку громкости более естественной по логарифмической кривой.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "precise-volume",
            name: "Precise Volume",
            name_ru: "Точная громкость колесом",
            description: "Scroll wheel volume control over the player bar with step HUD.",
            description_ru: "Регулирует громкость колесом мыши над нижней панелью с коротким уведомлением.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "playback-speed",
            name: "Playback Speed",
            name_ru: "Скорость воспроизведения",
            description: "Adds adjustable playback rate (0.25x-2.0x) to the player bar.",
            description_ru: "Добавляет в панель плеера выбор скорости (0.25x - 2.0x) и режим Varispeed.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "quality-changer",
            name: "Quality Changer",
            name_ru: "Выбор качества потока",
            description: "Automatically prefers your selected video/audio stream quality.",
            description_ru: "Автоматически запрашивает выбранное качество видеопотока и звука.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "skip-disliked-songs",
            name: "Skip Disliked Songs",
            name_ru: "Пропуск дизлайков",
            description: "Automatically skips tracks that you previously disliked.",
            description_ru: "Автоматически переключает трек, если ему поставлен дизлайк.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "skip-silences",
            name: "Skip Silences",
            name_ru: "Пропуск тишины",
            description: "Fast-forwards quiet silent sections in tracks and podcasts.",
            description_ru: "Ускоряет воспроизведение на длинных тихих паузах в треках и подкастах.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "crossfade",
            name: "Crossfade",
            name_ru: "Плавный переход (Crossfade)",
            description: "Smoothly fades volume out/in across track transitions.",
            description_ru: "Плавно затухает в конце трека и наращивает громкость в начале следующего.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "disable-autoplay",
            name: "Disable Autoplay",
            name_ru: "Отключить автозапуск",
            description: "Prevents YouTube Music from automatically playing on launch.",
            description_ru: "Ставит воспроизведение на паузу при холодном запуске приложения.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "custom-output-device",
            name: "Custom Output Device",
            name_ru: "Устройство вывода звука",
            description: "Lets you choose a specific audio output device via setSinkId.",
            description_ru: "Позволяет выбрать конкретные наушники или динамики для вывода звука.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        // Integrations
        PluginDescriptor {
            id: "discord",
            name: "Discord Rich Presence",
            name_ru: "Статус в Discord",
            description: "Shows the currently playing track in your Discord profile status.",
            description_ru: "Отображает текущий трек и прогресс воспроизведения в профиле Discord.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "api-server",
            name: "API Server",
            name_ru: "HTTP / WebSocket API",
            description: "Exposes HTTP REST & WebSocket remote control API (port 26538).",
            description_ru: "Локальный REST и WebSocket сервер для удалённого управления (порт 26538).",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "mcp-server",
            name: "MCP Server (AI Agent Bridge)",
            name_ru: "MCP-сервер для ИИ-агентов",
            description: "Connect AI agents & clients via Model Context Protocol (HTTP & stdio) to play music, search, discover, and manage playlists.",
            description_ru: "Подключает ИИ-агентов по протоколу MCP (HTTP и stdio) для поиска, очереди и плейлистов.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Hybrid,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "scrobbler",
            name: "Scrobbler (Last.fm / ListenBrainz)",
            name_ru: "Скробблер (Last.fm / ListenBrainz)",
            description: "Scrobbles played tracks to Last.fm and ListenBrainz.",
            description_ru: "Отправляет историю прослушиваний в Last.fm, Libre.fm, ListenBrainz или Maloja.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "downloader",
            name: "Downloader",
            name_ru: "Загрузчик треков (yt-dlp)",
            description: "Downloads tracks via yt-dlp with clean metadata filenames.",
            description_ru: "Скачивает текущий трек через yt-dlp в MP3, OPUS, M4A, FLAC или WAV.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Hybrid,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "tuna-obs",
            name: "Tuna OBS",
            name_ru: "Интеграция Tuna OBS",
            description: "Sends live song info updates to the Tuna OBS plugin HTTP server.",
            description_ru: "Передаёт информацию о текущем треке в HTTP-сервер плагина Tuna для OBS.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "lumiastream",
            name: "Lumia Stream",
            name_ru: "Интеграция Lumia Stream",
            description: "Sends playback and song updates to Lumia Stream.",
            description_ru: "Отправляет события воспроизведения и название трека в Lumia Stream.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        // Convenience & UX plugins
        PluginDescriptor {
            id: "sleep-timer",
            name: "Sleep Timer",
            name_ru: "Таймер сна",
            description: "Pauses playback after a countdown or at the end of the current track.",
            description_ru: "Останавливает музыку по таймеру или в конце трека с плавным затуханием.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "mini-player",
            name: "Mini Player",
            name_ru: "Мини-плеер",
            description: "Switches the window into a compact always-on-top mini player.",
            description_ru: "Переключает окно в компактный плеер поверх остальных окон.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Hybrid,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "auto-pause",
            name: "Auto-Pause on Lock & Calls",
            name_ru: "Автопауза при звонках и блокировке",
            description: "Pauses playback when Windows locks, sleeps, or a microphone becomes active.",
            description_ru: "Ставит музыку на паузу при блокировке Windows, сне или активации микрофона.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Backend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "resume-position",
            name: "Resume Playback Position",
            name_ru: "Продолжение с сохранённой позиции",
            description: "Remembers playback timestamp for long tracks, mixes, and podcasts.",
            description_ru: "Запоминает место остановки для длинных треков, миксов и подкастов.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "audio-profiles",
            name: "Audio Profiles per Device",
            name_ru: "Аудиопрофили для устройств",
            description: "Automatically switches equalizer presets and volume per audio output device.",
            description_ru: "Автоматически переключает пресет эквалайзера и громкость под выбранное устройство.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "command-palette",
            name: "Command Palette (Ctrl+K)",
            name_ru: "Палитра команд (Ctrl+K)",
            description: "Quick keyboard search for player actions, presets, and plugins.",
            description_ru: "Быстрый поиск действий плеера, пресетов эквалайзера и плагинов с клавиатуры.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "ab-loop",
            name: "A-B Loop & Bookmarks",
            name_ru: "Повтор фрагмента A-B и закладки",
            description: "Loops selected track segments and saves quick timestamp bookmarks.",
            description_ru: "Зацикливает выбранный отрезок трека и сохраняет метки времени.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "loudness-normalization",
            name: "Loudness Normalization",
            name_ru: "Нормализация громкости",
            description: "Smooths volume differences between tracks, music videos, and uploads.",
            description_ru: "Сглаживает перепады громкости между треками, клипами и пользовательскими загрузками.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "local-history",
            name: "Local History & Export",
            name_ru: "Локальная история и экспорт",
            description: "Records local play history with search and JSON, CSV, or M3U export.",
            description_ru: "Сохраняет историю прослушиваний с поиском и экспортом в JSON, CSV или M3U.",
            category: PluginCategory::Integrations,
            runtime: PluginRuntime::Hybrid,
            default_enabled: false,
        },
        PluginDescriptor {
            id: "quick-track-actions",
            name: "Quick Track Actions",
            name_ru: "Быстрые действия с треком",
            description: "One-click copy of track title, timestamped URL, lyrics, or cover art.",
            description_ru: "Копирование названия, ссылки с таймкодом, текста и обложки в один клик.",
            category: PluginCategory::CoreUi,
            runtime: PluginRuntime::Frontend,
            default_enabled: false,
        },
        // Issue-driven additions
        PluginDescriptor {
            id: "auto-confirm-when-paused",
            name: "Auto-Confirm When Paused",
            name_ru: "Автоподтверждение паузы",
            description: "Automatically dismisses YouTube Music 'Continue watching?' pause dialogs.",
            description_ru: "Автоматически закрывает окно «Вы ещё слушаете?» и продолжает воспроизведение.",
            category: PluginCategory::AudioPlayback,
            runtime: PluginRuntime::Frontend,
            default_enabled: true,
        },
        PluginDescriptor {
            id: "playlist-search",
            name: "Playlist Searcher",
            name_ru: "Поиск по плейлисту",
            description: "Adds an instant search filter bar to playlist and Liked Music pages.",
            description_ru: "Добавляет строку мгновенного фильтра на страницы плейлистов и понравившихся треков.",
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
        assert_eq!(catalog().len(), 51);
        assert!(find_plugin("api-server").is_some());
        assert!(find_plugin("mcp-server").is_some());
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

    #[test]
    fn all_plugins_have_russian_translations_without_em_dash() {
        for p in catalog() {
            assert!(!p.name_ru.is_empty(), "empty name_ru for {}", p.id);
            assert!(!p.description_ru.is_empty(), "empty description_ru for {}", p.id);
            assert!(
                p.description_ru.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c)),
                "description_ru missing Cyrillic for {}",
                p.id
            );
            assert!(!p.name_ru.contains('—'), "em dash in name_ru for {}", p.id);
            assert!(
                !p.description_ru.contains('—'),
                "em dash in description_ru for {}",
                p.id
            );
        }
    }
}
