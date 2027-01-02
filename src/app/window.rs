use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use global_hotkey::GlobalHotKeyEvent;
use muda::MenuEvent;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::{Fullscreen, ResizeDirection, WindowBuilder};
use tokio::sync::mpsc;
use tracing::{error, info, warn};
use tray_icon::menu::MenuEvent as TrayMenuEvent;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
use url::Url;
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

use crate::app::autostart;
use crate::app::icon;
use crate::app::menu::{AppMenuBar, MenuAction};
use crate::app::single_instance::{self, InstanceAcquisition};
use crate::app::tray::{AppTray, TrayAction};
use crate::cli::CliArgs;
use crate::config::ConfigStore;
use crate::frontend;
use crate::i18n::Language;
use crate::ipc::{FrontendMessage, PlayerControlCommand};
use crate::plugins::proxy::{self, AuthProxyConfig};
use crate::plugins::shortcuts::{GlobalShortcutsBridge, OsMediaControls, ShortcutsConfig};
use crate::plugins::{BackendNotification, PluginRuntimeManager};
use crate::song_info::{LikeState, QueueItem, RepeatMode, SharedPlayerState, SongInfo, VolumeState};

#[derive(Debug)]
pub enum UserEvent {
    IpcRaw(String),
    Control(PlayerControlCommand),
    BackendNotify(BackendNotification),
    Menu(muda::MenuId),
    TrayMenu(tray_icon::menu::MenuId),
    TrayClick,
    HotKey(GlobalHotKeyEvent),
    ExternalWake(Option<String>),
    TrySuspendIfIdle(u64),
    SuspendCompleted { generation: u64, succeeded: bool },
    TrimTrayMemory(u64),
    DownloadFolderPicked(Option<std::path::PathBuf>),
    ThemeFilePicked(Option<std::path::PathBuf>),
    HistoryExportDone(Result<Option<String>, String>),
    SyncMediaControls(Box<crate::song_info::PlayerState>),
    SmokeRunCheck,
    SmokeTimeout,
}

#[derive(Debug)]
enum PlayerStateUpdateMsg {
    Song(Box<SongInfo>),
    Position(f64),
    Playback { is_playing: bool, elapsed: Option<f64> },
    Volume(VolumeState),
    Queue(Vec<QueueItem>),
    LikeState(LikeState),
    Repeat(RepeatMode),
    Shuffle(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum WebViewSuspendState {
    #[default]
    Active,
    Suspending(u64),
    Suspended,
}

#[derive(Default)]
struct TrayDietState {
    is_window_hidden: bool,
    is_playing: bool,
    last_smtc_pos: Option<f64>,
    suspend_state: WebViewSuspendState,
    suspend_generation: u64,
    trim_generation: u64,
    last_trim_at: Option<std::time::Instant>,
    cached_theme_paths: Vec<String>,
    cached_themes: Vec<crate::config::ThemeCss>,
}

impl TrayDietState {
    fn is_webview_suspended(&self) -> bool {
        self.suspend_state == WebViewSuspendState::Suspended
    }

    fn load_themes_cached(&mut self, config_store: &ConfigStore) -> Vec<crate::config::ThemeCss> {
        let paths = config_store.read_with(|c| c.options.themes.clone());
        if paths != self.cached_theme_paths {
            self.cached_themes = config_store.load_theme_css();
            self.cached_theme_paths = paths;
        }
        self.cached_themes.clone()
    }

    fn invalidate_themes_cache(&mut self) {
        self.cached_theme_paths.clear();
    }
}

const SUSPEND_DEBOUNCE_SECS: u64 = 7;
const INITIAL_TRIM_DELAY_SECS: u64 = 3;
const PERIODIC_TRIM_INTERVAL_SECS: u64 = 300;

fn autostart_config_dir_arg(config_store: &ConfigStore) -> Option<&std::path::Path> {
    let current = config_store.config_dir();
    // Compare against the ProjectDirs profile, not `default_config_dir()`. The latter
    // follows `RIPEPEAR_CONFIG_DIR` / `PEAR_CONFIG_DIR`, which are usually absent at login.
    let default = ConfigStore::project_dirs_config_dir();
    let current_norm = current.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
    let default_norm = default.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
    if current_norm == default_norm {
        None
    } else {
        Some(current)
    }
}

const ALLOWED_IN_APP_HOSTS: &[&str] = &[
    "music.youtube.com",
    "accounts.google.com",
    "accounts.youtube.com",
    "consent.youtube.com",
    "consent.google.com",
    "myaccount.google.com",
    "gds.google.com",
    "www.youtube.com",
    "youtube.com",
];

fn ipv4_is_private_or_local(v4: std::net::Ipv4Addr) -> bool {
    v4.is_loopback()
        || v4.is_unspecified()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
}

fn is_private_or_loopback_host(host: &str) -> bool {
    let lower = host.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") || lower == "::1" {
        return true;
    }
    if let Ok(ip) = lower.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => ipv4_is_private_or_local(v4),
            std::net::IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    ipv4_is_private_or_local(v4)
                } else {
                    v6.is_loopback()
                        || v6.is_unspecified()
                        || v6.is_unique_local()
                        || v6.is_unicast_link_local()
                }
            }
        };
    }
    false
}

pub fn is_safe_external_url(raw_url: &str) -> bool {
    Url::parse(raw_url).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.username().is_empty()
            && u.password().is_none()
            && u.host_str()
                .is_some_and(|h| !is_private_or_loopback_host(h))
    })
}

pub fn is_allowed_in_app_url(raw_url: &str, allow_local_and_about: bool) -> bool {
    if let Some(rest) = raw_url.strip_prefix("blob:") {
        return Url::parse(rest).is_ok_and(|u| {
            u.scheme() == "https"
                && u.host_str()
                    .is_some_and(|h| h.eq_ignore_ascii_case("music.youtube.com"))
        });
    }
    if allow_local_and_about
        && (raw_url.starts_with("about:") || raw_url.starts_with("data:"))
    {
        return true;
    }
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    if allow_local_and_about
        && matches!(parsed.scheme(), "http" | "https")
        && (lower == "127.0.0.1" || lower == "localhost")
    {
        return true;
    }
    if parsed.scheme() != "https" {
        return false;
    }
    ALLOWED_IN_APP_HOSTS
        .iter()
        .any(|h| lower == *h || lower.ends_with(&format!(".{h}")))
}

pub fn is_ytm_url(raw_url: &str) -> bool {
    Url::parse(raw_url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && matches!(u.port(), None | Some(443))
            && u.host_str()
                .is_some_and(|h| h.eq_ignore_ascii_case("music.youtube.com"))
    })
}

fn is_allowed_ipc_origin_fast(uri: &wry::http::Uri, allow_local_and_about: bool) -> bool {
    if uri.scheme_str() == Some("https")
        && uri
            .host()
            .is_some_and(|h| h.eq_ignore_ascii_case("music.youtube.com"))
    {
        return true;
    }
    if allow_local_and_about {
        if uri.scheme_str() == Some("about") || uri.to_string().starts_with("about:") {
            return true;
        }
        if matches!(uri.scheme_str(), Some("http" | "https"))
            && uri
                .host()
                .is_some_and(|h| h == "127.0.0.1" || h.eq_ignore_ascii_case("localhost"))
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
fn is_allowed_ipc_origin(uri: &str, allow_local_and_about: bool) -> bool {
    if is_ytm_url(uri) {
        return true;
    }
    if allow_local_and_about {
        if uri.starts_with("about:") {
            return true;
        }
        if let Ok(parsed) = Url::parse(uri)
            && matches!(parsed.scheme(), "http" | "https")
            && parsed
                .host_str()
                .is_some_and(|h| h == "127.0.0.1" || h.eq_ignore_ascii_case("localhost"))
        {
            return true;
        }
    }
    false
}

fn position_visible_on_monitors(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    event_loop: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
) -> bool {
    event_loop.available_monitors().any(|m| {
        let scale = m.scale_factor();
        let phys_w = i32::try_from(((width as f64) * scale).round() as u64).unwrap_or(i32::MAX);
        let phys_h = i32::try_from(((height as f64) * scale).round() as u64).unwrap_or(i32::MAX);
        let win_right = x.saturating_add(phys_w);
        let win_bottom = y.saturating_add(phys_h);
        let pos = m.position();
        let size = m.size();
        let mon_w = i32::try_from(size.width).unwrap_or(i32::MAX);
        let mon_h = i32::try_from(size.height).unwrap_or(i32::MAX);
        let mon_right = pos.x.saturating_add(mon_w);
        let mon_bottom = pos.y.saturating_add(mon_h);
        let overlap_w = win_right.min(mon_right).saturating_sub(x.max(pos.x));
        let overlap_h = win_bottom.min(mon_bottom).saturating_sub(y.max(pos.y));
        overlap_w >= 80 && overlap_h >= 60
    })
}

#[cfg(windows)]
fn apply_windows_dark_titlebar(window: &tao::window::Window) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};

    let hwnd = HWND(window.hwnd() as *mut std::ffi::c_void);
    let enabled: i32 = 1;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &enabled as *const i32 as *const std::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(windows)]
fn apply_windows_rounded_corners(window: &tao::window::Window) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };

    let hwnd = HWND(window.hwnd() as *mut std::ffi::c_void);
    let pref = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const std::ffi::c_void,
            std::mem::size_of_val(&pref) as u32,
        );
    }
}

#[cfg(windows)]
fn raw_hwnd(window: &tao::window::Window) -> Option<*mut std::ffi::c_void> {
    use tao::platform::windows::WindowExtWindows;
    Some(window.hwnd() as *mut std::ffi::c_void)
}

#[cfg(not(windows))]
fn raw_hwnd(_window: &tao::window::Window) -> Option<*mut std::ffi::c_void> {
    None
}

#[cfg(windows)]
fn ensure_webview2_runtime_env() {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
    };
    use windows::core::PCWSTR;

    if std::env::var_os("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER")
        .is_some_and(|v| !v.is_empty())
    {
        return;
    }

    let has_reg_pv = |root: HKEY, subkey: &str| -> bool {
        let subkey_w: Vec<u16> = OsStr::new(subkey).encode_wide().chain(Some(0)).collect();
        let val_w: Vec<u16> = OsStr::new("pv").encode_wide().chain(Some(0)).collect();
        let mut buf = [0u16; 64];
        let mut bytes = (buf.len() * std::mem::size_of::<u16>()) as u32;
        let status = unsafe {
            RegGetValueW(
                root,
                PCWSTR(subkey_w.as_ptr()),
                PCWSTR(val_w.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
                Some(&mut bytes),
            )
        };
        if status.is_err() {
            return false;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
        len > 0
    };

    if has_reg_pv(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
    ) || has_reg_pv(
        HKEY_CURRENT_USER,
        r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
    ) {
        return;
    }

    let mut roots = Vec::new();
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        roots.push(std::path::PathBuf::from(pf86).join(r"Microsoft\EdgeWebView\Application"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        roots.push(std::path::PathBuf::from(pf).join(r"Microsoft\EdgeWebView\Application"));
    }

    let mut best: Option<(Vec<u64>, std::path::PathBuf)> = None;
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || !path.join("msedgewebview2.exe").is_file() {
                continue;
            }
            let name = entry.file_name();
            let parts: Vec<u64> = name
                .to_string_lossy()
                .split('.')
                .filter_map(|p| p.parse::<u64>().ok())
                .collect();
            if parts.is_empty() {
                continue;
            }
            if best.as_ref().is_none_or(|(b_parts, _)| parts > *b_parts) {
                best = Some((parts, path));
            }
        }
    }

    if let Some((_, folder)) = best {
        info!("Using fallback WebView2 runtime folder: {:?}", folder);
        // SAFETY: Called once during startup before tokio::runtime or worker threads are spawned.
        unsafe {
            std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &folder);
        }
    }
}

#[cfg(windows)]
fn resume_webview_if_suspended(webview: &wry::WebView, diet: &mut TrayDietState) {
    if diet.suspend_state == WebViewSuspendState::Active {
        return;
    }
    let was_suspended = diet.suspend_state == WebViewSuspendState::Suspended;
    if !was_suspended {
        diet.suspend_state = WebViewSuspendState::Active;
        return;
    }
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use windows::core::Interface;
    use wry::WebViewExtWindows;

    if let Ok(wv3) = webview.webview().cast::<ICoreWebView2_3>() {
        unsafe {
            match wv3.Resume() {
                Ok(()) => diet.suspend_state = WebViewSuspendState::Active,
                Err(e) => warn!("WebView2 Resume failed (keeping Suspended state): {}", e),
            }
        }
    } else {
        diet.suspend_state = WebViewSuspendState::Active;
    }
}

#[cfg(not(windows))]
fn resume_webview_if_suspended(_webview: &wry::WebView, diet: &mut TrayDietState) {
    diet.suspend_state = WebViewSuspendState::Active;
}

#[cfg(windows)]
fn try_suspend_webview(
    webview: &wry::WebView,
    diet: &mut TrayDietState,
    generation: u64,
    proxy: &EventLoopProxy<UserEvent>,
) {
    if diet.suspend_state != WebViewSuspendState::Active || !diet.is_window_hidden || diet.is_playing {
        return;
    }
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use webview2_com::TrySuspendCompletedHandler;
    use windows::core::Interface;
    use wry::WebViewExtWindows;

    let Ok(wv3) = webview.webview().cast::<ICoreWebView2_3>() else {
        return;
    };
    let p = proxy.clone();
    let handler = TrySuspendCompletedHandler::create(Box::new(move |hr, is_suspended| {
        let succeeded = match hr {
            Ok(()) => is_suspended,
            Err(e) => {
                warn!("WebView2 TrySuspend callback error: {}", e);
                false
            }
        };
        if !succeeded {
            tracing::debug!("WebView2 TrySuspend declined (is_suspended=false)");
        } else {
            tracing::debug!("WebView2 suspended in tray");
        }
        let _ = p.send_event(UserEvent::SuspendCompleted {
            generation,
            succeeded,
        });
        Ok(())
    }));
    unsafe {
        if let Err(e) = wv3.TrySuspend(&handler) {
            warn!("WebView2 TrySuspend call failed: {}", e);
            return;
        }
    }
    diet.suspend_state = WebViewSuspendState::Suspending(generation);
}

