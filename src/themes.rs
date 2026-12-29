use serde::Serialize;

use crate::i18n::Language;

#[derive(Debug, Clone)]
pub struct BuiltinTheme {
    pub id: &'static str,
    pub name_en: &'static str,
    pub name_ru: &'static str,
    pub description_en: &'static str,
    pub description_ru: &'static str,
    pub mode: &'static str,
    pub swatches: [&'static str; 3],
    pub css: &'static str,
}

impl BuiltinTheme {
    pub fn localized_name(&self, lang: Language) -> &'static str {
        match lang {
            Language::Ru => self.name_ru,
            Language::En => self.name_en,
        }
    }

    pub fn localized_description(&self, lang: Language) -> &'static str {
        match lang {
            Language::Ru => self.description_ru,
            Language::En => self.description_en,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinThemePayload {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub mode: &'static str,
    pub swatches: [&'static str; 3],
}

const OLED_OBSIDIAN_CSS: &str = r#"/* Built-in Theme: OLED Obsidian */
:root {
  color-scheme: dark;
  --pear-ui-bg: #050506;
  --pear-ui-rail: #000000;
  --pear-ui-surface: #0e0f12;
  --pear-ui-surface-hover: #15171c;
  --pear-ui-drawer: #090a0c;
  --pear-ui-input: #000000;
  --pear-ui-border: rgba(255, 255, 255, 0.09);
  --pear-ui-border-strong: rgba(255, 255, 255, 0.16);
  --pear-ui-text: #f2f3f5;
  --pear-ui-muted: #98a0ad;
  --pear-ui-accent: #4cc764;
  --pear-ui-accent-ink: #041207;
  --pear-accent: #4cc764;
  --pear-surface: rgba(10, 11, 13, 0.96);
  --pear-border: rgba(255, 255, 255, 0.11);
  --pear-widget-bg: #0e0f12;
  --pear-widget-text: #f2f3f5;
  --pear-widget-muted: #98a0ad;
  --pear-widget-hover: #171a20;
  --pear-blur-nav-bg: rgba(0, 0, 0, 0.78);
  --pear-transparent-bg: rgba(7, 7, 9, 0.84);
}

html,
html[music-web-color-migration],
body,
ytmusic-app,
ytmusic-app-layout,
ytmusic-browse-response,
ytmusic-search-page,
ytmusic-player-page {
  background-color: #000000 !important;
  color: #f2f3f5 !important;
  --ytmusic-background: #000000 !important;
  --ytmusic-general-background-a: #000000 !important;
  --ytmusic-general-background-b: #050506 !important;
  --ytmusic-general-background-c: #000000 !important;
  --ytmusic-brand-background-solid: #070709 !important;
  --ytmusic-nav-bar: #000000 !important;
  --ytmusic-player-bar-background: #070709 !important;
  --ytmusic-player-page-background: #000000 !important;
  --ytmusic-detail-header: #000000 !important;
  --ytmusic-tabs-stuck-background: #000000 !important;
  --ytmusic-footer-background: #050506 !important;
  --ytmusic-menu-popup-background: #0e0f12 !important;
  --ytmusic-dropdown-background: #0e0f12 !important;
  --ytmusic-dialog-background-color: #0e0f12 !important;
  --ytmusic-search-bar-background: #0e0f12 !important;
  --ytmusic-search-background: #0e0f12 !important;
  --ytmusic-text-primary: #f2f3f5 !important;
  --ytmusic-text-secondary: #98a0ad !important;
  --ytmusic-overlay-text-secondary: #98a0ad !important;
  --ytmusic-divider: rgba(255, 255, 255, 0.08) !important;
  --ytmusic-guide-divider: rgba(255, 255, 255, 0.08) !important;
  --ytmusic-color-black1: #000000 !important;
  --ytmusic-color-black2: #0a0b0d !important;
  --ytmusic-color-black3: #121418 !important;
  --ytmusic-color-black4: #000000 !important;
}

ytmusic-browse-response[has-background]:not([disable-gradient]) .background-gradient.ytmusic-browse-response,
.background-gradient.ytmusic-browse-response {
  background-image: linear-gradient(to bottom, rgba(0, 0, 0, 0.56) 0%, #000000 100%) !important;
  background-repeat: no-repeat !important;
  background-size: 100% 52vh !important;
  background-color: #000000 !important;
}

.background-gradient.ytmusic-immersive-carousel-shelf-renderer,
ytmusic-player-page .background-gradient.ytmusic-player-page {
  background-image: linear-gradient(to bottom, rgba(0, 0, 0, 0.56) 0%, #000000 100%) !important;
  background-repeat: no-repeat !important;
}

#nav-bar-background.ytmusic-app-layout,
#nav-bar-divider.ytmusic-app-layout,
#mini-guide-background.ytmusic-app-layout,
ytmusic-nav-bar,
ytmusic-guide-renderer,
tp-yt-app-drawer #contentContainer {
  background-color: #000000 !important;
  border-color: rgba(255, 255, 255, 0.08) !important;
}

html.pear-blur-navbar ytmusic-nav-bar,
html.pear-blur-navbar #nav-bar-background.ytmusic-app-layout {
  background: rgba(0, 0, 0, 0.78) !important;
}

#player-bar-background.ytmusic-app-layout,
ytmusic-player-bar {
  background-color: #070709 !important;
  border-top: 1px solid rgba(255, 255, 255, 0.09) !important;
}

ytmusic-player-bar .byline,
ytmusic-player-bar .byline a,
ytmusic-player-bar .subtitle a {
  color: #98a0ad !important;
}

ytmusic-search-box .search-box,
ytmusic-search-box #suggestion-list {
  background-color: #0e0f12 !important;
  border: 1px solid rgba(255, 255, 255, 0.12) !important;
}

ytmusic-chip-cloud-chip-renderer {
  background: transparent !important;
  border: none !important;
}

ytmusic-chip-cloud-chip-renderer a,
ytmusic-chip-cloud-chip-renderer a.ytmusic-chip-cloud-chip-renderer {
  background-color: rgba(255, 255, 255, 0.09) !important;
  color: #f2f3f5 !important;
  border: 1px solid rgba(255, 255, 255, 0.08) !important;
  border-radius: 8px !important;
}

ytmusic-chip-cloud-chip-renderer a:hover,
ytmusic-chip-cloud-chip-renderer a.ytmusic-chip-cloud-chip-renderer:hover {
  background-color: rgba(255, 255, 255, 0.16) !important;
}

ytmusic-chip-cloud-chip-renderer[is-selected] a,
ytmusic-chip-cloud-chip-renderer[is-selected] a.ytmusic-chip-cloud-chip-renderer {
  background-color: #f2f3f5 !important;
  color: #050506 !important;
}

#progress-bar #primaryProgress,
tp-yt-paper-progress #primaryProgress {
  background-color: #4cc764 !important;
}
"#;

const VINYL_AMBER_CSS: &str = r#"/* Built-in Theme: Warm Vinyl */
:root {
  color-scheme: dark;
  --pear-ui-bg: #141210;
  --pear-ui-rail: #100e0c;
  --pear-ui-surface: #1e1a16;
  --pear-ui-surface-hover: #26211c;
  --pear-ui-drawer: #161310;
  --pear-ui-input: #0f0d0b;
  --pear-ui-border: rgba(243, 238, 232, 0.09);
  --pear-ui-border-strong: rgba(243, 238, 232, 0.16);
  --pear-ui-text: #f3eee8;
  --pear-ui-muted: #b3a79a;
  --pear-ui-accent: #d9923b;
  --pear-ui-accent-ink: #1a1005;
  --pear-accent: #d9923b;
  --pear-surface: rgba(28, 24, 20, 0.96);
  --pear-border: rgba(243, 238, 232, 0.12);
  --pear-widget-bg: #1e1a16;
  --pear-widget-text: #f3eee8;
  --pear-widget-muted: #b3a79a;
  --pear-widget-hover: #29231d;
  --pear-blur-nav-bg: rgba(16, 14, 12, 0.82);
  --pear-transparent-bg: rgba(22, 19, 16, 0.86);
}

html,
html[music-web-color-migration],
body,
ytmusic-app,
ytmusic-app-layout,
ytmusic-browse-response,
ytmusic-search-page,
ytmusic-player-page {
  background-color: #141210 !important;
  color: #f3eee8 !important;
  --ytmusic-background: #141210 !important;
  --ytmusic-general-background-a: #141210 !important;
  --ytmusic-general-background-b: #181512 !important;
  --ytmusic-general-background-c: #141210 !important;
  --ytmusic-brand-background-solid: #1a1612 !important;
  --ytmusic-nav-bar: #100e0c !important;
  --ytmusic-player-bar-background: #1a1612 !important;
  --ytmusic-player-page-background: #141210 !important;
  --ytmusic-detail-header: #141210 !important;
  --ytmusic-tabs-stuck-background: #100e0c !important;
  --ytmusic-footer-background: #181512 !important;
  --ytmusic-menu-popup-background: #1e1a16 !important;
  --ytmusic-dropdown-background: #1e1a16 !important;
  --ytmusic-dialog-background-color: #1e1a16 !important;
  --ytmusic-search-bar-background: #1e1a16 !important;
  --ytmusic-search-background: #1e1a16 !important;
  --ytmusic-text-primary: #f3eee8 !important;
  --ytmusic-text-secondary: #b3a79a !important;
  --ytmusic-overlay-text-secondary: #b3a79a !important;
  --ytmusic-divider: rgba(243, 238, 232, 0.09) !important;
  --ytmusic-guide-divider: rgba(243, 238, 232, 0.09) !important;
  --ytmusic-color-black1: #100e0c !important;
  --ytmusic-color-black2: #181512 !important;
  --ytmusic-color-black3: #241f1a !important;
  --ytmusic-color-black4: #141210 !important;
}

ytmusic-browse-response[has-background]:not([disable-gradient]) .background-gradient.ytmusic-browse-response,
.background-gradient.ytmusic-browse-response {
  background-image: linear-gradient(to bottom, rgba(20, 18, 16, 0.56) 0%, #141210 100%) !important;
  background-repeat: no-repeat !important;
  background-size: 100% 52vh !important;
  background-color: #141210 !important;
}

.background-gradient.ytmusic-immersive-carousel-shelf-renderer,
ytmusic-player-page .background-gradient.ytmusic-player-page {
  background-image: linear-gradient(to bottom, rgba(20, 18, 16, 0.56) 0%, #141210 100%) !important;
  background-repeat: no-repeat !important;
}

#nav-bar-background.ytmusic-app-layout,
#nav-bar-divider.ytmusic-app-layout,
#mini-guide-background.ytmusic-app-layout,
ytmusic-nav-bar,
ytmusic-guide-renderer,
tp-yt-app-drawer #contentContainer {
  background-color: #100e0c !important;
  border-color: rgba(243, 238, 232, 0.09) !important;
}

html.pear-blur-navbar ytmusic-nav-bar,
html.pear-blur-navbar #nav-bar-background.ytmusic-app-layout {
  background: rgba(16, 14, 12, 0.82) !important;
}

#player-bar-background.ytmusic-app-layout,
ytmusic-player-bar {
  background-color: #1a1612 !important;
  border-top: 1px solid rgba(217, 146, 59, 0.25) !important;
}

ytmusic-player-bar .byline,
ytmusic-player-bar .byline a,
ytmusic-player-bar .subtitle a {
  color: #b3a79a !important;
}

ytmusic-search-box .search-box,
ytmusic-search-box #suggestion-list {
  background-color: #1e1a16 !important;
  border: 1px solid rgba(243, 238, 232, 0.12) !important;
}