#[cfg(not(windows))]
fn try_suspend_webview(
    _webview: &wry::WebView,
    _diet: &mut TrayDietState,
    _generation: u64,
    _proxy: &EventLoopProxy<UserEvent>,
) {
}

#[cfg(windows)]
fn collect_webview_pids(webview: &wry::WebView) -> Vec<u32> {
    use std::collections::HashSet;
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment8;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::core::Interface;
    use wry::WebViewExtWindows;

    let mut pids = HashSet::new();
    if let Ok(env8) = webview.environment().cast::<ICoreWebView2Environment8>()
        && let Ok(collection) = unsafe { env8.GetProcessInfos() }
    {
        let mut count = 0u32;
        if unsafe { collection.Count(&mut count) }.is_ok() {
            for i in 0..count {
                if let Ok(info) = unsafe { collection.GetValueAtIndex(i) } {
                    let mut pid = 0i32;
                    if unsafe { info.ProcessId(&mut pid) }.is_ok() && pid > 0 {
                        pids.insert(pid as u32);
                    }
                }
            }
        }
    }

    if pids.is_empty() {
        let mut browser_pid = 0u32;
        if unsafe { webview.webview().BrowserProcessId(&mut browser_pid) }.is_ok()
            && browser_pid != 0
        {
            pids.insert(browser_pid);
            let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
            if let Ok(snap) = snap {
                let mut rows = Vec::new();
                let mut entry = PROCESSENTRY32W {
                    dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                    ..Default::default()
                };
                if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
                    loop {
                        rows.push((entry.th32ProcessID, entry.th32ParentProcessID));
                        if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                            break;
                        }
                    }
                }
                unsafe {
                    let _ = CloseHandle(snap);
                }
                let mut added = true;
                while added {
                    added = false;
                    for &(pid, ppid) in &rows {
                        if pids.contains(&ppid) && pids.insert(pid) {
                            added = true;
                        }
                    }
                }
            }
        }
    }

    pids.into_iter().collect()
}

#[cfg(windows)]
fn trim_process_working_sets(pids: Vec<u32>) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
    };

    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
    for pid in pids {
        unsafe {
            if let Ok(handle) = OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            ) {
                let _ = K32EmptyWorkingSet(handle);
                let _ = CloseHandle(handle);
            }
        }
    }
}

fn schedule_suspend_if_idle(diet: &mut TrayDietState, proxy: &EventLoopProxy<UserEvent>) {
    diet.suspend_generation = diet.suspend_generation.wrapping_add(1);
    let generation = diet.suspend_generation;
    let p = proxy.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(SUSPEND_DEBOUNCE_SECS)).await;
        let _ = p.send_event(UserEvent::TrySuspendIfIdle(generation));
    });
}

fn schedule_tray_trim(
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
    delay_secs: u64,
) {
    diet.trim_generation = diet.trim_generation.wrapping_add(1);
    let generation = diet.trim_generation;
    let p = proxy.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(delay_secs)).await;
        let _ = p.send_event(UserEvent::TrimTrayMemory(generation));
    });
}

fn set_window_and_webview_visible(
    window: &tao::window::Window,
    webview: &wry::WebView,
    visible: bool,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
) {
    if visible {
        diet.suspend_generation = diet.suspend_generation.wrapping_add(1);
        diet.trim_generation = diet.trim_generation.wrapping_add(1);
        resume_webview_if_suspended(webview, diet);
        #[cfg(windows)]
        {
            use wry::{MemoryUsageLevel, WebViewExtWindows};
            let _ = webview.set_memory_usage_level(MemoryUsageLevel::Normal);
        }
        if window.is_minimized() {
            window.set_minimized(false);
        }
        window.set_visible(true);
        let _ = webview.set_visible(true);
        window.set_focus();
        diet.is_window_hidden = false;
    } else {
        let _ = webview.set_visible(false);
        #[cfg(windows)]
        {
            use wry::{MemoryUsageLevel, WebViewExtWindows};
            let _ = webview.set_memory_usage_level(MemoryUsageLevel::Low);
        }
        window.set_visible(false);
        diet.is_window_hidden = true;
        if diet.is_playing {
            schedule_tray_trim(diet, proxy, INITIAL_TRIM_DELAY_SECS);
        } else {
            schedule_suspend_if_idle(diet, proxy);
        }
    }
}

fn eval_script_resuming(
    webview: &wry::WebView,
    js: &str,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
) -> bool {
    resume_webview_if_suspended(webview, diet);
    let ok = match webview.evaluate_script(js) {
        Ok(()) => true,
        Err(e) => {
            warn!("WebView evaluate_script failed: {}", e);
            false
        }
    };
    if diet.is_window_hidden && !diet.is_playing {
        schedule_suspend_if_idle(diet, proxy);
    }
    ok
}

fn eval_ui_script_if_awake(
    webview: &wry::WebView,
    js: &str,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
) {
    if diet.is_window_hidden && !diet.is_playing && diet.is_webview_suspended() {
        return;
    }
    let _ = eval_script_resuming(webview, js, diet, proxy);
}

fn base_window_title(cfg: &crate::config::AppConfig) -> String {
    cfg.options
        .custom_window_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("RipePear")
        .to_string()
}

static FILE_DIALOG_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn spawn_file_dialog<F, R>(
    window: &tao::window::Window,
    config_store: &ConfigStore,
    proxy: &EventLoopProxy<UserEvent>,
    f: F,
    map_event: fn(R) -> UserEvent,
) -> bool
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    use std::sync::atomic::Ordering;
    if FILE_DIALOG_OPEN
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }
    let restore_aot = config_store.read_with(|c| c.options.always_on_top);
    if restore_aot {
        window.set_always_on_top(false);
    }
    let p = proxy.clone();
    match std::thread::Builder::new()
        .name("pear-file-dialog".to_string())
        .spawn(move || {
            let res = f();
            FILE_DIALOG_OPEN.store(false, Ordering::Release);
            let _ = p.send_event(map_event(res));
        }) {
        Ok(_) => true,
        Err(e) => {
            warn!("Failed to spawn file dialog thread: {}", e);
            FILE_DIALOG_OPEN.store(false, Ordering::Release);
            if restore_aot {
                window.set_always_on_top(true);
            }
            false
        }
    }
}

#[derive(Default)]
struct WakeBridge {
    proxy: Option<EventLoopProxy<UserEvent>>,
    pending: Vec<Option<String>>,
}

pub fn run(args: CliArgs) -> i32 {
    #[cfg(windows)]
    if !args.api_only {
        ensure_webview2_runtime_env();
    }

    let config_store = match &args.config_dir {
        Some(dir) => ConfigStore::load_from_dir(dir),
        None => ConfigStore::load_default(),
    };
    let allow_local_and_about = args.smoke_test;
    let cfg = config_store.get();
    let startup_url = cfg.effective_startup_url_validated(args.url.as_deref(), allow_local_and_about);

    let wake_bridge = Arc::new(std::sync::Mutex::new(WakeBridge::default()));
    let mut instance_guard = if !args.smoke_test {
        if args.api_only {
            match single_instance::acquire_api_only(config_store.config_dir()) {
                InstanceAcquisition::Primary(guard) => Some(guard),
                InstanceAcquisition::AlreadyRunning
                | InstanceAcquisition::SecondaryForwarded
                | InstanceAcquisition::SecondaryForwardFailed => {
                    error!("RipePear is already running for this profile; --api-only refused");
                    return 1;
                }
                InstanceAcquisition::Failed => {
                    error!("Failed to acquire single-instance lock");
                    return 1;
                }
            }
        } else {
            let wb = Arc::clone(&wake_bridge);
            match single_instance::acquire_or_forward(
                config_store.config_dir(),
                args.url.as_deref(),
                move |url| {
                    let mut guard = wb.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(p) = &guard.proxy {
                        let _ = p.send_event(UserEvent::ExternalWake(url));
                    } else {
                        guard.pending.push(url);
                    }
                },
            ) {
                InstanceAcquisition::Primary(guard) => {
                    if !guard.is_listening() {
                        warn!("Single-instance wake listener failed to start; continuing with the profile mutex");
                    }
                    Some(guard)
                }
                InstanceAcquisition::SecondaryForwarded => {
                    info!("Forwarded launch to existing RipePear instance");
                    return 0;
                }
                InstanceAcquisition::AlreadyRunning => {
                    error!("A headless --api-only RipePear instance is already running for this profile");
                    return 1;
                }
                InstanceAcquisition::SecondaryForwardFailed => {
                    warn!("Existing RipePear instance is already running, but wake forwarding failed");
                    return 1;
                }
                InstanceAcquisition::Failed => {
                    error!("Failed to acquire single-instance lock");
                    return 1;
                }
            }
        }
    } else {
        None
    };

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .thread_name("pear-rt")
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            error!("Failed to initialize tokio runtime: {}", e);
            return 1;
        }
    };
    let _rt_guard = rt.enter();

    let player = SharedPlayerState::new();
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<PlayerControlCommand>(256);
    let (notify_tx, mut notify_rx) = mpsc::channel::<BackendNotification>(256);
    let (state_tx, mut state_rx) = mpsc::channel::<PlayerStateUpdateMsg>(256);

    {
        let p = player.clone();
        tokio::spawn(async move {
            while let Some(msg) = state_rx.recv().await {
                match msg {
                    PlayerStateUpdateMsg::Song(song) => {
                        let _ = p.update_song(*song).await;
                    }
                    PlayerStateUpdateMsg::Position(elapsed) => p.update_position(elapsed).await,
                    PlayerStateUpdateMsg::Playback {
                        is_playing,
                        elapsed,
                    } => p.update_playback(is_playing, elapsed).await,
                    PlayerStateUpdateMsg::Volume(vol) => p.update_volume(vol).await,
                    PlayerStateUpdateMsg::Queue(items) => p.update_queue(items).await,
                    PlayerStateUpdateMsg::LikeState(st) => p.update_like_state(st).await,
                    PlayerStateUpdateMsg::Repeat(mode) => p.update_repeat(mode).await,
                    PlayerStateUpdateMsg::Shuffle(shuf) => p.update_shuffle(shuf).await,
                }
            }
        });
    }

    let plugin_mgr = PluginRuntimeManager::new(
        config_store.clone(),
        player.clone(),
        cmd_tx.clone(),
        notify_tx,
        args.smoke_test,
        args.api_only,
    );
    plugin_mgr.start();

    if !args.smoke_test {
        crate::updater::cleanup_old_executable();
        if cfg.options.auto_updates {
            let mgr = Arc::clone(&plugin_mgr);
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(5)).await;
                mgr.check_for_updates(false).await;
            });
        }
    }

    if args.api_only {
        info!("Running in --api-only headless mode");
        let mgr_headless = Arc::clone(&plugin_mgr);
        tokio::spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                if let PlayerControlCommand::PluginConfigChanged(pid) = cmd {
                    mgr_headless.notify_config_changed();
                    if pid == "api-server" {
                        mgr_headless.reconcile_api_server().await;
                    } else if pid == "mcp-server" {
                        mgr_headless.reconcile_mcp_server().await;
                    }
                }
            }
        });
        tokio::spawn(async move {
            while notify_rx.recv().await.is_some() {}
        });
        rt.block_on(async {
            let _ = tokio::signal::ctrl_c().await;
        });
        rt.block_on(plugin_mgr.shutdown());
        drop(_rt_guard);
        rt.shutdown_timeout(Duration::from_secs(2));
        return 0;
    }

    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy: EventLoopProxy<UserEvent> = event_loop.create_proxy();
    {
        let mut guard = wake_bridge.lock().unwrap_or_else(|e| e.into_inner());
        for url in guard.pending.drain(..) {
            let _ = proxy.send_event(UserEvent::ExternalWake(url));
        }
        guard.proxy = Some(proxy.clone());
    }

    // Bridge tokio channels -> tao EventLoopProxy
    {
        let p = proxy.clone();
        tokio::spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                if p.send_event(UserEvent::Control(cmd)).is_err() {
                    break;
                }
            }
        });
    }
    {
        let p = proxy.clone();
        tokio::spawn(async move {
            while let Some(n) = notify_rx.recv().await {
                if p.send_event(UserEvent::BackendNotify(n)).is_err() {
                    break;
                }
            }
        });
    }

    // Bridge muda, tray-icon, global-hotkey -> tao EventLoopProxy
    {
        let p = proxy.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
            let _ = p.send_event(UserEvent::Menu(ev.id));
        })));
    }
    {
        let p = proxy.clone();
        TrayMenuEvent::set_event_handler(Some(Arc::new(move |ev: TrayMenuEvent| {
            let _ = p.send_event(UserEvent::TrayMenu(ev.id));
        })));
    }
    {
        let p = proxy.clone();
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                let _ = p.send_event(UserEvent::TrayClick);
            }
        }));
    }
    {
        let p = proxy.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
            let _ = p.send_event(UserEvent::HotKey(ev));
        }));
    }

    let window_title = base_window_title(&cfg);

    let init_width = cfg.window_size.width.max(480);
    let init_height = cfg.window_size.height.max(360);
    let start_visible = !args.smoke_test && (cfg.options.app_visible || !cfg.options.tray);
    let mut win_builder = WindowBuilder::new()
        .with_title(window_title)
        .with_inner_size(LogicalSize::new(init_width, init_height))
        .with_always_on_top(cfg.options.always_on_top)
        .with_visible(start_visible);

    let has_saved_pos = !(cfg.window_position.x == -1 && cfg.window_position.y == -1);
    if has_saved_pos
        && position_visible_on_monitors(
            cfg.window_position.x,
            cfg.window_position.y,
            init_width,
            init_height,
            &event_loop,
        )
    {
        win_builder = win_builder.with_position(PhysicalPosition::new(
            cfg.window_position.x,
            cfg.window_position.y,
        ));
    }
    if cfg.window_maximized {
        win_builder = win_builder.with_maximized(true);
    }
    if let Some(ico) = icon::tao_icon() {
        win_builder = win_builder.with_window_icon(Some(ico));
    }

    let window = match win_builder.build(&event_loop) {
        Ok(w) => w,
        Err(e) => {
            error!("Failed to build window: {}", e);
            MenuEvent::set_event_handler(None);
            TrayMenuEvent::set_event_handler(None);
            TrayIconEvent::set_event_handler::<fn(TrayIconEvent)>(None);
            GlobalHotKeyEvent::set_event_handler::<fn(GlobalHotKeyEvent)>(None);
            rt.block_on(plugin_mgr.shutdown());
            drop(_rt_guard);
            rt.shutdown_timeout(Duration::from_secs(2));
            return 1;
        }
    };

    #[cfg(windows)]
    apply_windows_dark_titlebar(&window);

    let menu_bar = AppMenuBar::build(&cfg);
    if !args.smoke_test {
        menu_bar.attach_to_window(&window);
        if cfg.options.hide_menu {
            menu_bar.set_visible(&window, false);
        } else if !cfg.window_maximized {
            window.set_inner_size(LogicalSize::new(init_width, init_height));
        }
    }

    let lang = Language::from_opt(cfg.options.language.as_deref());
    let mut tray: Option<AppTray> = if !args.smoke_test && cfg.options.tray {
        AppTray::create(lang)
    } else {
        None
    };
    if !args.smoke_test && tray.is_none() && !window.is_visible() {
        window.set_visible(true);
    }

    let mut shortcuts_bridge = GlobalShortcutsBridge::new();
    let shortcuts_cfg: ShortcutsConfig = cfg.plugin_config("shortcuts");
    let mut initial_shortcut_errors = Vec::new();
    if !args.smoke_test {
        initial_shortcut_errors = shortcuts_bridge.apply_config(&shortcuts_cfg);
    }

    let mut media_controls = if !args.smoke_test && cfg.is_plugin_enabled("taskbar-mediacontrol") {
        Some(OsMediaControls::new(raw_hwnd(&window), cmd_tx.clone()))
    } else {
        None
    };
    plugin_mgr.set_window_focused(start_visible);

    // WebView2 setup
    let themes = config_store.load_theme_css();
    info!(
        "Loaded {} startup theme(s): {:?}",
        themes.len(),
        themes.iter().map(|t| t.path.as_str()).collect::<Vec<_>>()
    );
    let init_script =
        frontend::build_initialization_script_with_options(&cfg, &themes, allow_local_and_about);

    let mut web_context = WebContext::new(Some(config_store.webview_data_dir()));
    let wv_visible = !args.smoke_test && (start_visible || tray.is_none());
    let mut wv_builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(&startup_url)
        .with_visible(wv_visible)
        .with_devtools(cfg!(any(debug_assertions, feature = "devtools")))
        .with_autoplay(true)
        .with_initialization_script(&init_script);

    if cfg.options.override_user_agent {
        wv_builder = wv_builder.with_user_agent(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        );
    }

    let proxy_raw = if cfg.is_plugin_enabled("auth-proxy-adapter") {
        let p: AuthProxyConfig = cfg.plugin_config("auth-proxy-adapter");
        if !p.proxy.is_empty() {
            Some(p.proxy)
        } else {
            Some(cfg.options.proxy.clone())
        }
    } else if !cfg.options.proxy.is_empty() {
        Some(cfg.options.proxy.clone())
    } else {
        None
    };
    let parsed_proxy = proxy_raw.as_deref().and_then(proxy::parse_wry_proxy);
    if let Some(wry_proxy) = parsed_proxy.clone() {
        wv_builder = wv_builder.with_proxy_config(wry_proxy);
    }

    #[cfg(windows)]
    {
        use wry::WebViewBuilderExtWindows;
        let mut browser_args = String::from(
            "--autoplay-policy=no-user-gesture-required \
             --disable-features=HardwareMediaKeyHandling,msWebOOUI,msPdfOOUI,SpareRendererForSitePerProcess,BackForwardCache,Prerender2,MediaRouter,Translate,OptimizationHints \
             --disable-background-networking \
             --disable-component-update \
             --disable-domain-reliability \
             --disable-breakpad \
             --renderer-process-limit=2 \
             --disk-cache-size=67108864 \
             --media-cache-size=33554432",
        );
        if cfg.options.disable_hardware_acceleration {
            browser_args.push_str(" --disable-gpu --disable-gpu-compositing");
        }
        wv_builder = wv_builder.with_additional_browser_args(browser_args);
    }

    let ipc_proxy = proxy.clone();
    wv_builder = wv_builder.with_ipc_handler(move |req| {
        if is_allowed_ipc_origin_fast(req.uri(), allow_local_and_about) {
            const MAX_IPC_BYTES: usize = 256 * 1024;
            if req.body().len() > MAX_IPC_BYTES {
                warn!(
                    "Dropped oversized IPC message ({} bytes) from {}",
                    req.body().len(),
                    req.uri()
                );
                return;
            }
            let _ = ipc_proxy.send_event(UserEvent::IpcRaw(req.body().clone()));
        } else {
            warn!("Blocked IPC message from untrusted origin: {}", req.uri());
        }
    });

    wv_builder = wv_builder.with_navigation_handler(move |nav_url| {
        if is_allowed_in_app_url(&nav_url, allow_local_and_about) {
            true
        } else {
            if is_safe_external_url(&nav_url) {
                std::thread::spawn(move || {
                    let _ = open::that(&nav_url);
                });
            }
            false
        }
    });

    let nw_proxy = proxy.clone();
    wv_builder = wv_builder.with_new_window_req_handler(move |nav_url, _features| {
        if is_ytm_url(&nav_url) {
            let _ = nw_proxy.send_event(UserEvent::Control(PlayerControlCommand::Navigate(nav_url)));
            NewWindowResponse::Deny
        } else if is_allowed_in_app_url(&nav_url, false) {
            NewWindowResponse::Allow
        } else {
            if is_safe_external_url(&nav_url) {
                std::thread::spawn(move || {
                    let _ = open::that(&nav_url);
                });
            }
            NewWindowResponse::Deny
        }
    });

    let webview = match wv_builder.build(&window) {
        Ok(wv) => wv,
        Err(e) => {
            error!("Failed to build WebView2: {}", e);
            shortcuts_bridge.unregister_all();
            if let Some(mut mc) = media_controls.take() {
                mc.detach();
            }
            drop(tray.take());
            drop(instance_guard.take());
            drop(menu_bar);
            drop(window);
            MenuEvent::set_event_handler(None);
            TrayMenuEvent::set_event_handler(None);
            TrayIconEvent::set_event_handler::<fn(TrayIconEvent)>(None);
            GlobalHotKeyEvent::set_event_handler::<fn(GlobalHotKeyEvent)>(None);
            rt.block_on(plugin_mgr.shutdown());
            drop(_rt_guard);
            rt.shutdown_timeout(Duration::from_secs(2));
            return 1;
        }
    };

    #[cfg(any(debug_assertions, feature = "devtools"))]
    if args.devtools {
        webview.open_devtools();
    }

    if args.smoke_test {
        let p = proxy.clone();
        let timeout = args.smoke_timeout_secs;
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(timeout)).await;
            let _ = p.send_event(UserEvent::SmokeTimeout);
        });
    }

    let mut api_bound_addr: Option<SocketAddr> = None;
    let mut api_bind_error: Option<String> = None;
    let mut mcp_bound_addr: Option<SocketAddr> = None;
    let mut mcp_bind_error: Option<String> = None;
    let mut mini_player_restore: Option<MiniPlayerRestore> = None;
    let mut smoke_triggered = false;
    let mut last_geometry_save: Option<std::time::Instant> = None;
    let mut geometry_dirty = false;
    let mut cleanup_done = false;
    let mut exit_code: i32 = 0;
    let mut pending_restart_exe: Option<std::path::PathBuf> = None;
    let mut diet = TrayDietState {
        is_window_hidden: !wv_visible,
        cached_theme_paths: cfg.options.themes.clone(),
        cached_themes: themes,
        ..Default::default()
    };
    if diet.is_window_hidden && !args.smoke_test {
        #[cfg(windows)]
        {
            use wry::{MemoryUsageLevel, WebViewExtWindows};
            let _ = webview.set_memory_usage_level(MemoryUsageLevel::Low);
        }
        schedule_suspend_if_idle(&mut diet, &proxy);
    }

    {
        #[allow(clippy::too_many_arguments)]
        fn run_cleanup(
            cleanup_done: &mut bool,
            save_geo: bool,
            window: &tao::window::Window,
            config_store: &ConfigStore,
            shortcuts_bridge: &mut GlobalShortcutsBridge,
            media_controls: &mut Option<OsMediaControls>,
            tray: &mut Option<AppTray>,
            instance_guard: &mut Option<single_instance::SingleInstanceGuard>,
        ) {
            if *cleanup_done {
                return;
            }
            *cleanup_done = true;
            if save_geo {
                save_window_geometry(window, config_store);
            }
            shortcuts_bridge.unregister_all();
            if let Some(mut mc) = media_controls.take() {
                mc.detach();
            }
            drop(tray.take());
            drop(instance_guard.take());
            MenuEvent::set_event_handler(None);
            TrayMenuEvent::set_event_handler(None);
            TrayIconEvent::set_event_handler::<fn(TrayIconEvent)>(None);
            GlobalHotKeyEvent::set_event_handler::<fn(GlobalHotKeyEvent)>(None);
        }

        event_loop.run_return(|event, elwt, control_flow| {
            *control_flow = ControlFlow::Wait;

            match event {
                Event::WindowEvent { event, .. } => match event {
                    WindowEvent::CloseRequested => {
                        let cur_cfg = config_store.get();
                        if cur_cfg.options.tray && tray.is_some() && !args.smoke_test {
                            if mini_player_restore.is_none() {
                                save_window_geometry(&window, &config_store);
                            }
                            geometry_dirty = false;
                            set_window_and_webview_visible(
                                &window,
                                &webview,
                                false,
                                &mut diet,
                                &proxy,
                            );
                            plugin_mgr.set_window_focused(false);
                        } else {
                            run_cleanup(
                                &mut cleanup_done,
                                !args.smoke_test && mini_player_restore.is_none(),
                                &window,
                                &config_store,
                                &mut shortcuts_bridge,
                                &mut media_controls,
                                &mut tray,
                                &mut instance_guard,
                            );
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                    WindowEvent::Focused(focused) => {
                        plugin_mgr.set_window_focused(focused);
                    }
                    WindowEvent::Resized(_)
                    | WindowEvent::Moved(_)
                    | WindowEvent::ScaleFactorChanged { .. }
                        if !args.smoke_test && mini_player_restore.is_none() =>
                    {
                        geometry_dirty = true;
                        if last_geometry_save
                            .is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
                        {
                            save_window_geometry(&window, &config_store);
                            last_geometry_save = Some(std::time::Instant::now());
                            geometry_dirty = false;
                        }
                    }
                    _ => {}
                },

                Event::UserEvent(user_ev) => match user_ev {
                    UserEvent::IpcRaw(raw) => match serde_json::from_str::<FrontendMessage>(&raw) {
                        Ok(msg) => {
                            let is_bridge_ready = matches!(msg, FrontendMessage::BridgeReady { .. });
                            handle_frontend_message(
                                msg,
                                &window,
                                &webview,
                                &config_store,
                                &state_tx,
                                &plugin_mgr,
                                &menu_bar,
                                &mut tray,
                                &mut shortcuts_bridge,
                                &mut media_controls,
                                &cmd_tx,
                                &proxy,
                                &mut diet,
                                &mut mini_player_restore,
                                elwt,
                                args.smoke_test,
                                &mut smoke_triggered,
                                api_bound_addr,
                                &mut exit_code,
                                control_flow,
                            );
                            if is_bridge_ready {
                                let mut status_patch = serde_json::Map::new();
                                if !initial_shortcut_errors.is_empty() {
                                    status_patch.insert(
                                        "shortcutErrors".to_string(),
                                        serde_json::json!(initial_shortcut_errors),
                                    );
                                }
                                if api_bound_addr.is_some() || api_bind_error.is_some() {
                                    status_patch.insert(
                                        "apiServer".to_string(),
                                        serde_json::json!({
                                            "boundAddr": api_bound_addr.map(|a| a.to_string()),
                                            "error": api_bind_error,
                                        }),
                                    );
                                }
                                if mcp_bound_addr.is_some() || mcp_bind_error.is_some() {
                                    status_patch.insert(
                                        "mcpServer".to_string(),
                                        serde_json::json!({
                                            "boundAddr": mcp_bound_addr.map(|a| a.to_string()),
                                            "error": mcp_bind_error,
                                        }),
                                    );
                                }
                                if !status_patch.is_empty() {
                                    push_runtime_status(
                                        &webview,
                                        &mut diet,
                                        &proxy,
                                        serde_json::Value::Object(status_patch),
                                    );
                                }
                            }
                        }
                        Err(e) => warn!("Malformed IPC message ({} bytes): {}", raw.len(), e),
                    },

                    UserEvent::Control(cmd) => match cmd {
                        PlayerControlCommand::PluginConfigChanged(plugin_id) => {
                            on_plugin_config_changed(
                                &plugin_id,
                                &window,
                                &webview,
                                &config_store,
                                &plugin_mgr,
                                &menu_bar,
                                &mut shortcuts_bridge,
                                &mut media_controls,
                                &cmd_tx,
                                &mut diet,
                                &proxy,
                                &mut mini_player_restore,
                                elwt,
                            );
                        }
                        PlayerControlCommand::BridgeRpc {
                            ref request_id, ..
                        } => {
                            if let Some(js) = cmd.to_js()
                                && !eval_script_resuming(&webview, &js, &mut diet, &proxy)
                            {
                                let hub = Arc::clone(&plugin_mgr.bridge_rpc);
                                let rid = request_id.clone();
                                tokio::spawn(async move {
                                    hub.resolve(
                                        &rid,
                                        false,
                                        serde_json::Value::Null,
                                        Some("WebView script evaluation failed".to_string()),
                                    )
                                    .await;
                                });
                            }
                        }
                        other => {
                            handle_control_cmd(other, &window, &webview, &config_store, &mut diet, &proxy);
                        }
                    },

                    UserEvent::BackendNotify(notif) => match notif {
                        BackendNotification::SponsorBlockSegments { video_id, segments } => {
                            let vid_js =
                                serde_json::to_string(&video_id).unwrap_or_else(|_| "\"\"".into());
                            let seg_js =
                                serde_json::to_string(&segments).unwrap_or_else(|_| "[]".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__) window.__PEAR_CONTROL__.onSponsorBlockSegments({vid_js}, {seg_js});"
                            );
                            eval_script_resuming(&webview, &js, &mut diet, &proxy);
                        }
                        BackendNotification::LyricsLoaded(res) => {
                            let res_js =
                                serde_json::to_string(&res).unwrap_or_else(|_| "null".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__) window.__PEAR_CONTROL__.onLyricsResult({res_js});"
                            );
                            eval_ui_script_if_awake(&webview, &js, &mut diet, &proxy);
                        }
                        BackendNotification::DownloadProgress {
                            video_id,
                            title,
                            percent,
                            status,
                        } => {
                            let vid_js =
                                serde_json::to_string(&video_id).unwrap_or_else(|_| "\"\"".into());
                            let title_js =
                                serde_json::to_string(&title).unwrap_or_else(|_| "\"\"".into());
                            let st_js =
                                serde_json::to_string(&status).unwrap_or_else(|_| "\"\"".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onDownloadProgress) window.__PEAR_CONTROL__.onDownloadProgress({vid_js}, {title_js}, {percent}, {st_js});"
                            );
                            eval_ui_script_if_awake(&webview, &js, &mut diet, &proxy);
                        }
                        BackendNotification::DownloadFinished {
                            video_id,
                            ok,
                            message,
                        } => {
                            let vid_js =
                                serde_json::to_string(&video_id).unwrap_or_else(|_| "\"\"".into());
                            let msg_js =
                                serde_json::to_string(&message).unwrap_or_else(|_| "\"\"".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__) {{ window.__PEAR_CONTROL__.onDownloadFinished({ok}, {msg_js}, {vid_js}); }}"
                            );
                            eval_script_resuming(&webview, &js, &mut diet, &proxy);
                        }
                        BackendNotification::ApiServerStatus { bound_addr, error } => {
                            api_bound_addr = bound_addr;
                            api_bind_error = error.clone();
                            let patch = serde_json::json!({
                                "apiServer": {
                                    "boundAddr": bound_addr.map(|a| a.to_string()),
                                    "error": error,
                                }
                            });
                            push_runtime_status(&webview, &mut diet, &proxy, patch);
                        }
                        BackendNotification::McpServerStatus { bound_addr, error } => {
                            mcp_bound_addr = bound_addr;
                            mcp_bind_error = error.clone();
                            let patch = serde_json::json!({
                                "mcpServer": {
                                    "boundAddr": bound_addr.map(|a| a.to_string()),
                                    "error": error,
                                }
                            });
                            push_runtime_status(&webview, &mut diet, &proxy, patch);
                        }
                        BackendNotification::ScrobbleStatus { ok, message } => {
                            let patch = serde_json::json!({
                                "lastScrobble": {
                                    "ok": ok,
                                    "message": message,
                                }
                            });
                            push_runtime_status(&webview, &mut diet, &proxy, patch);
                        }
                        BackendNotification::HistoryData { entries, total } => {
                            let payload = serde_json::json!({
                                "entries": entries,
                                "total": total,
                            });
                            let p_js =
                                serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onHistoryData) window.__PEAR_CONTROL__.onHistoryData({p_js});"
                            );
                            eval_ui_script_if_awake(&webview, &js, &mut diet, &proxy);
                        }
                        BackendNotification::Toast {
                            message,
                            duration_ms,
                        } => {
                            let msg_js =
                                serde_json::to_string(&message).unwrap_or_else(|_| "\"\"".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, {duration_ms});"
                            );
                            eval_ui_script_if_awake(&webview, &js, &mut diet, &proxy);
                        }
                        BackendNotification::UpdateStatus {
                            checking,
                            available,
                            error,
                            manual,
                        } => {
                            let payload = serde_json::json!({
                                "checking": checking,
                                "available": available,
                                "error": error,
                                "manual": manual,
                            });
                            let p_js =
                                serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onUpdateStatus) window.__PEAR_CONTROL__.onUpdateStatus({p_js});"
                            );
                            eval_ui_script_if_awake(&webview, &js, &mut diet, &proxy);
                        }
                        BackendNotification::RestartForUpdate(exe_path) => {
                            // Spawn the updated binary only after WebView2, ports, and history flush finish.
                            pending_restart_exe = Some(exe_path);
                            run_cleanup(
                                &mut cleanup_done,
                                !args.smoke_test && mini_player_restore.is_none(),
                                &window,
                                &config_store,
                                &mut shortcuts_bridge,
                                &mut media_controls,
                                &mut tray,
                                &mut instance_guard,
                            );
                            *control_flow = ControlFlow::Exit;
                        }
                    },

                    UserEvent::Menu(menu_id) => {
                        if let Some(action) = menu_bar.actions.get(&menu_id).cloned() {
                            if matches!(action, MenuAction::Quit) {
                                run_cleanup(
                                    &mut cleanup_done,
                                    !args.smoke_test && mini_player_restore.is_none(),
                                    &window,
                                    &config_store,
                                    &mut shortcuts_bridge,
                                    &mut media_controls,
                                    &mut tray,
                                    &mut instance_guard,
                                );
                                *control_flow = ControlFlow::Exit;
                            } else {
                                handle_menu_action(
                                    action,
                                    &window,
                                    &webview,
                                    &config_store,
                                    &plugin_mgr,
                                    &menu_bar,
                                    &mut tray,
                                    &mut shortcuts_bridge,
                                    &mut media_controls,
                                    &cmd_tx,
                                    &mut diet,
                                    &proxy,
                                    &mut mini_player_restore,
                                    elwt,
                                );
                            }
                        }
                    }

                    UserEvent::TrayMenu(menu_id) => {
                        if let Some(t) = tray.as_ref()
                            && let Some(&action) = t.actions.get(&menu_id)
                        {
                            match action {
                                TrayAction::PlayPause => {
                                    handle_control_cmd(
                                        PlayerControlCommand::TogglePlay,
                                        &window,
                                        &webview,
                                        &config_store,
                                        &mut diet,
                                        &proxy,
                                    );
                                }
                                TrayAction::Previous => {
                                    handle_control_cmd(
                                        PlayerControlCommand::Previous,
                                        &window,
                                        &webview,
                                        &config_store,
                                        &mut diet,
                                        &proxy,
                                    );
                                }
                                TrayAction::Next => {
                                    handle_control_cmd(
                                        PlayerControlCommand::Next,
                                        &window,
                                        &webview,
                                        &config_store,
                                        &mut diet,
                                        &proxy,
                                    );
                                }
                                TrayAction::Like => {
                                    handle_control_cmd(
                                        PlayerControlCommand::Like,
                                        &window,
                                        &webview,
                                        &config_store,
                                        &mut diet,
                                        &proxy,
                                    );
                                }
                                TrayAction::Dislike => {
                                    handle_control_cmd(
                                        PlayerControlCommand::Dislike,
                                        &window,
                                        &webview,
                                        &config_store,
                                        &mut diet,
                                        &proxy,
                                    );
                                }
                                TrayAction::ShowHide => {
                                    let show = !(window.is_visible() && !window.is_minimized());
                                    if !show {
                                        if mini_player_restore.is_none() {
                                            save_window_geometry(&window, &config_store);
                                        }
                                        geometry_dirty = false;
                                    }
                                    set_window_and_webview_visible(
                                        &window,
                                        &webview,
                                        show,
                                        &mut diet,
                                        &proxy,
                                    );
                                }
                                TrayAction::Settings => {
                                    set_window_and_webview_visible(
                                        &window,
                                        &webview,
                                        true,
                                        &mut diet,
                                        &proxy,
                                    );
                                    handle_control_cmd(
                                        PlayerControlCommand::OpenSettings,
                                        &window,
                                        &webview,
                                        &config_store,
                                        &mut diet,
                                        &proxy,
                                    );
                                }
                                TrayAction::Quit => {
                                    run_cleanup(
                                        &mut cleanup_done,
                                        !args.smoke_test && mini_player_restore.is_none(),
                                        &window,
                                        &config_store,
                                        &mut shortcuts_bridge,
                                        &mut media_controls,
                                        &mut tray,
                                        &mut instance_guard,
                                    );
                                    *control_flow = ControlFlow::Exit;
                                }
                            }
                        }
                    }

                    UserEvent::TrayClick => {
                        let cur_cfg = config_store.get();
                        if cur_cfg.options.tray_click_play_pause {
                            handle_control_cmd(
                                PlayerControlCommand::TogglePlay,
                                &window,
                                &webview,
                                &config_store,
                                &mut diet,
                                &proxy,
                            );
                        } else {
                            let show = !(window.is_visible() && !window.is_minimized());
                            if !show {
                                if mini_player_restore.is_none() {
                                    save_window_geometry(&window, &config_store);
                                }
                                geometry_dirty = false;
                            }
                            set_window_and_webview_visible(
                                &window,
                                &webview,
                                show,
                                &mut diet,
                                &proxy,
                            );
                        }
                    }

                    UserEvent::HotKey(hk_ev) => {
                        if let Some(cmd) = shortcuts_bridge.command_for_event(&hk_ev) {
                            handle_control_cmd(cmd, &window, &webview, &config_store, &mut diet, &proxy);
                        }
                    }

                    UserEvent::ExternalWake(url_opt) => {
                        set_window_and_webview_visible(
                            &window,
                            &webview,
                            true,
                            &mut diet,
                            &proxy,
                        );
                        if let Some(raw_url) = url_opt {
                            let normalized = crate::config::normalize_ytm_url(&raw_url);
                            if is_ytm_url(&normalized) {
                                handle_control_cmd(
                                    PlayerControlCommand::Navigate(normalized),
                                    &window,
                                    &webview,
                                    &config_store,
                                    &mut diet,
                                    &proxy,
                                );
                            }
                        }
                    }

                    UserEvent::TrySuspendIfIdle(generation) => {
                        if generation == diet.suspend_generation
                            && diet.is_window_hidden
                            && !diet.is_playing
                            && diet.suspend_state == WebViewSuspendState::Active
                        {
                            try_suspend_webview(&webview, &mut diet, generation, &proxy);
                        }
                    }

                    UserEvent::SuspendCompleted { generation, succeeded } => {
                        if diet.suspend_state == WebViewSuspendState::Suspending(generation) {
                            if succeeded {
                                diet.suspend_state = WebViewSuspendState::Suspended;
                                if !diet.is_window_hidden
                                    || diet.is_playing
                                    || generation != diet.suspend_generation
                                {
                                    resume_webview_if_suspended(&webview, &mut diet);
                                }
                            } else {
                                diet.suspend_state = WebViewSuspendState::Active;
                            }
                        } else if succeeded {
                            // Even if another suspend call is in flight or state returned to Active,
                            // never drop a succeeded=true completion or WebView2 stays frozen.
                            diet.suspend_state = WebViewSuspendState::Suspended;
                            if !diet.is_window_hidden
                                || diet.is_playing
                                || generation != diet.suspend_generation
                            {
                                resume_webview_if_suspended(&webview, &mut diet);
                            }
                        }
                    }

                    UserEvent::DownloadFolderPicked(dir_opt) => {
                        if config_store.read_with(|c| c.options.always_on_top) {
                            window.set_always_on_top(true);
                        }
                        if let Some(dir) = dir_opt {
                            let path_str = dir.to_string_lossy().into_owned();
                            if crate::security::is_safe_local_dir_path(&path_str) {
                                config_store.update(|c| {
                                    c.merge_plugin_patch(
                                        "downloader",
                                        &serde_json::json!({ "downloadFolder": path_str }),
                                    );
                                });
                                sync_frontend_config(&webview, &config_store, &mut diet, &proxy);
                            }
                        }
                    }

                    UserEvent::ThemeFilePicked(path_opt) => {
                        if config_store.read_with(|c| c.options.always_on_top) {
                            window.set_always_on_top(true);
                        }
                        if let Some(path) = path_opt {
                            let p = path.to_string_lossy().into_owned();
                            let is_css = path
                                .extension()
                                .and_then(|e| e.to_str())
                                .is_some_and(|e| e.eq_ignore_ascii_case("css"));
                            if is_css && !crate::security::is_unc_or_traversal_path(&p) {
                                config_store.update(|c| {
                                    if !c.options.themes.contains(&p) {
                                        c.options.themes.push(p);
                                    }
                                });
                                diet.invalidate_themes_cache();
                                sync_frontend_config(&webview, &config_store, &mut diet, &proxy);
                            }
                        }
                    }

                    UserEvent::HistoryExportDone(res) => {
                        if config_store.read_with(|c| c.options.always_on_top) {
                            window.set_always_on_top(true);
                        }
                        let lang = config_store.read_with(|c| Language::from_opt(c.options.language.as_deref()));
                        match res {
                            Ok(Some(path_str)) => {
                                let msg = format!("{}: {path_str}", crate::i18n::tr(lang, "toast.history_exported"));
                                let msg_js = serde_json::to_string(&msg).unwrap_or_else(|_| "\"\"".into());
                                let js = format!(
                                    "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, 3000);"
                                );
                                eval_ui_script_if_awake(&webview, &js, &mut diet, &proxy);
                            }
                            Ok(None) => {}
                            Err(e) => {
                                let msg = format!("{}: {e}", crate::i18n::tr(lang, "toast.history_export_failed"));
                                let msg_js = serde_json::to_string(&msg).unwrap_or_else(|_| "\"\"".into());
                                let js = format!(
                                    "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, 3500);"
                                );
                                eval_ui_script_if_awake(&webview, &js, &mut diet, &proxy);
                            }
                        }
                    }

                    UserEvent::TrimTrayMemory(generation) => {
                        if generation == diet.trim_generation
                            && diet.is_window_hidden
                            && !diet.is_webview_suspended()
                        {
                            let due = diet.last_trim_at.is_none_or(|t| {
                                t.elapsed() >= Duration::from_secs(PERIODIC_TRIM_INTERVAL_SECS)
                            });
                            if due {
                                diet.last_trim_at = Some(std::time::Instant::now());
                                #[cfg(windows)]
                                {
                                    let pids = collect_webview_pids(&webview);
                                    tokio::task::spawn_blocking(move || {
                                        trim_process_working_sets(pids);
                                    });
                                }
                            }
                            if diet.is_playing {
                                schedule_tray_trim(&mut diet, &proxy, PERIODIC_TRIM_INTERVAL_SECS);
                            }
                        }
                    }

                    UserEvent::SyncMediaControls(snap) => {
                        let enabled = config_store.read_with(|c| c.is_plugin_enabled("taskbar-mediacontrol"));
                        if let Some(mc) = media_controls.as_mut() {
                            if enabled {
                                if let Some(song) = &snap.current_song {
                                    mc.update_song(song);
                                }
                                mc.update_playback(snap.is_playing, snap.elapsed_seconds);
                                diet.last_smtc_pos = Some(snap.elapsed_seconds);
                            } else {
                                mc.set_stopped();
                            }
                        }
                    }

                    UserEvent::SmokeRunCheck => {
                        if let Some(js) = PlayerControlCommand::RunSmokeCheck.to_js() {
                            eval_script_resuming(&webview, &js, &mut diet, &proxy);
                        }
                    }

                    UserEvent::SmokeTimeout => {
                        eprintln!(
                            "SMOKE_TEST_FAIL: timed out after {}s",
                            args.smoke_timeout_secs
                        );
                        exit_code = 1;
                        run_cleanup(
                            &mut cleanup_done,
                            false,
                            &window,
                            &config_store,
                            &mut shortcuts_bridge,
                            &mut media_controls,
                            &mut tray,
                            &mut instance_guard,
                        );
                        *control_flow = ControlFlow::Exit;
                    }
                },

                Event::MainEventsCleared if geometry_dirty && mini_player_restore.is_none() => {
                    let due_now = last_geometry_save
                        .is_none_or(|t| t.elapsed() >= Duration::from_millis(500));
                    if due_now {
                        save_window_geometry(&window, &config_store);
                        last_geometry_save = Some(std::time::Instant::now());
                        geometry_dirty = false;
                    } else if let Some(last) = last_geometry_save {
                        *control_flow =
                            ControlFlow::WaitUntil(last + Duration::from_millis(500));
                    }
                }

                Event::LoopDestroyed => {
                    run_cleanup(
                        &mut cleanup_done,
                        !args.smoke_test && mini_player_restore.is_none(),
                        &window,
                        &config_store,
                        &mut shortcuts_bridge,
                        &mut media_controls,
                        &mut tray,
                        &mut instance_guard,
                    );
                }

                _ => {}
            }
        });

        run_cleanup(
            &mut cleanup_done,
            !args.smoke_test && mini_player_restore.is_none(),
            &window,
            &config_store,
            &mut shortcuts_bridge,
            &mut media_controls,
            &mut tray,
            &mut instance_guard,
        );
    }

    drop(webview);
    drop(menu_bar);
    drop(window);
    rt.block_on(plugin_mgr.shutdown());
    drop(_rt_guard);
    rt.shutdown_timeout(Duration::from_secs(2));
    if let Some(exe_path) = pending_restart_exe
        && let Err(e) = std::process::Command::new(&exe_path).spawn()
    {
        error!("Failed to relaunch updated executable {:?}: {}", exe_path, e);
        return 1;
    }
    exit_code
}