ytmusic-chip-cloud-chip-renderer {
  background: transparent !important;
  border: none !important;
}

ytmusic-chip-cloud-chip-renderer a,
ytmusic-chip-cloud-chip-renderer a.ytmusic-chip-cloud-chip-renderer {
  background-color: rgba(243, 238, 232, 0.09) !important;
  color: #f3eee8 !important;
  border: 1px solid rgba(243, 238, 232, 0.1) !important;
  border-radius: 8px !important;
}

ytmusic-chip-cloud-chip-renderer a:hover,
ytmusic-chip-cloud-chip-renderer a.ytmusic-chip-cloud-chip-renderer:hover {
  background-color: rgba(243, 238, 232, 0.16) !important;
}

ytmusic-chip-cloud-chip-renderer[is-selected] a,
ytmusic-chip-cloud-chip-renderer[is-selected] a.ytmusic-chip-cloud-chip-renderer {
  background-color: #d9923b !important;
  color: #1a1005 !important;
}

#progress-bar #primaryProgress,
tp-yt-paper-progress #primaryProgress {
  background-color: #d9923b !important;
}
"#;

const NORDIC_SLATE_CSS: &str = r#"/* Built-in Theme: Nordic Slate */
:root {
  color-scheme: dark;
  --pear-ui-bg: #141820;
  --pear-ui-rail: #10141b;
  --pear-ui-surface: #1d232e;
  --pear-ui-surface-hover: #252c3a;
  --pear-ui-drawer: #161b24;
  --pear-ui-input: #0e1218;
  --pear-ui-border: rgba(226, 232, 240, 0.09);
  --pear-ui-border-strong: rgba(226, 232, 240, 0.16);
  --pear-ui-text: #e9eef5;
  --pear-ui-muted: #98a6ba;
  --pear-ui-accent: #5da8b8;
  --pear-ui-accent-ink: #07191d;
  --pear-accent: #5da8b8;
  --pear-surface: rgba(24, 30, 40, 0.96);
  --pear-border: rgba(226, 232, 240, 0.12);
  --pear-widget-bg: #1d232e;
  --pear-widget-text: #e9eef5;
  --pear-widget-muted: #98a6ba;
  --pear-widget-hover: #27303f;
  --pear-blur-nav-bg: rgba(16, 20, 27, 0.82);
  --pear-transparent-bg: rgba(20, 24, 32, 0.86);
}