#[allow(clippy::too_many_arguments)]
fn handle_frontend_message(
    msg: FrontendMessage,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    state_tx: &mpsc::Sender<PlayerStateUpdateMsg>,
    plugin_mgr: &Arc<PluginRuntimeManager>,
    menu_bar: &AppMenuBar,
    tray: &mut Option<AppTray>,
    shortcuts_bridge: &mut GlobalShortcutsBridge,
    media_controls: &mut Option<OsMediaControls>,
    cmd_tx: &mpsc::Sender<PlayerControlCommand>,
    proxy: &EventLoopProxy<UserEvent>,
    diet: &mut TrayDietState,
    mini_player_restore: &mut Option<MiniPlayerRestore>,
    elwt: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
    smoke_test: bool,
    smoke_triggered: &mut bool,
    api_bound_addr: Option<SocketAddr>,
    exit_code: &mut i32,
    control_flow: &mut ControlFlow,
) {
    match msg {
        FrontendMessage::BridgeReady { url, plugins_loaded } => {
            info!("Frontend bridge ready at {} ({} plugins)", url, plugins_loaded);
            if !smoke_test {
                if is_ytm_url(&url) {
                    config_store.update(|c| c.url = url.clone());
                }
                sync_frontend_config(webview, config_store, diet, proxy);
            }
            if smoke_test && !*smoke_triggered {
                *smoke_triggered = true;
                let p = proxy.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(450)).await;
                    let _ = p.send_event(UserEvent::SmokeRunCheck);
                });
            }
        }
        FrontendMessage::UrlChanged { url } => {
            if !smoke_test && is_ytm_url(&url) {
                let needs_update = config_store.read_with(|c| c.options.resume_on_start && c.url != url);
                if needs_update {
                    config_store.update(|c| {
                        if c.options.resume_on_start {
                            c.url = url;
                        }
                    });
                }
            }
        }
        FrontendMessage::SongInfoUpdate { song } => {
            let clean_title = crate::song_info::cleanup_name(&song.title);
            if let Some(is_paused) = song.is_paused {
                diet.is_playing = !is_paused;
                if diet.is_playing {
                    diet.suspend_generation = diet.suspend_generation.wrapping_add(1);
                    resume_webview_if_suspended(webview, diet);
                } else if diet.is_window_hidden && !smoke_test {
                    schedule_suspend_if_idle(diet, proxy);
                }
            }
            if config_store.read_with(|c| c.is_plugin_enabled("taskbar-mediacontrol"))
                && let Some(mc) = media_controls.as_mut()
            {
                mc.update_song(&song);
                mc.update_playback(!song.is_paused.unwrap_or(false), song.elapsed_seconds);
                diet.last_smtc_pos = Some(song.elapsed_seconds);
            }
            let title_base = config_store.read_with(base_window_title);
            if !clean_title.is_empty() {
                window.set_title(&format!("{clean_title} — {title_base}"));
            }
            if state_tx.try_send(PlayerStateUpdateMsg::Song(Box::new(song))).is_err() {
                warn!("Dropped Song state update (channel full/closed)");
            }
        }
        FrontendMessage::TimeUpdate { elapsed } => {
            if elapsed.is_finite() {
                let jumped = diet.last_smtc_pos.is_some_and(|p| (elapsed - p).abs() > 3.0);
                diet.last_smtc_pos = Some(elapsed);
                if jumped
                    && config_store.read_with(|c| c.is_plugin_enabled("taskbar-mediacontrol"))
                    && let Some(mc) = media_controls.as_mut()
                {
                    mc.update_playback(diet.is_playing, elapsed);
                }
            }
            let _ = state_tx.try_send(PlayerStateUpdateMsg::Position(elapsed));
        }
        FrontendMessage::PlaybackStateUpdate { is_playing, elapsed } => {
            diet.is_playing = is_playing;
            if is_playing {
                diet.suspend_generation = diet.suspend_generation.wrapping_add(1);
                resume_webview_if_suspended(webview, diet);
                if diet.is_window_hidden && !smoke_test {
                    schedule_tray_trim(diet, proxy, INITIAL_TRIM_DELAY_SECS);
                }
            } else if diet.is_window_hidden && !smoke_test {
                schedule_suspend_if_idle(diet, proxy);
            }
            if let Some(pos) = elapsed
                && pos.is_finite()
            {
                diet.last_smtc_pos = Some(pos);
            }
            if config_store.read_with(|c| c.is_plugin_enabled("taskbar-mediacontrol"))
                && let Some(mc) = media_controls.as_mut()
            {
                mc.update_playback(is_playing, elapsed.unwrap_or(0.0));
            }
            if state_tx
                .try_send(PlayerStateUpdateMsg::Playback {
                    is_playing,
                    elapsed,
                })
                .is_err()
            {
                warn!("Dropped Playback state update (channel full/closed)");
            }
        }
        FrontendMessage::VolumeUpdate { volume } => {
            if state_tx.try_send(PlayerStateUpdateMsg::Volume(volume)).is_err() {
                warn!("Dropped Volume state update (channel full/closed)");
            }
        }
        FrontendMessage::QueueUpdate { items } => {
            if state_tx.try_send(PlayerStateUpdateMsg::Queue(items)).is_err() {
                warn!("Dropped Queue state update (channel full/closed)");
            }
        }
        FrontendMessage::LikeStateUpdate { state } => {
            if state_tx.try_send(PlayerStateUpdateMsg::LikeState(state)).is_err() {
                warn!("Dropped LikeState state update (channel full/closed)");
            }
        }
        FrontendMessage::RepeatModeUpdate { mode } => {
            if state_tx.try_send(PlayerStateUpdateMsg::Repeat(mode)).is_err() {
                warn!("Dropped RepeatMode state update (channel full/closed)");
            }
        }
        FrontendMessage::ShuffleUpdate { shuffle } => {
            if state_tx.try_send(PlayerStateUpdateMsg::Shuffle(shuffle)).is_err() {
                warn!("Dropped Shuffle state update (channel full/closed)");
            }
        }
        FrontendMessage::SetAppOption { key, value } => {
            if key == "proxy"
                && let Some(incoming) = value.as_str()
            {
                let cur_proxy = config_store.read_with(|c| c.options.proxy.clone());
                let (redacted_cur, had_auth) = crate::security::redact_proxy_url(&cur_proxy);
                if had_auth && incoming.trim() == redacted_cur.trim() {
                    return;
                }
            }
            if config_store.set_option_value(&key, &value) {
                apply_runtime_options(
                    &key,
                    window,
                    webview,
                    config_store,
                    menu_bar,
                    tray,
                    diet,
                    proxy,
                );
            }
        }
        FrontendMessage::SetPluginEnabled { plugin_id, enabled } => {
            if crate::plugins::registry::find_plugin(&plugin_id).is_none() {
                warn!("Rejected SetPluginEnabled for unknown plugin_id: {}", plugin_id);
                return;
            }
            config_store.update(|c| c.set_plugin_enabled(&plugin_id, enabled));
            on_plugin_config_changed(
                &plugin_id,
                window,
                webview,
                config_store,
                plugin_mgr,
                menu_bar,
                shortcuts_bridge,
                media_controls,
                cmd_tx,
                diet,
                proxy,
                mini_player_restore,
                elwt,
            );
        }
        FrontendMessage::UpdatePluginConfig { plugin_id, patch } => {
            if crate::plugins::registry::find_plugin(&plugin_id).is_none() {
                warn!("Rejected UpdatePluginConfig for unknown plugin_id: {}", plugin_id);
                return;
            }
            let Some(safe_patch) = sanitize_plugin_config_patch(&plugin_id, &patch, config_store) else {
                warn!("Rejected unsafe UpdatePluginConfig patch for plugin_id: {}", plugin_id);
                sync_frontend_config_force(webview, config_store, diet, proxy);
                let lang = config_store.read_with(|c| Language::from_opt(c.options.language.as_deref()));
                let msg = if lang == Language::Ru {
                    "Изменение отклонено политикой безопасности"
                } else {
                    "Setting change rejected by security policy"
                };
                let msg_js = serde_json::json!(msg);
                let js = format!(
                    "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, 2800);"
                );
                let _ = eval_script_resuming(webview, &js, diet, proxy);
                return;
            };
            config_store.update(|c| c.merge_plugin_patch(&plugin_id, &safe_patch));
            on_plugin_config_changed(
                &plugin_id,
                window,
                webview,
                config_store,
                plugin_mgr,
                menu_bar,
                shortcuts_bridge,
                media_controls,
                cmd_tx,
                diet,
                proxy,
                mini_player_restore,
                elwt,
            );
        }
        FrontendMessage::AddThemeFile => {
            let lang = config_store.read_with(|c| Language::from_opt(c.options.language.as_deref()));
            if !spawn_file_dialog(
                window,
                config_store,
                proxy,
                || {
                    rfd::FileDialog::new()
                        .add_filter("CSS Theme", &["css"])
                        .pick_file()
                },
                UserEvent::ThemeFilePicked,
            ) {
                let msg_js = serde_json::json!(crate::i18n::tr(lang, "toast.dialog_busy"));
                let js = format!(
                    "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, 2400);"
                );
                let _ = eval_script_resuming(webview, &js, diet, proxy);
            }
        }
        FrontendMessage::RemoveThemeFile { path } => {
            config_store.update(|c| c.options.themes.retain(|t| t != &path));
            diet.invalidate_themes_cache();
            sync_frontend_config(webview, config_store, diet, proxy);
        }
        FrontendMessage::SetBuiltinTheme { id } => {
            let valid_id = id.and_then(|raw| {
                let trimmed = raw.trim().to_string();
                if crate::themes::find_builtin(&trimmed).is_some() {
                    Some(trimmed)
                } else {
                    None
                }
            });
            config_store.update(|c| {
                c.options.themes.retain(|t| !t.starts_with("builtin:"));
                if let Some(tid) = valid_id {
                    c.options.themes.insert(0, format!("builtin:{tid}"));
                }
            });
            diet.invalidate_themes_cache();
            sync_frontend_config(webview, config_store, diet, proxy);
        }
        FrontendMessage::OpenExternal { url } => {
            if is_safe_external_url(&url) {
                std::thread::spawn(move || {
                    let _ = open::that(&url);
                });
            } else {
                warn!("Blocked unsafe OpenExternal URL: {}", url);
            }
        }
        FrontendMessage::SponsorBlockLookup { video_id } => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.lookup_sponsorblock(video_id).await;
            });
        }
        FrontendMessage::LyricsLookup {
            title,
            artist,
            album,
            duration,
            video_id,
            source_override,
        } => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.lookup_lyrics(video_id, title, artist, album, duration, source_override)
                    .await;
            });
        }
        FrontendMessage::DownloadSong {
            video_id,
            title,
            artist,
        } => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.download_song(video_id, title, artist).await;
            });
        }
        FrontendMessage::PickDownloadFolder => {
            let lang = config_store.read_with(|c| Language::from_opt(c.options.language.as_deref()));
            if !spawn_file_dialog(
                window,
                config_store,
                proxy,
                || rfd::FileDialog::new().pick_folder(),
                UserEvent::DownloadFolderPicked,
            ) {
                let msg_js = serde_json::json!(crate::i18n::tr(lang, "toast.dialog_busy"));
                let js = format!(
                    "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, 2400);"
                );
                let _ = eval_script_resuming(webview, &js, diet, proxy);
            }
        }
        FrontendMessage::CancelDownload { video_id } => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.cancel_download(&video_id).await;
            });
        }
        FrontendMessage::LastFmStartAuth => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.start_lastfm_auth().await;
            });
        }
        FrontendMessage::LastFmFinishAuth => {
            let mgr = Arc::clone(plugin_mgr);
            let p = proxy.clone();
            tokio::spawn(async move {
                if mgr.finish_lastfm_auth().await {
                    let _ = p.send_event(UserEvent::Control(PlayerControlCommand::SyncConfig));
                }
            });
        }
        FrontendMessage::CopyApiToken { client_id } => {
            let lang = config_store.read_with(|c| Language::from_opt(c.options.language.as_deref()));
            let cid = client_id
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "pear-ui-client".to_string());
            let msg_js = match crate::plugins::api_server::register_client_and_issue_token(config_store, &cid) {
                Ok(token) => match copy_to_clipboard(window, &token) {
                    Ok(()) => serde_json::json!(crate::i18n::tr(lang, "toast.api_token_copied")),
                    Err(e) => serde_json::json!(format!("{}: {e}", crate::i18n::tr(lang, "toast.clipboard_failed"))),
                },
                Err(axum::http::StatusCode::TOO_MANY_REQUESTS) => {
                    serde_json::json!(crate::i18n::tr(lang, "toast.api_client_limit"))
                }
                Err(axum::http::StatusCode::SERVICE_UNAVAILABLE) => {
                    serde_json::json!(if lang == Language::Ru {
                        "Не удалось расшифровать секрет API (DPAPI)"
                    } else {
                        "API secret could not be decrypted (DPAPI)"
                    })
                }
                Err(e) => serde_json::json!(format!("API token error: {e}")),
            };
            sync_frontend_config(webview, config_store, diet, proxy);
            let js = format!(
                "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, 2800);"
            );
            let _ = eval_script_resuming(webview, &js, diet, proxy);
        }
        FrontendMessage::RevokeApiClient { client_id } => {
            config_store.update(|cfg| {
                let mut api_cfg: crate::plugins::api_server::ApiServerConfig =
                    cfg.plugin_config("api-server");
                api_cfg.authorized_clients.retain(|c| c != &client_id);
                cfg.set_plugin_config("api-server", &api_cfg);
            });
            sync_frontend_config(webview, config_store, diet, proxy);
        }
        FrontendMessage::ClearApiClients => {
            config_store.update(|cfg| {
                let mut api_cfg: crate::plugins::api_server::ApiServerConfig =
                    cfg.plugin_config("api-server");
                api_cfg.authorized_clients.clear();
                cfg.set_plugin_config("api-server", &api_cfg);
            });
            sync_frontend_config(webview, config_store, diet, proxy);
        }
        FrontendMessage::CopyMcpToken => {
            let lang = config_store.read_with(|c| Language::from_opt(c.options.language.as_deref()));
            let secret = crate::plugins::mcp_server::ensure_mcp_secret(config_store);
            let msg_js = if secret.trim().is_empty() {
                serde_json::json!(if lang == Language::Ru {
                    "Не удалось расшифровать секрет MCP (DPAPI)"
                } else {
                    "MCP secret could not be decrypted (DPAPI)"
                })
            } else {
                let token = crate::plugins::mcp_server::issue_mcp_token(&secret);
                match copy_to_clipboard(window, &token) {
                    Ok(()) => serde_json::json!(crate::i18n::tr(lang, "toast.mcp_token_copied")),
                    Err(e) => serde_json::json!(format!("{}: {e}", crate::i18n::tr(lang, "toast.clipboard_failed"))),
                }
            };
            sync_frontend_config(webview, config_store, diet, proxy);
            let js = format!(
                "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, 2600);"
            );
            let _ = eval_script_resuming(webview, &js, diet, proxy);
        }
        FrontendMessage::CopyMcpConfig => {
            let lang = config_store.read_with(|c| Language::from_opt(c.options.language.as_deref()));
            let secret = crate::plugins::mcp_server::ensure_mcp_secret(config_store);
            let mcp_cfg: crate::plugins::mcp_server::McpServerConfig =
                config_store.plugin_config("mcp-server");
            let needs_auth = mcp_cfg.auth_required
                || !crate::plugins::mcp_server::is_loopback_host(&mcp_cfg.hostname);
            let msg_js = if needs_auth && secret.trim().is_empty() {
                serde_json::json!(if lang == Language::Ru {
                    "Не удалось расшифровать секрет MCP (DPAPI)"
                } else {
                    "MCP secret could not be decrypted (DPAPI)"
                })
            } else {
                let tok_opt = if needs_auth {
                    Some(crate::plugins::mcp_server::issue_mcp_token(&secret))
                } else {
                    None
                };
                let exe_str = std::env::current_exe()
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned());
                let snippet = crate::plugins::mcp_server::build_client_config_snippet(
                    &mcp_cfg,
                    tok_opt.as_deref(),
                    exe_str.as_deref(),
                );
                let pretty = serde_json::to_string_pretty(&snippet).unwrap_or_else(|_| "{}".into());
                match copy_to_clipboard(window, &pretty) {
                    Ok(()) => serde_json::json!(crate::i18n::tr(lang, "toast.mcp_config_copied")),
                    Err(e) => serde_json::json!(format!("{}: {e}", crate::i18n::tr(lang, "toast.clipboard_failed"))),
                }
            };
            sync_frontend_config(webview, config_store, diet, proxy);
            let js = format!(
                "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, 2800);"
            );
            let _ = eval_script_resuming(webview, &js, diet, proxy);
        }
        FrontendMessage::BridgeRpcResponse {
            request_id,
            ok,
            result,
            error,
        } => {
            let hub = Arc::clone(&plugin_mgr.bridge_rpc);
            tokio::spawn(async move {
                hub.resolve(&request_id, ok, result, error).await;
            });
        }
        FrontendMessage::CopyText { text } => {
            let safe: String = text.chars().take(65_536).collect();
            let _ = copy_to_clipboard(window, &safe);
        }
        FrontendMessage::SetMiniPlayer { enabled } => {
            apply_mini_player_mode(
                enabled,
                window,
                webview,
                config_store,
                menu_bar,
                diet,
                proxy,
                mini_player_restore,
                elwt,
            );
        }
        FrontendMessage::SetPipMode { enabled } => {
            apply_pip_mode(
                enabled,
                window,
                webview,
                config_store,
                menu_bar,
                diet,
                proxy,
                mini_player_restore,
                elwt,
            );
        }
        FrontendMessage::DragWindow => {
            let _ = window.drag_window();
        }
        FrontendMessage::DragResizeWindow { direction } => {
            if let Some(dir) = parse_resize_direction(&direction) {
                let _ = window.drag_resize_window(dir);
            }
        }
        FrontendMessage::RequestHistory { query, limit } => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.query_history(query, limit).await;
            });
        }
        FrontendMessage::ExportHistory { format } => {
            let mgr = Arc::clone(plugin_mgr);
            let p = proxy.clone();
            let lang = config_store.read_with(|c| Language::from_opt(c.options.language.as_deref()));
            if FILE_DIALOG_OPEN
                .compare_exchange(false, true, std::sync::atomic::Ordering::AcqRel, std::sync::atomic::Ordering::Acquire)
                .is_err()
            {
                let msg_js = serde_json::json!(crate::i18n::tr(lang, "toast.dialog_busy"));
                let js = format!(
                    "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, 2400);"
                );
                let _ = eval_script_resuming(webview, &js, diet, proxy);
                return;
            }
            if config_store.read_with(|c| c.options.always_on_top) {
                window.set_always_on_top(false);
            }
            struct FileDialogGuard {
                released: bool,
                proxy: EventLoopProxy<UserEvent>,
            }
            impl FileDialogGuard {
                fn release(&mut self) {
                    self.released = true;
                }
            }
            impl Drop for FileDialogGuard {
                fn drop(&mut self) {
                    if !self.released {
                        FILE_DIALOG_OPEN.store(false, std::sync::atomic::Ordering::Release);
                        let _ = self.proxy.send_event(UserEvent::HistoryExportDone(Ok(None)));
                    }
                }
            }
            let mut guard = FileDialogGuard {
                released: false,
                proxy: p.clone(),
            };
            tokio::spawn(async move {
                let (ext, content) = mgr.export_history_content(&format).await;
                let default_name = format!("ripepear-history.{ext}");
                let spawn_res = std::thread::Builder::new()
                    .name("pear-export-dialog".to_string())
                    .spawn(move || {
                        let res = if let Some(path) = rfd::FileDialog::new()
                            .set_file_name(&default_name)
                            .add_filter(ext.to_ascii_uppercase(), &[ext])
                            .save_file()
                        {
                            std::fs::write(&path, content)
                                .map(|_| Some(path.display().to_string()))
                                .map_err(|e| format!("Failed to save export: {e}"))
                        } else {
                            Ok(None)
                        };
                        FILE_DIALOG_OPEN.store(false, std::sync::atomic::Ordering::Release);
                        let _ = p.send_event(UserEvent::HistoryExportDone(res));
                    });
                if spawn_res.is_ok() {
                    guard.release();
                } else if let Err(e) = spawn_res {
                    warn!("Failed to spawn history export dialog thread: {}", e);
                }
            });
        }
        FrontendMessage::ClearHistory => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.clear_history().await;
            });
        }
        FrontendMessage::CheckForUpdates => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.check_for_updates(true).await;
            });
        }
        FrontendMessage::InstallUpdate { .. } => {
            // Never trust an IPC-supplied download URL; install only the backend-cached verified release.
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.install_cached_update().await;
            });
        }
        FrontendMessage::SmokeTestReport { passed, details } => {
            if !smoke_test {
                warn!("Ignored SmokeTestReport IPC outside --smoke-test mode");
                return;
            }
            let report = serde_json::json!({
                "passed": passed,
                "apiServerAddr": api_bound_addr.map(|a| a.to_string()),
                "details": details,
            });
            let report_path = config_store.config_dir().join("smoke-report.json");
            if let Ok(pretty) = serde_json::to_string_pretty(&report) {
                let _ = std::fs::write(&report_path, pretty);
            }
            println!("SMOKE_TEST_REPORT={}", report);
            if passed {
                *control_flow = ControlFlow::Exit;
            } else {
                *exit_code = 1;
                *control_flow = ControlFlow::Exit;
            }
        }
    }
}

fn sanitize_plugin_config_patch(
    plugin_id: &str,
    patch: &serde_json::Value,
    config_store: &ConfigStore,
) -> Option<serde_json::Value> {
    let mut clean = patch.clone();
    let obj = clean.as_object_mut()?;
    match plugin_id {
        "api-server" | "mcp-server" => {
            obj.remove("secret");
            obj.remove("authorizedClients");
            // Never allow WebView IPC (reachable from page JS) to expose servers on LAN or disable auth.
            obj.remove("authStrategy");
            obj.remove("authRequired");
            if let Some(host_val) = obj.get("hostname").and_then(|v| v.as_str()) {
                let h = host_val.trim();
                if !crate::security::is_loopback_host(h) {
                    return None;
                }
            }
        }
        "auth-proxy-adapter" => {
            if let Some(incoming) = obj.get("proxy").and_then(|v| v.as_str()) {
                let cur_proxy: crate::plugins::proxy::AuthProxyConfig =
                    config_store.plugin_config("auth-proxy-adapter");
                let (redacted_cur, had_auth) = crate::security::redact_proxy_url(&cur_proxy.proxy);
                if had_auth && incoming.trim() == redacted_cur.trim() {
                    obj.remove("proxy");
                }
            }
        }
        "downloader" => {
            // Download folder can only be updated via the native OS folder picker dialog.
            obj.remove("downloadFolder");
        }
        "sponsorblock" => {
            if let Some(url) = obj.get("apiURL").and_then(|v| v.as_str())
                && !url.trim().is_empty()
                && !crate::plugins::sponsorblock::is_allowed_api_url(url)
            {
                return None;
            }
        }
        "synced-lyrics" => {
            if let Some(url) = obj.get("apiURL").and_then(|v| v.as_str())
                && !url.trim().is_empty()
                && !crate::plugins::synced_lyrics::is_allowed_api_url(url)
            {
                return None;
            }
        }
        "scrobbler" => {
            if let Some(scrobblers) = obj.get_mut("scrobblers").and_then(|v| v.as_object_mut()) {
                let prev_cfg: crate::plugins::scrobbler::ScrobblerConfig =
                    config_store.plugin_config("scrobbler");
                if let Some(lfm) = scrobblers.get_mut("lastfm").and_then(|v| v.as_object_mut()) {
                    let mut root_changed = false;
                    if let Some(root_val) = lfm.get("apiRoot") {
                        let new_root = root_val.as_str()?;
                        if !crate::security::is_allowed_external_api_url(
                            new_root,
                            crate::plugins::scrobbler::ALLOWED_LASTFM_HOSTS,
                        ) {
                            return None;
                        }
                        if new_root.trim() != prev_cfg.scrobblers.lastfm.api_root.trim() {
                            // Never send previously stored credentials to a different host.
                            root_changed = true;
                            for k in [
                                "plugins.scrobbler.scrobblers.lastfm.secret",
                                "plugins.scrobbler.scrobblers.lastfm.sessionKey",
                                "plugins.scrobbler.scrobblers.lastfm.token",
                            ] {
                                config_store.clear_preserved_dpapi_blob(k);
                            }
                            lfm.insert("apiKey".to_string(), serde_json::Value::String(String::new()));
                            lfm.insert("secret".to_string(), serde_json::Value::String(String::new()));
                            lfm.insert("sessionKey".to_string(), serde_json::Value::String(String::new()));
                            lfm.insert("token".to_string(), serde_json::Value::String(String::new()));
                        }
                    }
                    if !root_changed {
                        for key in ["secret", "sessionKey", "token"] {
                            if lfm.get(key).and_then(|v| v.as_str()).is_some_and(|s| s.trim().is_empty()) {
                                lfm.remove(key);
                            }
                        }
                    }
                }
                if let Some(lb) = scrobblers.get_mut("listenbrainz").and_then(|v| v.as_object_mut()) {
                    let mut root_changed = false;
                    if let Some(root_val) = lb.get("apiRoot") {
                        let new_root = root_val.as_str()?;
                        if !crate::security::is_allowed_external_api_url(
                            new_root,
                            crate::plugins::scrobbler::ALLOWED_LISTENBRAINZ_HOSTS,
                        ) {
                            return None;
                        }
                        if new_root.trim() != prev_cfg.scrobblers.listenbrainz.api_root.trim() {
                            root_changed = true;
                            config_store.clear_preserved_dpapi_blob(
                                "plugins.scrobbler.scrobblers.listenbrainz.token",
                            );
                            lb.insert("token".to_string(), serde_json::Value::String(String::new()));
                        }
                    }
                    if !root_changed
                        && lb.get("token").and_then(|v| v.as_str()).is_some_and(|s| s.trim().is_empty())
                    {
                        lb.remove("token");
                    }
                }
            }
        }
        "tuna-obs" => {
            if let Some(host) = obj.get("host").and_then(|v| v.as_str())
                && !crate::security::is_loopback_host(host)
            {
                return None;
            }
        }
        "lumiastream" => {
            if let Some(ep) = obj.get("endpoint").and_then(|v| v.as_str())
                && !crate::security::is_loopback_http_url(ep)
            {
                return None;
            }
        }
        _ => {}
    }
    Some(clean)
}