html,
html[music-web-color-migration],
body,
ytmusic-app,
ytmusic-app-layout,
ytmusic-browse-response,
ytmusic-search-page,
ytmusic-player-page {
  background-color: #141820 !important;
  color: #e9eef5 !important;
  --ytmusic-background: #141820 !important;
  --ytmusic-general-background-a: #141820 !important;
  --ytmusic-general-background-b: #181d27 !important;
  --ytmusic-general-background-c: #141820 !important;
  --ytmusic-brand-background-solid: #161b25 !important;
  --ytmusic-nav-bar: #10141b !important;
  --ytmusic-player-bar-background: #161b25 !important;
  --ytmusic-player-page-background: #141820 !important;
  --ytmusic-detail-header: #141820 !important;
  --ytmusic-tabs-stuck-background: #10141b !important;
  --ytmusic-footer-background: #181d27 !important;
  --ytmusic-menu-popup-background: #1d232e !important;
  --ytmusic-dropdown-background: #1d232e !important;
  --ytmusic-dialog-background-color: #1d232e !important;
  --ytmusic-search-bar-background: #1d232e !important;
  --ytmusic-search-background: #1d232e !important;
  --ytmusic-text-primary: #e9eef5 !important;
  --ytmusic-text-secondary: #98a6ba !important;
  --ytmusic-overlay-text-secondary: #98a6ba !important;
  --ytmusic-divider: rgba(226, 232, 240, 0.09) !important;
  --ytmusic-guide-divider: rgba(226, 232, 240, 0.09) !important;
  --ytmusic-color-black1: #10141b !important;
  --ytmusic-color-black2: #181d27 !important;
  --ytmusic-color-black3: #232a37 !important;
  --ytmusic-color-black4: #141820 !important;
}