#[allow(clippy::too_many_arguments)]
fn on_plugin_config_changed(
    plugin_id: &str,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    plugin_mgr: &Arc<PluginRuntimeManager>,
    menu_bar: &AppMenuBar,
    shortcuts_bridge: &mut GlobalShortcutsBridge,
    media_controls: &mut Option<OsMediaControls>,
    cmd_tx: &mpsc::Sender<PlayerControlCommand>,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
    mini_player_restore: &mut Option<MiniPlayerRestore>,
    elwt: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
) {
    let cfg = config_store.get();
    menu_bar.sync_checks(&cfg);
    sync_frontend_config(webview, config_store, diet, proxy);
    plugin_mgr.notify_config_changed();

    if plugin_id == "api-server" {
        let mgr = Arc::clone(plugin_mgr);
        tokio::spawn(async move {
            mgr.reconcile_api_server().await;
        });
    } else if plugin_id == "mcp-server" {
        let mgr = Arc::clone(plugin_mgr);
        tokio::spawn(async move {
            mgr.reconcile_mcp_server().await;
        });
    } else if plugin_id == "shortcuts" {
        let sc: ShortcutsConfig = cfg.plugin_config("shortcuts");
        let errs = shortcuts_bridge.apply_config(&sc);
        push_runtime_status(
            webview,
            diet,
            proxy,
            serde_json::json!({ "shortcutErrors": errs }),
        );
    } else if plugin_id == "taskbar-mediacontrol" {
        if cfg.is_plugin_enabled("taskbar-mediacontrol") {
            if media_controls.is_none() {
                *media_controls = Some(OsMediaControls::new(raw_hwnd(window), cmd_tx.clone()));
            }
            let player = plugin_mgr.player.clone();
            let p = proxy.clone();
            tokio::spawn(async move {
                let snap = player.snapshot().await;
                let _ = p.send_event(UserEvent::SyncMediaControls(Box::new(snap)));
            });
        } else if let Some(mc) = media_controls.as_mut() {
            // Keep single OsMediaControls instance to avoid souvlaki 0.9 handler leak on repeated recreate.
            mc.set_stopped();
        }
    } else if plugin_id == "mini-player"
        && !cfg.is_plugin_enabled("mini-player")
        && mini_player_restore
            .as_ref()
            .is_some_and(|r| r.mode == CompactWindowMode::MiniPlayer)
    {
        apply_mini_player_mode(false, window, webview, config_store, menu_bar, diet, proxy, mini_player_restore, elwt);
    } else if plugin_id == "picture-in-picture"
        && !cfg.is_plugin_enabled("picture-in-picture")
        && mini_player_restore
            .as_ref()
            .is_some_and(|r| r.mode == CompactWindowMode::Pip)
    {
        apply_pip_mode(false, window, webview, config_store, menu_bar, diet, proxy, mini_player_restore, elwt);
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_runtime_options(
    key: &str,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    menu_bar: &AppMenuBar,
    tray: &mut Option<AppTray>,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let cfg = config_store.get();
    menu_bar.sync_checks(&cfg);

    match key {
        "alwaysOnTop" => window.set_always_on_top(cfg.options.always_on_top),
        "startAtLogin" => {
            autostart::set_start_at_login(
                cfg.options.start_at_login,
                autostart_config_dir_arg(config_store),
            )
        }
        "hideMenu" => menu_bar.set_visible(window, !cfg.options.hide_menu),
        "customWindowTitle" => {
            window.set_title(&base_window_title(&cfg));
        }
        "language" => {
            if tray.is_some() {
                let lang = Language::from_opt(cfg.options.language.as_deref());
                *tray = AppTray::create(lang);
            }
        }
        "tray" => {
            if cfg.options.tray && tray.is_none() {
                let lang = Language::from_opt(cfg.options.language.as_deref());
                *tray = AppTray::create(lang);
            } else if !cfg.options.tray {
                *tray = None;
                if diet.is_window_hidden {
                    set_window_and_webview_visible(window, webview, true, diet, proxy);
                    config_store.update(|c| c.options.app_visible = true);
                }
            }
        }
        _ => {}
    }
    sync_frontend_config(webview, config_store, diet, proxy);
}

#[allow(clippy::too_many_arguments)]
fn handle_menu_action(
    action: MenuAction,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    plugin_mgr: &Arc<PluginRuntimeManager>,
    menu_bar: &AppMenuBar,
    tray: &mut Option<AppTray>,
    shortcuts_bridge: &mut GlobalShortcutsBridge,
    media_controls: &mut Option<OsMediaControls>,
    cmd_tx: &mpsc::Sender<PlayerControlCommand>,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
    mini_player_restore: &mut Option<MiniPlayerRestore>,
    elwt: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
) {
    match action {
        MenuAction::OpenSettings => {
            handle_control_cmd(
                PlayerControlCommand::OpenSettings,
                window,
                webview,
                config_store,
                diet,
                proxy,
            );
        }
        MenuAction::TogglePlugin(id) => {
            let next = config_store.update(|c| {
                let target = !c.is_plugin_enabled(&id);
                c.set_plugin_enabled(&id, target);
                target
            });
            info!("Toggled plugin {} -> {}", id, next);
            on_plugin_config_changed(
                &id,
                window,
                webview,
                config_store,
                plugin_mgr,
                menu_bar,
                shortcuts_bridge,
                media_controls,
                cmd_tx,
                diet,
                proxy,
                mini_player_restore,
                elwt,
            );
        }
        MenuAction::ToggleOption(key) => {
            if key == "startMinimized" {
                let changed_tray = config_store.update(|c| {
                    let next_visible = !c.options.app_visible;
                    c.options.app_visible = next_visible;
                    if !next_visible && !c.options.tray {
                        c.options.tray = true;
                        true
                    } else {
                        false
                    }
                });
                let opt_key = if changed_tray { "tray" } else { "appVisible" };
                apply_runtime_options(opt_key, window, webview, config_store, menu_bar, tray, diet, proxy);
            } else {
                let current = config_store.get();
                let cur_val = match key {
                    "alwaysOnTop" => current.options.always_on_top,
                    "tray" => current.options.tray,
                    "startAtLogin" => current.options.start_at_login,
                    "resumeOnStart" => current.options.resume_on_start,
                    "removeUpgradeButton" => current.options.remove_upgrade_button,
                    "hideMenu" => current.options.hide_menu,
                    _ => false,
                };
                config_store.set_option_value(key, &serde_json::Value::Bool(!cur_val));
                apply_runtime_options(key, window, webview, config_store, menu_bar, tray, diet, proxy);
            }
        }
        MenuAction::AddTheme => {
            let lang = config_store.read_with(|c| Language::from_opt(c.options.language.as_deref()));
            if !spawn_file_dialog(
                window,
                config_store,
                proxy,
                || {
                    rfd::FileDialog::new()
                        .add_filter("CSS Theme", &["css"])
                        .pick_file()
                },
                UserEvent::ThemeFilePicked,
            ) {
                let msg_js = serde_json::json!(crate::i18n::tr(lang, "toast.dialog_busy"));
                let js = format!(
                    "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, 2400);"
                );
                let _ = eval_script_resuming(webview, &js, diet, proxy);
            }
        }
        MenuAction::Reload => {
            let _ = eval_script_resuming(webview, "location.reload();", diet, proxy);
        }
        MenuAction::ToggleDevTools => {
            #[cfg(any(debug_assertions, feature = "devtools"))]
            {
                resume_webview_if_suspended(webview, diet);
                webview.open_devtools();
            }
        }
        MenuAction::ToggleFullscreen => {
            let is_fs = window.fullscreen().is_some();
            window.set_fullscreen(if is_fs {
                None
            } else {
                Some(Fullscreen::Borderless(None))
            });
        }
        MenuAction::GoBack => {
            handle_control_cmd(
                PlayerControlCommand::GoBack,
                window,
                webview,
                config_store,
                diet,
                proxy,
            );
        }
        MenuAction::GoForward => {
            handle_control_cmd(
                PlayerControlCommand::GoForward,
                window,
                webview,
                config_store,
                diet,
                proxy,
            );
        }
        MenuAction::GoHome => {
            handle_control_cmd(
                PlayerControlCommand::Navigate(crate::config::DEFAULT_YTM_URL.to_string()),
                window,
                webview,
                config_store,
                diet,
                proxy,
            );
        }
        MenuAction::About => {
            std::thread::spawn(|| {
                let _ = open::that(crate::plugins::discord::GITHUB_URL);
            });
        }
        MenuAction::Quit => {}
    }
}

fn push_runtime_status(
    webview: &wry::WebView,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
    patch: serde_json::Value,
) {
    let js_val = serde_json::to_string(&patch).unwrap_or_else(|_| "{}".into());
    let js = format!(
        "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onRuntimeStatus) window.__PEAR_CONTROL__.onRuntimeStatus({js_val});"
    );
    eval_ui_script_if_awake(webview, &js, diet, proxy);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompactWindowMode {
    MiniPlayer,
    Pip,
}

#[derive(Debug, Clone)]
struct MiniPlayerRestore {
    mode: CompactWindowMode,
    inner_size: LogicalSize<u32>,
    outer_pos: Option<PhysicalPosition<i32>>,
    always_on_top: bool,
    hide_menu: bool,
    maximized: bool,
    decorations: bool,
    resizable: bool,
}

fn capture_window_restore(
    mode: CompactWindowMode,
    window: &tao::window::Window,
    config_store: &ConfigStore,
) -> MiniPlayerRestore {
    let cfg = config_store.get();
    let scale = window.scale_factor();
    let size = window.inner_size().to_logical::<u32>(scale);
    MiniPlayerRestore {
        mode,
        inner_size: LogicalSize::new(size.width.max(480), size.height.max(360)),
        outer_pos: window.outer_position().ok(),
        always_on_top: cfg.options.always_on_top,
        hide_menu: cfg.options.hide_menu,
        maximized: window.is_maximized(),
        decorations: window.is_decorated(),
        resizable: window.is_resizable(),
    }
}

fn parse_resize_direction(raw: &str) -> Option<ResizeDirection> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "n" | "north" => Some(ResizeDirection::North),
        "s" | "south" => Some(ResizeDirection::South),
        "e" | "east" => Some(ResizeDirection::East),
        "w" | "west" => Some(ResizeDirection::West),
        "ne" | "northeast" => Some(ResizeDirection::NorthEast),
        "nw" | "northwest" => Some(ResizeDirection::NorthWest),
        "se" | "southeast" => Some(ResizeDirection::SouthEast),
        "sw" | "southwest" => Some(ResizeDirection::SouthWest),
        _ => None,
    }
}

fn restore_compact_window(
    prev: MiniPlayerRestore,
    window: &tao::window::Window,
    menu_bar: &AppMenuBar,
    elwt: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
) {
    window.set_min_inner_size(None::<LogicalSize<u32>>);
    window.set_decorations(prev.decorations);
    window.set_resizable(prev.resizable);
    #[cfg(windows)]
    apply_windows_dark_titlebar(window);
    menu_bar.set_visible(window, !prev.hide_menu);
    window.set_always_on_top(prev.always_on_top);
    window.set_inner_size(prev.inner_size);
    if let Some(pos) = prev.outer_pos
        && pos.x > -30000
        && pos.y > -30000
        && position_visible_on_monitors(
            pos.x,
            pos.y,
            prev.inner_size.width,
            prev.inner_size.height,
            elwt,
        )
    {
        window.set_outer_position(pos);
    }
    if prev.maximized {
        window.set_maximized(true);
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_mini_player_mode(
    enabled: bool,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    menu_bar: &AppMenuBar,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
    restore_slot: &mut Option<MiniPlayerRestore>,
    elwt: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
) {
    let cfg = config_store.get();
    if enabled {
        if let Some(prev) = restore_slot.as_mut() {
            if prev.mode == CompactWindowMode::Pip {
                prev.mode = CompactWindowMode::MiniPlayer;
                let _ = eval_script_resuming(
                    webview,
                    "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onPipModeChanged) window.__PEAR_CONTROL__.onPipModeChanged(false);",
                    diet,
                    proxy,
                );
            }
        } else {
            *restore_slot = Some(capture_window_restore(
                CompactWindowMode::MiniPlayer,
                window,
                config_store,
            ));
        }
        if window.is_maximized() {
            window.set_maximized(false);
        }
        if window.fullscreen().is_some() {
            window.set_fullscreen(None);
        }
        let mini_cfg: serde_json::Value = cfg.plugin_config("mini-player");
        let aot = mini_cfg
            .get("alwaysOnTop")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        menu_bar.set_visible(window, false);
        window.set_decorations(false);
        window.set_resizable(true);
        window.set_min_inner_size(Some(LogicalSize::new(300u32, 108u32)));
        window.set_always_on_top(aot);
        window.set_inner_size(LogicalSize::new(380u32, 120u32));
        #[cfg(windows)]
        apply_windows_rounded_corners(window);
    } else if restore_slot.as_ref().is_some_and(|r| r.mode == CompactWindowMode::MiniPlayer)
        && let Some(prev) = restore_slot.take()
    {
        restore_compact_window(prev, window, menu_bar, elwt);
    }
    let js = format!(
        "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onMiniPlayerChanged) window.__PEAR_CONTROL__.onMiniPlayerChanged({enabled});"
    );
    let _ = eval_script_resuming(webview, &js, diet, proxy);
}

#[allow(clippy::too_many_arguments)]
fn apply_pip_mode(
    enabled: bool,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    menu_bar: &AppMenuBar,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
    restore_slot: &mut Option<MiniPlayerRestore>,
    elwt: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
) {
    if enabled {
        if let Some(prev) = restore_slot.as_mut() {
            if prev.mode == CompactWindowMode::MiniPlayer {
                prev.mode = CompactWindowMode::Pip;
                let _ = eval_script_resuming(
                    webview,
                    "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onMiniPlayerChanged) window.__PEAR_CONTROL__.onMiniPlayerChanged(false);",
                    diet,
                    proxy,
                );
            }
        } else {
            *restore_slot = Some(capture_window_restore(
                CompactWindowMode::Pip,
                window,
                config_store,
            ));
        }
        if window.is_maximized() {
            window.set_maximized(false);
        }
        if window.fullscreen().is_some() {
            window.set_fullscreen(None);
        }
        menu_bar.set_visible(window, false);
        window.set_decorations(false);
        window.set_resizable(true);
        window.set_min_inner_size(Some(LogicalSize::new(260u32, 160u32)));
        window.set_always_on_top(true);
        window.set_inner_size(LogicalSize::new(384u32, 224u32));
        #[cfg(windows)]
        apply_windows_rounded_corners(window);
    } else if restore_slot.as_ref().is_some_and(|r| r.mode == CompactWindowMode::Pip)
        && let Some(prev) = restore_slot.take()
    {
        restore_compact_window(prev, window, menu_bar, elwt);
    }
    let js = format!(
        "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onPipModeChanged) window.__PEAR_CONTROL__.onPipModeChanged({enabled});"
    );
    let _ = eval_script_resuming(webview, &js, diet, proxy);
}

#[cfg(windows)]
fn copy_to_clipboard(window: &tao::window::Window, text: &str) -> Result<(), String> {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };

    const CF_UNICODETEXT_FMT: u32 = 13;

    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let byte_len = wide
        .len()
        .checked_mul(std::mem::size_of::<u16>())
        .ok_or_else(|| "Clipboard text length overflow".to_string())?;
    let hwnd = HWND(window.hwnd() as *mut std::ffi::c_void);

    unsafe {
        let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, byte_len)
            .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            return Err("GlobalLock returned null".to_string());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hmem);

        let mut opened = false;
        let mut last_err = String::new();
        for attempt in 0..3 {
            match OpenClipboard(Some(hwnd)) {
                Ok(()) => {
                    opened = true;
                    break;
                }
                Err(e) => {
                    last_err = e.to_string();
                    if attempt < 2 {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        }
        if !opened {
            let _ = GlobalFree(Some(hmem));
            return Err(format!("OpenClipboard failed: {last_err}"));
        }
        if let Err(e) = EmptyClipboard() {
            let _ = CloseClipboard();
            let _ = GlobalFree(Some(hmem));
            return Err(format!("EmptyClipboard failed: {e}"));
        }
        let set_res = SetClipboardData(CF_UNICODETEXT_FMT, Some(HANDLE(hmem.0)));
        let _ = CloseClipboard();
        if let Err(e) = set_res {
            let _ = GlobalFree(Some(hmem));
            return Err(format!("SetClipboardData failed: {e}"));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn copy_to_clipboard(_window: &tao::window::Window, _text: &str) -> Result<(), String> {
    Err("Clipboard unsupported on this platform".to_string())
}

fn sync_frontend_config(
    webview: &wry::WebView,
    config_store: &ConfigStore,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let cfg = config_store.get();
    let themes = diet.load_themes_cached(config_store);
    let js = frontend::build_sync_state_js(&cfg, &themes);
    let _ = eval_script_resuming(webview, &js, diet, proxy);
}

fn sync_frontend_config_force(
    webview: &wry::WebView,
    config_store: &ConfigStore,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let cfg = config_store.get();
    let themes = diet.load_themes_cached(config_store);
    let mut js = frontend::build_sync_state_js(&cfg, &themes);
    js.push_str("\nif (window.__PEAR_SETTINGS__ && window.__PEAR_SETTINGS__.refresh) window.__PEAR_SETTINGS__.refresh(window.__PEAR_BOOTSTRAP__, true);");
    let _ = eval_script_resuming(webview, &js, diet, proxy);
}

fn handle_control_cmd(
    cmd: PlayerControlCommand,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
) {
    match &cmd {
        PlayerControlCommand::Reload => {
            let _ = eval_script_resuming(webview, "location.reload();", diet, proxy);
        }
        PlayerControlCommand::SetFullscreen(fs) => {
            window.set_fullscreen(if *fs {
                Some(Fullscreen::Borderless(None))
            } else {
                None
            });
            if let Some(js) = cmd.to_js() {
                let _ = eval_script_resuming(webview, &js, diet, proxy);
            }
        }
        PlayerControlCommand::SyncConfig => {
            sync_frontend_config(webview, config_store, diet, proxy);
        }
        _ => {
            if let Some(js) = cmd.to_js() {
                let _ = eval_script_resuming(webview, &js, diet, proxy);
            }
        }
    }
}

fn save_window_geometry(window: &tao::window::Window, config_store: &ConfigStore) {
    if window.is_minimized() || window.fullscreen().is_some() {
        return;
    }
    let maximized = window.is_maximized();
    let scale = window.scale_factor();
    let size = window.inner_size().to_logical::<u32>(scale);
    let pos = window.outer_position().ok();

    config_store.update(|c| {
        c.window_maximized = maximized;
        if !maximized && size.width >= 300 && size.height >= 200 {
            c.window_size.width = size.width;
            c.window_size.height = size.height;
        }
        if !maximized
            && let Some(p) = pos
            && p.x > -30000
            && p.y > -30000
        {
            c.window_position.x = p.x;
            c.window_position.y = p.y;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_allowlists_block_unsafe_schemes_and_local_hosts_in_prod() {
        assert!(is_allowed_in_app_url("https://music.youtube.com/watch?v=abc", false));
        assert!(is_allowed_in_app_url("https://consent.google.com/ml", false));
        assert!(is_allowed_in_app_url("https://myaccount.google.com/", false));
        assert!(!is_allowed_in_app_url("http://127.0.0.1:8080", false));
        assert!(!is_allowed_in_app_url("about:blank", false));
        assert!(is_allowed_in_app_url("http://127.0.0.1:8080", true));
        assert!(is_allowed_in_app_url("about:blank", true));
        assert!(!is_allowed_in_app_url("https://evil.example", true));
        assert!(is_safe_external_url("https://github.com/YaPrivetik/RipePear"));
        assert!(is_safe_external_url("http://github.com/YaPrivetik/RipePear"));
        assert!(!is_safe_external_url("https://127.0.0.1:26538/"));
        assert!(!is_safe_external_url("https://192.168.0.1/"));
        assert!(!is_safe_external_url("https://[::ffff:127.0.0.1]/"));
        assert!(!is_safe_external_url("https://[::ffff:192.168.0.1]/"));
        assert!(!is_safe_external_url("http://[::ffff:169.254.169.254]/"));
        assert!(!is_safe_external_url("file:///C:/Windows/System32/cmd.exe"));
        assert!(!is_safe_external_url("javascript:alert(1)"));
        assert!(is_allowed_in_app_url("blob:https://music.youtube.com/abc", false));
        assert!(!is_allowed_in_app_url("blob:https://evil.example/abc", false));
        assert!(is_allowed_ipc_origin("https://music.youtube.com/watch?v=123", false));
        assert!(!is_allowed_ipc_origin("https://music.youtube.com.evil.example/frame", false));
        assert!(!is_allowed_ipc_origin("http://127.0.0.1.evil.example/", true));

        let ytm_uri = wry::http::Uri::from_static("https://music.youtube.com/watch?v=1");
        let about_uri: wry::http::Uri = "about:blank".parse().unwrap();
        let evil_uri = wry::http::Uri::from_static("https://music.youtube.com.evil.example/");
        assert!(is_allowed_ipc_origin_fast(&ytm_uri, false));
        assert!(is_allowed_ipc_origin_fast(&ytm_uri, true));
        assert!(!is_allowed_ipc_origin_fast(&about_uri, false));
        assert!(is_allowed_ipc_origin_fast(&about_uri, true));
        assert!(!is_allowed_ipc_origin_fast(&evil_uri, false));
        assert!(!is_allowed_ipc_origin_fast(&evil_uri, true));
    }

    #[test]
    fn parse_resize_direction_maps_valid_and_rejects_invalid() {
        assert_eq!(parse_resize_direction("n"), Some(ResizeDirection::North));
        assert_eq!(parse_resize_direction("SE"), Some(ResizeDirection::SouthEast));
        assert_eq!(parse_resize_direction("northwest"), Some(ResizeDirection::NorthWest));
        assert_eq!(parse_resize_direction("west"), Some(ResizeDirection::West));
        assert_eq!(parse_resize_direction("invalid"), None);
        assert_eq!(parse_resize_direction(""), None);
    }
}