ytmusic-browse-response[has-background]:not([disable-gradient]) .background-gradient.ytmusic-browse-response,
.background-gradient.ytmusic-browse-response {
  background-image: linear-gradient(to bottom, rgba(20, 24, 32, 0.56) 0%, #141820 100%) !important;
  background-repeat: no-repeat !important;
  background-size: 100% 52vh !important;
  background-color: #141820 !important;
}

.background-gradient.ytmusic-immersive-carousel-shelf-renderer,
ytmusic-player-page .background-gradient.ytmusic-player-page {
  background-image: linear-gradient(to bottom, rgba(20, 24, 32, 0.56) 0%, #141820 100%) !important;
  background-repeat: no-repeat !important;
}

#nav-bar-background.ytmusic-app-layout,
#nav-bar-divider.ytmusic-app-layout,
#mini-guide-background.ytmusic-app-layout,
ytmusic-nav-bar,
ytmusic-guide-renderer,
tp-yt-app-drawer #contentContainer {
  background-color: #10141b !important;
  border-color: rgba(226, 232, 240, 0.09) !important;
}

html.pear-blur-navbar ytmusic-nav-bar,
html.pear-blur-navbar #nav-bar-background.ytmusic-app-layout {
  background: rgba(16, 20, 27, 0.82) !important;
}

#player-bar-background.ytmusic-app-layout,
ytmusic-player-bar {
  background-color: #161b25 !important;
  border-top: 1px solid rgba(93, 168, 184, 0.25) !important;
}

ytmusic-player-bar .byline,
ytmusic-player-bar .byline a,
ytmusic-player-bar .subtitle a {
  color: #98a6ba !important;
}

ytmusic-search-box .search-box,
ytmusic-search-box #suggestion-list {
  background-color: #1d232e !important;
  border: 1px solid rgba(226, 232, 240, 0.12) !important;
}

ytmusic-chip-cloud-chip-renderer {
  background: transparent !important;
  border: none !important;
}

ytmusic-chip-cloud-chip-renderer a,
ytmusic-chip-cloud-chip-renderer a.ytmusic-chip-cloud-chip-renderer {
  background-color: rgba(226, 232, 240, 0.09) !important;
  color: #e9eef5 !important;
  border: 1px solid rgba(226, 232, 240, 0.1) !important;
  border-radius: 8px !important;
}

ytmusic-chip-cloud-chip-renderer a:hover,
ytmusic-chip-cloud-chip-renderer a.ytmusic-chip-cloud-chip-renderer:hover {
  background-color: rgba(226, 232, 240, 0.16) !important;
}

ytmusic-chip-cloud-chip-renderer[is-selected] a,
ytmusic-chip-cloud-chip-renderer[is-selected] a.ytmusic-chip-cloud-chip-renderer {
  background-color: #5da8b8 !important;
  color: #07191d !important;
}

#progress-bar #primaryProgress,
tp-yt-paper-progress #primaryProgress {
  background-color: #5da8b8 !important;
}
"#;

const PAPER_DAYLIGHT_CSS: &str = r#"/* Built-in Theme: Daylight Paper (Light Mode) */
:root {
  color-scheme: light;
  --pear-ui-bg: #f6f4ef;
  --pear-ui-rail: #ebe6dd;
  --pear-ui-surface: #ffffff;
  --pear-ui-surface-hover: #f2eee6;
  --pear-ui-drawer: #f2efe9;
  --pear-ui-input: #ffffff;
  --pear-ui-border: rgba(24, 23, 21, 0.11);
  --pear-ui-border-strong: rgba(24, 23, 21, 0.2);
  --pear-ui-text: #181715;
  --pear-ui-muted: #4e4a43;
  --pear-ui-accent: #246b45;
  --pear-ui-accent-ink: #f6f4ef;
  --pear-accent: #246b45;
  --pear-surface: rgba(255, 255, 255, 0.96);
  --pear-border: rgba(24, 23, 21, 0.12);
  --pear-widget-bg: #ffffff;
  --pear-widget-text: #181715;
  --pear-widget-muted: #4e4a43;
  --pear-widget-hover: #ebe6dd;
  --pear-blur-nav-bg: rgba(235, 230, 221, 0.88);
  --pear-transparent-bg: rgba(234, 229, 220, 0.92);
}

html,
html[music-web-color-migration],
body,
ytmusic-app,
ytmusic-app-layout,
ytmusic-browse-response,
ytmusic-search-page,
ytmusic-player-page {
  background-color: #f6f4ef !important;
  color: #181715 !important;
  --ytmusic-background: #f6f4ef !important;
  --ytmusic-general-background-a: #f6f4ef !important;
  --ytmusic-general-background-b: #efeae1 !important;
  --ytmusic-general-background-c: #f6f4ef !important;
  --ytmusic-brand-background-solid: #eae5dc !important;
  --ytmusic-nav-bar: #ebe6dd !important;
  --ytmusic-player-bar-background: #eae5dc !important;
  --ytmusic-player-page-background: #f6f4ef !important;
  --ytmusic-detail-header: #f6f4ef !important;
  --ytmusic-tabs-stuck-background: #ebe6dd !important;
  --ytmusic-footer-background: #efeae1 !important;
  --ytmusic-menu-popup-background: #ffffff !important;
  --ytmusic-dropdown-background: #ffffff !important;
  --ytmusic-dialog-background-color: #f6f4ef !important;
  --ytmusic-inverted-background: #181715 !important;
  --ytmusic-color-black1: #ebe6dd !important;
  --ytmusic-color-black2: #e2dcd1 !important;
  --ytmusic-color-black3: #d8d1c4 !important;
  --ytmusic-color-black4: #f6f4ef !important;
  --ytmusic-color-white1: #181715 !important;
  --ytmusic-color-grey1: #2b2925 !important;
  --ytmusic-color-grey2: #4e4a43 !important;
  --ytmusic-color-grey3: #5b574f !important;
  --ytmusic-color-grey4: #6a655c !important;
  --ytmusic-color-grey5: #d2cbbe !important;
  --ytmusic-text-primary: #181715 !important;
  --ytmusic-text-secondary: #4e4a43 !important;
  --ytmusic-text-disabled: #7d786f !important;
  --ytmusic-text-primary-inverse: #f6f4ef !important;
  --ytmusic-overlay-text-primary: #181715 !important;
  --ytmusic-overlay-text-secondary: #4e4a43 !important;
  --ytmusic-overlay-text-disabled: #7d786f !important;
  --ytmusic-icon-inactive: #4e4a43 !important;
  --ytmusic-icon-disabled: #8a847a !important;
  --ytmusic-inline-badge-color: #4e4a43 !important;
  --ytmusic-color-badge: #4e4a43 !important;
  --ytmusic-divider: rgba(24, 23, 21, 0.11) !important;
  --ytmusic-guide-divider: rgba(24, 23, 21, 0.11) !important;
  --ytmusic-guide-hover: rgba(24, 23, 21, 0.07) !important;
  --ytmusic-search-bar-background: #ffffff !important;
  --ytmusic-search-background: #ffffff !important;
  --ytmusic-search-border: rgba(24, 23, 21, 0.16) !important;
  --ytmusic-search-box-text-secondary: #5b574f !important;
  --ytmusic-search-suggestion-text-secondary: #5b574f !important;
  --ytmusic-search-suggestion-icon-color: #5b574f !important;
  --yt-endpoint-color: #181715 !important;
  --yt-endpoint-hover-color: #246b45 !important;
  --yt-endpoint-visited-color: #4e4a43 !important;
  --yt-spec-text-primary: #181715 !important;
  --yt-spec-text-secondary: #4e4a43 !important;
  --yt-spec-icon-active-other: #181715 !important;
  --yt-spec-icon-inactive: #4e4a43 !important;
  --yt-spec-base-background: #f6f4ef !important;
  --yt-spec-raised-background: #ffffff !important;
  --yt-spec-additive-background: rgba(24, 23, 21, 0.06) !important;
}

/* Remove dark hero fullbleed image & repeating 50vh/100vh gradient band */
ytmusic-browse-response .immersive-background,
ytmusic-browse-response .immersive-background ytmusic-fullbleed-thumbnail-renderer {
  display: none !important;
  opacity: 0 !important;
}

ytmusic-browse-response[has-background]:not([disable-gradient]) .background-gradient.ytmusic-browse-response,
.background-gradient.ytmusic-browse-response,
.background-gradient.ytmusic-immersive-carousel-shelf-renderer,
ytmusic-player-page .background-gradient.ytmusic-player-page {
  background-image: none !important;
  background-color: #f6f4ef !important;
  background-repeat: no-repeat !important;
}

#nav-bar-background.ytmusic-app-layout {
  background: #ebe6dd !important;
  border-bottom: 1px solid rgba(24, 23, 21, 0.11) !important;
}

#nav-bar-divider.ytmusic-app-layout {
  background-color: #ebe6dd !important;
  border-top-color: rgba(24, 23, 21, 0.11) !important;
}

#mini-guide-background.ytmusic-app-layout {
  background: #efeae1 !important;
  border-right: 1px solid rgba(24, 23, 21, 0.11) !important;
}

#player-bar-background.ytmusic-app-layout {
  background: #eae5dc !important;
}

ytmusic-nav-bar {
  background-color: #ebe6dd !important;
  border-bottom: 1px solid rgba(24, 23, 21, 0.11) !important;
  color: #181715 !important;
  --iron-icon-fill-color: #181715 !important;
  --icon-color: #181715 !important;
}

html.pear-blur-navbar ytmusic-nav-bar,
html.pear-blur-navbar #nav-bar-background.ytmusic-app-layout {
  background: rgba(235, 230, 221, 0.88) !important;
}

ytmusic-logo img.logo,
ytmusic-logo .logo {
  filter: invert(1) hue-rotate(180deg) !important;
}

ytmusic-nav-bar yt-icon,
ytmusic-nav-bar yt-icon-button,
ytmusic-cast-button,
ytmusic-cast-button .cast-button,
ytmusic-guide-renderer yt-icon,
ytmusic-player-bar yt-icon,
ytmusic-player-bar yt-icon-button {
  color: #181715 !important;
  --iron-icon-fill-color: #181715 !important;
  --icon-color: #181715 !important;
}

ytmusic-guide-renderer,
tp-yt-app-drawer #contentContainer {
  background-color: #efeae1 !important;
  border-right: 1px solid rgba(24, 23, 21, 0.11) !important;
  color: #181715 !important;
}

ytmusic-guide-entry-renderer,
ytmusic-guide-entry-renderer a,
ytmusic-guide-entry-renderer .title {
  color: #181715 !important;
}

ytmusic-guide-entry-renderer .subtitle {
  color: #4e4a43 !important;
  --yt-endpoint-color: #4e4a43 !important;
}

ytmusic-guide-entry-renderer[active],
ytmusic-guide-entry-renderer[active] tp-yt-paper-item.ytmusic-guide-entry-renderer {
  background-color: rgba(36, 107, 69, 0.12) !important;
}

ytmusic-player-bar {
  background-color: #eae5dc !important;
  border-top: 1px solid rgba(24, 23, 21, 0.12) !important;
  color: #181715 !important;
}

ytmusic-player-bar .title,
ytmusic-player-bar .content-info-wrapper .title,
ytmusic-player-bar .time-info {
  color: #181715 !important;
}

ytmusic-player-bar .byline,
ytmusic-player-bar .byline a,
ytmusic-player-bar .subtitle,
ytmusic-player-bar .subtitle a {
  color: #4e4a43 !important;
  --yt-endpoint-color: #4e4a43 !important;
}

ytmusic-two-row-item-renderer .title,
ytmusic-responsive-list-item-renderer .title,
ytmusic-carousel-shelf-basic-header-renderer .title,
ytmusic-shelf-renderer .title {
  color: #181715 !important;
}

ytmusic-two-row-item-renderer .subtitle,
ytmusic-two-row-item-renderer .subtitle a,
ytmusic-responsive-list-item-renderer .secondary-flex-columns,
ytmusic-responsive-list-item-renderer .secondary-flex-columns .flex-column,
ytmusic-responsive-list-item-renderer .secondary-flex-columns a,
ytmusic-responsive-list-item-renderer .fixed-column,
ytmusic-carousel-shelf-basic-header-renderer .strapline,
ytmusic-inline-badge-renderer {
  color: #4e4a43 !important;
  --yt-endpoint-color: #4e4a43 !important;
}

.ytSpecButtonShapeNextMono.ytSpecButtonShapeNextTonal {
  background: rgba(24, 23, 21, 0.08) !important;
  color: #181715 !important;
}

.ytSpecButtonShapeNextMono.ytSpecButtonShapeNextTonal:hover {
  background: rgba(24, 23, 21, 0.14) !important;
}

.ytSpecButtonShapeNextMono.ytSpecButtonShapeNextOutline {
  color: #181715 !important;
  border-color: rgba(24, 23, 21, 0.24) !important;
  background: transparent !important;
}

.ytSpecButtonShapeNextMono.ytSpecButtonShapeNextOutline:hover {
  background: rgba(24, 23, 21, 0.08) !important;
}

.ytSpecButtonShapeNextMono.ytSpecButtonShapeNextText {
  color: #181715 !important;
}

.ytSpecButtonShapeNextMono.ytSpecButtonShapeNextFilled {
  background: #181715 !important;
  color: #f6f4ef !important;
}

yt-icon-button.ytmusic-carousel-shelf-renderer {
  color: #181715 !important;
  border-color: rgba(24, 23, 21, 0.24) !important;
  background: rgba(24, 23, 21, 0.04) !important;
}

yt-icon-button.ytmusic-carousel-shelf-renderer[disabled] {
  opacity: 0.45 !important;
  color: rgba(24, 23, 21, 0.42) !important;
}

tp-yt-paper-listbox,
ytmusic-menu-popup-renderer,
ytmusic-multi-page-menu-renderer {
  background-color: #ffffff !important;
  color: #181715 !important;
  border: 1px solid rgba(24, 23, 21, 0.12) !important;
}

ytmusic-search-box .search-box,
ytmusic-search-box .search-container,
ytmusic-search-box #suggestion-list,
ytmusic-search-suggestion,
ytmusic-search-box input {
  background-color: #ffffff !important;
  color: #181715 !important;
  border-color: rgba(24, 23, 21, 0.16) !important;
}

ytmusic-search-box yt-icon {
  color: #4e4a43 !important;
  --iron-icon-fill-color: #4e4a43 !important;
  --icon-color: #4e4a43 !important;
}

ytmusic-search-box input::placeholder {
  color: #6a655c !important;
}

ytmusic-chip-cloud-chip-renderer {
  background: transparent !important;
  border: none !important;
}

ytmusic-chip-cloud-chip-renderer a,
ytmusic-chip-cloud-chip-renderer a.ytmusic-chip-cloud-chip-renderer {
  background-color: #e6e0d4 !important;
  color: #181715 !important;
  border: 1px solid rgba(24, 23, 21, 0.13) !important;
  border-radius: 8px !important;
}

ytmusic-chip-cloud-chip-renderer a:hover,
ytmusic-chip-cloud-chip-renderer a.ytmusic-chip-cloud-chip-renderer:hover {
  background-color: #dcd5c7 !important;
}

ytmusic-chip-cloud-chip-renderer[is-selected] a,
ytmusic-chip-cloud-chip-renderer[is-selected] a.ytmusic-chip-cloud-chip-renderer {
  background-color: #181715 !important;
  color: #f6f4ef !important;
  border-color: #181715 !important;
}

#pear-settings-overlay {
  background: rgba(24, 23, 21, 0.42) !important;
}

.pear-modal {
  border-color: rgba(24, 23, 21, 0.14) !important;
  box-shadow: 0 24px 64px rgba(24, 23, 21, 0.22) !important;
}

.pear-tab:hover,
.pear-cat-btn:hover {
  background: rgba(24, 23, 21, 0.06) !important;
}

.pear-tab.active,
.pear-cat-btn.active {
  background: rgba(36, 107, 69, 0.12) !important;
}

.pear-cfg-btn,
.pear-btn,
.pear-chip,
.pear-check-chip,
.pear-meta-tag {
  background: rgba(24, 23, 21, 0.05) !important;
  border-color: rgba(24, 23, 21, 0.14) !important;
  color: #181715 !important;
}

.pear-fui-rack .pear-btn,
.pear-fui-rack .pear-chip,
.pear-fui-rack .pear-meta-tag {
  background: rgba(230, 237, 243, 0.08) !important;
  border-color: rgba(230, 237, 243, 0.22) !important;
  color: #e6edf3 !important;
}

.pear-btn:hover,
.pear-cfg-btn:hover,
.pear-cfg-btn[aria-expanded="true"] {
  background: rgba(24, 23, 21, 0.1) !important;
}

.pear-btn--primary {
  background: #246b45 !important;
  border-color: #246b45 !important;
  color: #f6f4ef !important;
}

.pear-btn--primary:hover {
  background: #1d5738 !important;
}

.pear-toggle {
  background: #8a8377 !important;
  border-color: rgba(24, 23, 21, 0.35) !important;
}

.pear-toggle-thumb {
  background: #ffffff !important;
  border: 1px solid rgba(24, 23, 21, 0.25) !important;
}

.pear-toggle.on {
  background: #246b45 !important;
  border-color: #246b45 !important;
}

.pear-pip-btn--primary {
  background: #246b45 !important;
  border-color: #246b45 !important;
  color: #f6f4ef !important;
}

.pear-lyric-state--error {
  color: #b91c1c !important;
}

.pear-status-banner--ok {
  color: #16442b !important;
  background: rgba(36, 107, 69, 0.1) !important;
  border-color: rgba(36, 107, 69, 0.3) !important;
}

.pear-status-banner--error {
  color: #7f1d1d !important;
  background: rgba(220, 38, 38, 0.09) !important;
  border-color: rgba(220, 38, 38, 0.3) !important;
}

.pear-code-block {
  color: #1f3327 !important;
  background: #f0ece4 !important;
}

.pear-subconfig input[type="range"]::-webkit-slider-runnable-track {
  background: #d5cfc3 !important;
}

.pear-subconfig input[type="range"]::-webkit-slider-thumb {
  border-color: #f6f4ef !important;
}

.pear-nav-btn,
.pear-pill-btn {
  background: rgba(24, 23, 21, 0.06) !important;
  border-color: rgba(24, 23, 21, 0.14) !important;
  color: #181715 !important;
}

.pear-nav-btn:hover,
.pear-pill-btn:hover {
  background: rgba(24, 23, 21, 0.12) !important;
}

.pear-pill-btn.is-active {
  background: rgba(36, 107, 69, 0.16) !important;
  border-color: #246b45 !important;
  color: #16442b !important;
}

.pear-nav-btn--pear {
  background: rgba(36, 107, 69, 0.1) !important;
  border-color: rgba(36, 107, 69, 0.32) !important;
  color: #1b5235 !important;
}

.pear-clock {
  color: #4a463f !important;
}

.pear-toast,
.pear-popover,
#pear-lyrics-panel,
.pear-cmd-box,
#pear-mini-player {
  background: #ffffff !important;
  color: #181715 !important;
  border-color: rgba(24, 23, 21, 0.14) !important;
  box-shadow: 0 14px 36px rgba(24, 23, 21, 0.16) !important;
}

.pear-lyrics-header,
.pear-popover-title {
  color: #1b5235 !important;
  border-bottom-color: rgba(24, 23, 21, 0.1) !important;
}

.pear-lyric-line {
  color: #5b574f !important;
}

.pear-lyric-line:hover {
  background: rgba(24, 23, 21, 0.05) !important;
  color: #181715 !important;
}

.pear-lyric-line.active {
  color: #11100e !important;
  background: rgba(36, 107, 69, 0.12) !important;
}

.pear-cmd-overlay {
  background: rgba(24, 23, 21, 0.36) !important;
}

.pear-cmd-item {
  color: #181715 !important;
}

.pear-cmd-item:hover,
.pear-cmd-item.selected {
  background: rgba(36, 107, 69, 0.12) !important;
  border-color: rgba(36, 107, 69, 0.3) !important;
}

.pear-mini-btn {
  background: rgba(24, 23, 21, 0.06) !important;
  border-color: rgba(24, 23, 21, 0.14) !important;
  color: #181715 !important;
}

.pear-mini-btn--primary {
  background: #246b45 !important;
  border-color: #246b45 !important;
  color: #f6f4ef !important;
}

.pear-mini-artist,
.pear-mini-time,
.pear-cmd-empty {
  color: #5b574f !important;
}

.pear-modal-body::-webkit-scrollbar-thumb,
.pear-rail::-webkit-scrollbar-thumb,
.pear-history-list::-webkit-scrollbar-thumb,
.pear-code-block::-webkit-scrollbar-thumb,
::-webkit-scrollbar-thumb {
  background: rgba(24, 23, 21, 0.22) !important;
}

.pear-modal-body::-webkit-scrollbar-thumb:hover,
::-webkit-scrollbar-thumb:hover {
  background: rgba(24, 23, 21, 0.36) !important;
}

#progress-bar #primaryProgress,
tp-yt-paper-progress #primaryProgress {
  background-color: #246b45 !important;
}
"#;

pub fn builtin_themes() -> &'static [BuiltinTheme] {
    static THEMES: &[BuiltinTheme] = &[
        BuiltinTheme {
            id: "oled-obsidian",
            name_en: "OLED Obsidian",
            name_ru: "Глубокий OLED",
            description_en: "True black background with sharp hairline borders and calm green focus accents.",
            description_ru: "Чисто чёрный фон для OLED-экранов, тонкие границы и спокойный зелёный акцент.",
            mode: "dark",
            swatches: ["#000000", "#0e0f12", "#4cc764"],
            css: OLED_OBSIDIAN_CSS,
        },
        BuiltinTheme {
            id: "vinyl-amber",
            name_en: "Warm Vinyl",
            name_ru: "Тёплый винил",
            description_en: "Espresso charcoal surfaces paired with analog hi-fi amber accents.",
            description_ru: "Тёплый графитовый фон с янтарным акцентом в духе аналоговой аудиотехники.",
            mode: "dark",
            swatches: ["#141210", "#1e1a16", "#d9923b"],
            css: VINYL_AMBER_CSS,
        },
        BuiltinTheme {
            id: "nordic-slate",
            name_en: "Nordic Slate",
            name_ru: "Северный сланец",
            description_en: "Balanced cool slate canvas with restrained fjord-teal accents.",
            description_ru: "Спокойный сланцевый фон с приглушённым бирюзовым акцентом.",
            mode: "dark",
            swatches: ["#141820", "#1d232e", "#5da8b8"],
            css: NORDIC_SLATE_CSS,
        },
        BuiltinTheme {
            id: "paper-daylight",
            name_en: "Daylight Paper",
            name_ru: "Дневная бумага",
            description_en: "Warm ivory light theme with high-contrast ink and forest green accents.",
            description_ru: "Светлая тема оттенка слоновой кости с контрастным текстом и лесным акцентом.",
            mode: "light",
            swatches: ["#f6f4ef", "#eae5dc", "#246b45"],
            css: PAPER_DAYLIGHT_CSS,
        },
    ];
    THEMES
}

pub fn find_builtin(id: &str) -> Option<&'static BuiltinTheme> {
    builtin_themes().iter().find(|t| t.id == id)
}

pub fn localized_payloads(lang: Language) -> Vec<BuiltinThemePayload> {
    builtin_themes()
        .iter()
        .map(|t| BuiltinThemePayload {
            id: t.id,
            name: t.localized_name(lang),
            description: t.localized_description(lang),
            mode: t.mode,
            swatches: t.swatches,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn builtin_themes_are_unique_and_cover_dark_and_light() {
        let themes = builtin_themes();
        assert_eq!(themes.len(), 4);
        let mut ids = HashSet::new();
        let mut has_dark = false;
        let mut has_light = false;
        for t in themes {
            assert!(ids.insert(t.id), "duplicate theme id: {}", t.id);
            assert!(!t.name_en.is_empty());
            assert!(!t.name_ru.is_empty());
            assert!(!t.description_en.is_empty());
            assert!(!t.description_ru.is_empty());
            assert!(!t.css.is_empty());
            assert!(t.css.contains("--pear-ui-bg"));
            assert!(t.css.contains("--pear-ui-accent"));
            assert!(t.css.contains("ytmusic-player-bar"));
            if t.mode == "dark" {
                has_dark = true;
            }
            if t.mode == "light" {
                has_light = true;
            }
        }
        assert!(has_dark);
        assert!(has_light);
        assert!(find_builtin("paper-daylight").is_some());
        assert!(find_builtin("does-not-exist").is_none());
    }

    #[test]
    fn builtin_themes_fix_ytm_gradients_chips_and_light_contrast() {
        for t in builtin_themes() {
            assert!(
                t.css.contains("html[music-web-color-migration]"),
                "theme {} must override html[music-web-color-migration]",
                t.id
            );
            assert!(
                t.css.contains(".background-gradient.ytmusic-browse-response"),
                "theme {} must override browse background-gradient",
                t.id
            );
            assert!(
                t.css.contains("background-repeat: no-repeat"),
                "theme {} must disable gradient repeat",
                t.id
            );
            assert!(
                t.css.contains("#nav-bar-background.ytmusic-app-layout"),
                "theme {} must style #nav-bar-background",
                t.id
            );
            assert!(
                t.css.contains("ytmusic-chip-cloud-chip-renderer {\n  background: transparent !important;"),
                "theme {} must keep outer chip wrapper transparent",
                t.id
            );
        }

        let light = find_builtin("paper-daylight").expect("paper-daylight must exist");
        assert!(light.css.contains("--ytmusic-overlay-text-secondary"));
        assert!(light.css.contains(".ytSpecButtonShapeNextMono"));
        assert!(light.css.contains("ytmusic-logo img.logo"));
        assert!(light.css.contains("yt-icon-button.ytmusic-carousel-shelf-renderer"));
        assert!(light.css.contains("ytmusic-browse-response .immersive-background"));
    }
}
