pub mod api_server;
pub mod auto_pause;
pub mod discord;
pub mod downloader;
pub mod integrations;
pub mod local_history;
pub mod mcp_server;
pub mod notifications;
pub mod proxy;
pub mod registry;
pub mod scrobbler;
pub mod shortcuts;
pub mod sponsorblock;
pub mod synced_lyrics;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tokio::sync::{Mutex, Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{info, warn};

use crate::config::ConfigStore;
use crate::i18n::{Language, tr};
use crate::ipc::PlayerControlCommand;
use crate::plugins::api_server::{ApiServerConfig, ApiState};
use crate::plugins::auto_pause::{AutoPauseConfig, AutoPauseState, SessionEvent};
use crate::plugins::discord::{DiscordClient, DiscordPluginConfig};
use crate::plugins::downloader::DownloaderConfig;
use crate::plugins::integrations::{LumiaStreamConfig, TunaObsConfig};
use crate::plugins::local_history::{HistoryEntry, HistoryStore, HistoryTracker, LocalHistoryConfig};
use crate::plugins::mcp_server::{BridgeRpcHub, McpServerConfig, McpState};
use crate::plugins::notifications::{NotificationDispatcher, NotificationsConfig};
use crate::plugins::scrobbler::{LastFmConfig, ScrobbleTracker, ScrobblerClient, ScrobblerConfig};
use crate::plugins::sponsorblock::{MergedSegment, SponsorBlockClient, SponsorBlockConfig};
use crate::plugins::synced_lyrics::{LyricsClient, LyricsResult, SyncedLyricsConfig};
use crate::song_info::{PlayerEvent, SharedPlayerState, SongInfo};

#[derive(Debug, Clone)]
pub enum BackendNotification {
    SponsorBlockSegments {
        video_id: String,
        segments: Vec<MergedSegment>,
    },
    LyricsLoaded(LyricsResult),
    DownloadProgress {
        video_id: String,
        title: String,
        percent: f32,
        status: String,
    },
    DownloadFinished {
        video_id: String,
        ok: bool,
        message: String,
    },
    ApiServerStatus {
        bound_addr: Option<SocketAddr>,
        error: Option<String>,
    },
    McpServerStatus {
        bound_addr: Option<SocketAddr>,
        error: Option<String>,
    },
    ScrobbleStatus {
        ok: bool,
        message: String,
    },
    HistoryData {
        entries: Vec<HistoryEntry>,
        total: usize,
    },
    Toast {
        message: String,
        duration_ms: u32,
    },
    UpdateStatus {
        checking: bool,
        available: Option<crate::updater::UpdateInfo>,
        error: Option<String>,
        manual: bool,
    },
    RestartForUpdate(std::path::PathBuf),
}

/// Central orchestrator for all async backend plugins.
pub struct PluginRuntimeManager {
    pub config_store: ConfigStore,
    pub player: SharedPlayerState,
    pub cmd_tx: mpsc::Sender<PlayerControlCommand>,
    pub notify_tx: mpsc::Sender<BackendNotification>,
    pub http: reqwest::Client,
    loopback_http: reqwest::Client,
    pub sponsorblock: SponsorBlockClient,
    pub lyrics: LyricsClient,
    pub bridge_rpc: Arc<BridgeRpcHub>,
    api_task: Mutex<Option<JoinHandle<()>>>,
    mcp_task: Mutex<Option<JoinHandle<()>>>,
    api_stop_tx: Mutex<Option<watch::Sender<bool>>>,
    mcp_stop_tx: Mutex<Option<watch::Sender<bool>>>,
    api_bind_key: Mutex<Option<(String, u16)>>,
    mcp_bind_key: Mutex<Option<(String, u16)>>,
    loop_task: Mutex<Option<JoinHandle<()>>>,
    history_writer_task: Mutex<Option<JoinHandle<()>>>,
    shutdown_tx: watch::Sender<bool>,
    config_notify: Arc<Notify>,
    history_flush_notify: Arc<Notify>,
    history_dirty: Arc<AtomicBool>,
    history_gen: Arc<AtomicU64>,
    api_bound_addr: Arc<Mutex<Option<SocketAddr>>>,
    mcp_bound_addr: Arc<Mutex<Option<SocketAddr>>>,
    window_focused: Arc<AtomicBool>,
    history: Arc<Mutex<HistoryStore>>,
    pending_lastfm_token: Mutex<Option<String>>,
    cached_update: Mutex<Option<crate::updater::UpdateInfo>>,
    active_downloads: Mutex<HashMap<String, watch::Sender<bool>>>,
    smoke_mode: bool,
    force_api_server: bool,
}

impl PluginRuntimeManager {
    pub fn new(
        config_store: ConfigStore,
        player: SharedPlayerState,
        cmd_tx: mpsc::Sender<PlayerControlCommand>,
        notify_tx: mpsc::Sender<BackendNotification>,
        smoke_mode: bool,
        force_api_server: bool,
    ) -> Arc<Self> {
        let cfg = config_store.get();
        let proxy_url = if cfg.is_plugin_enabled("auth-proxy-adapter") {
            let p_cfg: proxy::AuthProxyConfig = cfg.plugin_config("auth-proxy-adapter");
            if !p_cfg.proxy.trim().is_empty() {
                Some(p_cfg.proxy.trim().to_string())
            } else if !cfg.options.proxy.trim().is_empty() {
                Some(cfg.options.proxy.trim().to_string())
            } else {
                None
            }
        } else if !cfg.options.proxy.trim().is_empty() {
            Some(cfg.options.proxy.trim().to_string())
        } else {
            None
        };
        let http = proxy::build_http_client(proxy_url.as_deref());
        let loopback_http = reqwest::Client::builder()
            .user_agent(concat!("ripepear/", env!("CARGO_PKG_VERSION")))
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let sponsorblock = SponsorBlockClient::new(http.clone());
        let lyrics = LyricsClient::new(http.clone());
        let (shutdown_tx, _) = watch::channel(false);

        let history_path = config_store.config_dir().join("history.json");
        let history = Arc::new(Mutex::new(HistoryStore::load(history_path)));
        let bridge_rpc = BridgeRpcHub::new(cmd_tx.clone(), force_api_server);

        Arc::new(Self {
            config_store,
            player,
            cmd_tx,
            notify_tx,
            http,
            loopback_http,
            sponsorblock,
            lyrics,
            bridge_rpc,
            api_task: Mutex::new(None),
            mcp_task: Mutex::new(None),
            api_stop_tx: Mutex::new(None),
            mcp_stop_tx: Mutex::new(None),
            api_bind_key: Mutex::new(None),
            mcp_bind_key: Mutex::new(None),
            loop_task: Mutex::new(None),
            history_writer_task: Mutex::new(None),
            shutdown_tx,
            config_notify: Arc::new(Notify::new()),
            history_flush_notify: Arc::new(Notify::new()),
            history_dirty: Arc::new(AtomicBool::new(false)),
            history_gen: Arc::new(AtomicU64::new(0)),
            api_bound_addr: Arc::new(Mutex::new(None)),
            mcp_bound_addr: Arc::new(Mutex::new(None)),
            window_focused: Arc::new(AtomicBool::new(true)),
            history,
            pending_lastfm_token: Mutex::new(None),
            cached_update: Mutex::new(None),
            active_downloads: Mutex::new(HashMap::new()),
            smoke_mode,
            force_api_server,
        })
    }

    fn current_lang(&self) -> Language {
        self.config_store
            .read_with(|c| Language::from_opt(c.options.language.as_deref()))
    }

    pub fn set_window_focused(&self, focused: bool) {
        self.window_focused.store(focused, Ordering::Relaxed);
    }

    pub fn notify_config_changed(&self) {
        self.config_notify.notify_one();
    }

    fn send_notification(&self, notif: BackendNotification) {
        if self.notify_tx.try_send(notif).is_err() {
            warn!("Backend notification channel full or closed");
        }
    }

    pub fn start(self: &Arc<Self>) {
        // Subscribe synchronously before spawning so an immediate shutdown() cannot race past subscribe().
        let loop_shutdown_rx = self.shutdown_tx.subscribe();
        let writer_shutdown_rx = self.shutdown_tx.subscribe();

        let mgr = Arc::clone(self);
        let handle = tokio::spawn(async move {
            if *loop_shutdown_rx.borrow() {
                return;
            }
            mgr.reconcile_api_server().await;
            if *loop_shutdown_rx.borrow() {
                return;
            }
            mgr.reconcile_mcp_server().await;
            if *loop_shutdown_rx.borrow() {
                return;
            }
            mgr.run_event_loop(loop_shutdown_rx).await;
        });
        if let Ok(mut guard) = self.loop_task.try_lock() {
            *guard = Some(handle);
        }
        let writer_mgr = Arc::clone(self);
        let writer_handle = tokio::spawn(async move {
            writer_mgr.run_history_writer(writer_shutdown_rx).await;
        });
        if let Ok(mut guard) = self.history_writer_task.try_lock() {
            *guard = Some(writer_handle);
        }
    }

    pub async fn shutdown(&self) {
        self.shutdown_tx.send_replace(true);
        {
            let active = self.active_downloads.lock().await;
            for tx in active.values() {
                let _ = tx.send(true);
            }
        }
        if let Some(handle) = self.loop_task.lock().await.take() {
            let abort_handle = handle.abort_handle();
            if tokio::time::timeout(Duration::from_millis(1500), handle)
                .await
                .is_err()
            {
                warn!("Plugin event loop did not exit within shutdown timeout; aborting");
                abort_handle.abort();
            }
        }
        if let Some(writer_handle) = self.history_writer_task.lock().await.take() {
            let abort_handle = writer_handle.abort_handle();
            if tokio::time::timeout(Duration::from_millis(2500), writer_handle)
                .await
                .is_err()
            {
                warn!("History writer task did not exit within shutdown timeout; aborting");
                abort_handle.abort();
            }
        }
        // Unconditionally flush in case loop_task recorded an entry after writer_task checked history_dirty.
        self.flush_history_if_dirty().await;
        {
            let mut api_guard = self.api_task.lock().await;
            if let Some(stop_tx) = self.api_stop_tx.lock().await.take() {
                stop_tx.send_replace(true);
            }
            if let Some(api_handle) = api_guard.take() {
                let abort_handle = api_handle.abort_handle();
                if tokio::time::timeout(Duration::from_millis(500), api_handle)
                    .await
                    .is_err()
                {
                    abort_handle.abort();
                }
            }
        }
        {
            let mut mcp_guard = self.mcp_task.lock().await;
            if let Some(stop_tx) = self.mcp_stop_tx.lock().await.take() {
                stop_tx.send_replace(true);
            }
            if let Some(mcp_handle) = mcp_guard.take() {
                let abort_handle = mcp_handle.abort_handle();
                if tokio::time::timeout(Duration::from_millis(500), mcp_handle)
                    .await
                    .is_err()
                {
                    abort_handle.abort();
                }
            }
        }
    }

    async fn flush_history_if_dirty(&self) {
        if !self.history_dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        let snapshot_gen = self.history_gen.load(Ordering::Acquire);
        let snapshot = {
            let store = self.history.lock().await;
            store.persistence_snapshot()
        };
        let Some((path, entries)) = snapshot else {
            warn!("History store is in read-only fallback mode; skipping disk overwrite");
            return;
        };
        match tokio::task::spawn_blocking(move || HistoryStore::save_entries_atomic(&path, &entries))
            .await
        {
            Ok(Ok(())) => {
                if self.history_gen.load(Ordering::Acquire) != snapshot_gen {
                    self.history_dirty.store(true, Ordering::Release);
                    self.history_flush_notify.notify_one();
                }
            }
            Ok(Err(e)) => {
                warn!("Failed to persist history.json (will retry): {}", e);
                self.history_dirty.store(true, Ordering::Release);
            }
            Err(e) => {
                warn!("History flush blocking task failed: {}", e);
                self.history_dirty.store(true, Ordering::Release);
            }
        }
    }

    async fn run_history_writer(self: Arc<Self>, mut shutdown_rx: watch::Receiver<bool>) {
        if *shutdown_rx.borrow() {
            self.flush_history_if_dirty().await;
            return;
        }
        let mut retry_delay: Option<Duration> = None;
        loop {
            let sleep_dur = retry_delay.take();
            if let Some(dur) = sleep_dur {
                tokio::select! {
                    _ = tokio::time::sleep(dur) => {
                        self.flush_history_if_dirty().await;
                    }
                    _ = self.history_flush_notify.notified() => {
                        self.flush_history_if_dirty().await;
                    }
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            self.flush_history_if_dirty().await;
                            break;
                        }
                    }
                }
            } else {
                tokio::select! {
                    _ = self.history_flush_notify.notified() => {
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                            _ = shutdown_rx.changed() => {
                                if *shutdown_rx.borrow() {
                                    self.flush_history_if_dirty().await;
                                    break;
                                }
                            }
                        }
                        self.flush_history_if_dirty().await;
                    }
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            self.flush_history_if_dirty().await;
                            break;
                        }
                    }
                }
            }
            if self.history_dirty.load(Ordering::Acquire) {
                retry_delay = Some(Duration::from_secs(5));
            }
        }
    }

    pub async fn reconcile_mcp_server(&self) {
        let mut task_guard = self.mcp_task.lock().await;
        if *self.shutdown_tx.borrow() {
            if let Some(stop_tx) = self.mcp_stop_tx.lock().await.take() {
                stop_tx.send_replace(true);
            }
            if let Some(handle) = task_guard.take() {
                handle.abort();
                let _ = tokio::time::timeout(Duration::from_millis(500), handle).await;
            }
            return;
        }
        let mcp_cfg: McpServerConfig = self.config_store.plugin_config("mcp-server");
        if !mcp_cfg.enabled {
            if let Some(stop_tx) = self.mcp_stop_tx.lock().await.take() {
                stop_tx.send_replace(true);
            }
            if let Some(handle) = task_guard.take() {
                let abort_handle = handle.abort_handle();
                if tokio::time::timeout(Duration::from_millis(500), handle)
                    .await
                    .is_err()
                {
                    abort_handle.abort();
                }
            }
            *self.mcp_bind_key.lock().await = None;
            *self.mcp_bound_addr.lock().await = None;
            self.send_notification(BackendNotification::McpServerStatus {
                bound_addr: None,
                error: None,
            });
            return;
        }

        let desired_key = (mcp_cfg.hostname.trim().to_ascii_lowercase(), mcp_cfg.port);
        let cur_key = self.mcp_bind_key.lock().await.clone();
        let still_running = task_guard.as_ref().is_some_and(|h| !h.is_finished());
        if still_running && cur_key.as_ref() == Some(&desired_key) {
            // Skip rebind when only auth/secret changed (auth reads config dynamically per request).
            let store = self.config_store.clone();
            let _ = tokio::task::spawn_blocking(move || mcp_server::ensure_mcp_secret(&store)).await;
            if let Some(addr) = *self.mcp_bound_addr.lock().await {
                self.send_notification(BackendNotification::McpServerStatus {
                    bound_addr: Some(addr),
                    error: None,
                });
            }
            return;
        }

        if let Some(stop_tx) = self.mcp_stop_tx.lock().await.take() {
            stop_tx.send_replace(true);
        }
        if let Some(handle) = task_guard.take() {
            let abort_handle = handle.abort_handle();
            if tokio::time::timeout(Duration::from_millis(500), handle)
                .await
                .is_err()
            {
                abort_handle.abort();
            }
        }
        *self.mcp_bind_key.lock().await = None;
        *self.mcp_bound_addr.lock().await = None;

        let store = self.config_store.clone();
        let _ = tokio::task::spawn_blocking(move || mcp_server::ensure_mcp_secret(&store)).await;
        if *self.shutdown_tx.borrow() {
            return;
        }
        let mcp_cfg: McpServerConfig = self.config_store.plugin_config("mcp-server");

        let state = McpState::new(
            self.player.clone(),
            self.config_store.clone(),
            self.cmd_tx.clone(),
            self.http.clone(),
            self.lyrics.clone(),
            Arc::clone(&self.history),
            Arc::clone(&self.bridge_rpc),
        );

        match mcp_server::bind_listener(&mcp_cfg).await {
            Ok((listener, addr)) => {
                if *self.shutdown_tx.borrow() {
                    drop(listener);
                    return;
                }
                let (stop_tx, stop_rx) = watch::channel(false);
                *self.mcp_stop_tx.lock().await = Some(stop_tx);
                *self.mcp_bind_key.lock().await = Some(desired_key);
                *self.mcp_bound_addr.lock().await = Some(addr);
                self.send_notification(BackendNotification::McpServerStatus {
                    bound_addr: Some(addr),
                    error: None,
                });
                let handle = tokio::spawn(async move {
                    if let Err(e) = mcp_server::serve_with_listener_graceful(listener, state, stop_rx).await {
                        warn!("MCP server stopped: {}", e);
                    }
                });
                *task_guard = Some(handle);
                // Re-check shutdown right after storing handle so concurrent shutdown never leaks it.
                if *self.shutdown_tx.borrow() {
                    if let Some(stx) = self.mcp_stop_tx.lock().await.take() {
                        stx.send_replace(true);
                    }
                    if let Some(h) = task_guard.take() {
                        let abort_h = h.abort_handle();
                        if tokio::time::timeout(Duration::from_millis(500), h).await.is_err() {
                            abort_h.abort();
                        }
                    }
                }
            }
            Err(e) => {
                warn!("Failed to start MCP server: {}", e);
                self.send_notification(BackendNotification::McpServerStatus {
                    bound_addr: None,
                    error: Some(e.to_string()),
                });
            }
        }
    }

    pub async fn reconcile_api_server(&self) {
        let mut task_guard = self.api_task.lock().await;
        if *self.shutdown_tx.borrow() {
            if let Some(stop_tx) = self.api_stop_tx.lock().await.take() {
                stop_tx.send_replace(true);
            }
            if let Some(handle) = task_guard.take() {
                handle.abort();
                let _ = tokio::time::timeout(Duration::from_millis(500), handle).await;
            }
            return;
        }
        let api_cfg: ApiServerConfig = self.config_store.plugin_config("api-server");
        if !api_cfg.enabled && !self.force_api_server {
            if let Some(stop_tx) = self.api_stop_tx.lock().await.take() {
                stop_tx.send_replace(true);
            }
            if let Some(handle) = task_guard.take() {
                let abort_handle = handle.abort_handle();
                if tokio::time::timeout(Duration::from_millis(500), handle)
                    .await
                    .is_err()
                {
                    abort_handle.abort();
                }
            }
            *self.api_bind_key.lock().await = None;
            *self.api_bound_addr.lock().await = None;
            self.send_notification(BackendNotification::ApiServerStatus {
                bound_addr: None,
                error: None,
            });
            return;
        }

        let desired_key = (api_cfg.hostname.trim().to_ascii_lowercase(), api_cfg.port);
        let cur_key = self.api_bind_key.lock().await.clone();
        let still_running = task_guard.as_ref().is_some_and(|h| !h.is_finished());
        if still_running && cur_key.as_ref() == Some(&desired_key) {
            let store = self.config_store.clone();
            let _ = tokio::task::spawn_blocking(move || api_server::ensure_secret(&store)).await;
            if let Some(addr) = *self.api_bound_addr.lock().await {
                self.send_notification(BackendNotification::ApiServerStatus {
                    bound_addr: Some(addr),
                    error: None,
                });
            }
            return;
        }

        if let Some(stop_tx) = self.api_stop_tx.lock().await.take() {
            stop_tx.send_replace(true);
        }
        if let Some(handle) = task_guard.take() {
            let abort_handle = handle.abort_handle();
            if tokio::time::timeout(Duration::from_millis(500), handle)
                .await
                .is_err()
            {
                abort_handle.abort();
            }
        }
        *self.api_bind_key.lock().await = None;
        *self.api_bound_addr.lock().await = None;

        let store = self.config_store.clone();
        let _ = tokio::task::spawn_blocking(move || api_server::ensure_secret(&store)).await;
        if *self.shutdown_tx.borrow() {
            return;
        }
        let api_cfg: ApiServerConfig = self.config_store.plugin_config("api-server");

        let state = ApiState {
            player: self.player.clone(),
            config_store: self.config_store.clone(),
            cmd_tx: self.cmd_tx.clone(),
        };
        let headless = self.bridge_rpc.is_headless();

        match api_server::bind_listener(&api_cfg).await {
            Ok((listener, addr)) => {
                if *self.shutdown_tx.borrow() {
                    drop(listener);
                    return;
                }
                let (stop_tx, stop_rx) = watch::channel(false);
                *self.api_stop_tx.lock().await = Some(stop_tx);
                *self.api_bind_key.lock().await = Some(desired_key);
                *self.api_bound_addr.lock().await = Some(addr);
                self.send_notification(BackendNotification::ApiServerStatus {
                    bound_addr: Some(addr),
                    error: None,
                });
                let handle = tokio::spawn(async move {
                    if let Err(e) =
                        api_server::serve_with_listener_graceful(listener, state, headless, stop_rx).await
                    {
                        warn!("API server stopped: {}", e);
                    }
                });
                *task_guard = Some(handle);
                // Re-check shutdown right after storing handle so concurrent shutdown never leaks it.
                if *self.shutdown_tx.borrow() {
                    if let Some(stx) = self.api_stop_tx.lock().await.take() {
                        stx.send_replace(true);
                    }
                    if let Some(h) = task_guard.take() {
                        let abort_h = h.abort_handle();
                        if tokio::time::timeout(Duration::from_millis(500), h).await.is_err() {
                            abort_h.abort();
                        }
                    }
                }
            }
            Err(e) => {
                warn!("Failed to start API server: {}", e);
                self.send_notification(BackendNotification::ApiServerStatus {
                    bound_addr: None,
                    error: Some(e.to_string()),
                });
            }
        }
    }

    pub async fn lookup_sponsorblock(&self, video_id: String) {
        let cfg: SponsorBlockConfig = self.config_store.plugin_config("sponsorblock");
        if !cfg.enabled {
            return;
        }
        match self.sponsorblock.fetch_segments(&video_id, &cfg).await {
            Ok(segments) => {
                self.send_notification(BackendNotification::SponsorBlockSegments {
                    video_id,
                    segments,
                });
            }
            Err(e) => {
                warn!("SponsorBlock lookup failed: {}", e);
            }
        }
    }

    pub async fn lookup_lyrics(
        &self,
        video_id: String,
        title: String,
        artist: String,
        album: Option<String>,
        duration: f64,
        source_override: Option<String>,
    ) {
        let mut cfg: SyncedLyricsConfig = self.config_store.plugin_config("synced-lyrics");
        if !cfg.enabled {
            return;
        }
        if let Some(src) = source_override.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            cfg.source = src;
        }
        match self
            .lyrics
            .fetch_lyrics(
                &video_id,
                &title,
                &artist,
                album.as_deref(),
                duration,
                &cfg,
            )
            .await
        {
            Ok(res) => {
                self.send_notification(BackendNotification::LyricsLoaded(res));
            }
            Err(e) => {
                warn!("SyncedLyrics lookup failed: {}", e);
                self.send_notification(BackendNotification::LyricsLoaded(LyricsResult {
                    video_id,
                    synced: false,
                    lines: Vec::new(),
                    plain_lyrics: None,
                    source: Some(format!("error:{e}")),
                }));
            }
        }
    }

    pub async fn download_song(&self, video_id: String, title: String, artist: String) {
        let cfg: DownloaderConfig = self.config_store.plugin_config("downloader");
        if !cfg.enabled {
            let lang = self.current_lang();
            self.send_notification(BackendNotification::DownloadFinished {
                video_id,
                ok: false,
                message: tr(lang, "toast.download_failed").to_string(),
            });
            return;
        }
        let (cancel_tx, cancel_rx) = watch::channel(false);
        {
            let mut active = self.active_downloads.lock().await;
            if active.contains_key(&video_id) {
                let lang = self.current_lang();
                self.send_notification(BackendNotification::Toast {
                    message: tr(lang, "toast.download_started").to_string(),
                    duration_ms: 1800,
                });
                return;
            }
            active.insert(video_id.clone(), cancel_tx);
        }

        let notify_tx = self.notify_tx.clone();
        let vid_prog = video_id.clone();
        let title_prog = title.clone();
        let proxy_url = self.config_store.read_with(|c| {
            if c.is_plugin_enabled("auth-proxy-adapter") {
                let p_cfg: proxy::AuthProxyConfig = c.plugin_config("auth-proxy-adapter");
                if !p_cfg.proxy.trim().is_empty() {
                    return Some(p_cfg.proxy.trim().to_string());
                }
            }
            if !c.options.proxy.trim().is_empty() {
                Some(c.options.proxy.trim().to_string())
            } else {
                None
            }
        });
        let res = downloader::download_with_yt_dlp_progress_proxied(
            &video_id,
            &title,
            &artist,
            &cfg,
            proxy_url.as_deref(),
            cancel_rx,
            move |percent, status| {
                let _ = notify_tx.try_send(BackendNotification::DownloadProgress {
                    video_id: vid_prog.clone(),
                    title: title_prog.clone(),
                    percent,
                    status: status.to_string(),
                });
            },
        )
        .await;

        self.active_downloads.lock().await.remove(&video_id);
        match res {
            Ok(path) => {
                let lang = self.current_lang();
                self.send_notification(BackendNotification::DownloadFinished {
                    video_id,
                    ok: true,
                    message: format!("{}: {}", tr(lang, "toast.download_complete"), path.display()),
                });
            }
            Err(e) => {
                let lang = self.current_lang();
                let msg = if e == "Download cancelled" {
                    tr(lang, "toast.download_cancelled").to_string()
                } else {
                    format!("{}: {e}", tr(lang, "toast.download_failed"))
                };
                self.send_notification(BackendNotification::DownloadFinished {
                    video_id,
                    ok: false,
                    message: msg,
                });
            }
        }
    }

    pub async fn cancel_download(&self, video_id: &str) {
        if let Some(tx) = self.active_downloads.lock().await.get(video_id) {
            let _ = tx.send(true);
        }
    }

    pub async fn start_lastfm_auth(&self) {
        let lang = self.current_lang();
        let scrob_cfg: ScrobblerConfig = self.config_store.plugin_config("scrobbler");
        let lfm: LastFmConfig = scrob_cfg.scrobblers.lastfm;
        let client = ScrobblerClient::from_strict_client(self.http.clone());
        match client.fetch_lastfm_auth_token(&lfm).await {
            Ok(token) => {
                let url = ScrobblerClient::lastfm_auth_url_for_root(
                    &lfm.api_key,
                    &token,
                    &lfm.api_root,
                );
                *self.pending_lastfm_token.lock().await = Some(token);
                let open_res = tokio::task::spawn_blocking(move || open::that(&url)).await;
                match open_res {
                    Ok(Ok(())) => {
                        self.send_notification(BackendNotification::Toast {
                            message: tr(lang, "toast.lastfm_open_browser").to_string(),
                            duration_ms: 4500,
                        });
                    }
                    Ok(Err(e)) => {
                        self.send_notification(BackendNotification::Toast {
                            message: format!("{}: {e}", tr(lang, "toast.lastfm_failed")),
                            duration_ms: 3500,
                        });
                    }
                    Err(e) => {
                        self.send_notification(BackendNotification::Toast {
                            message: format!("{}: {e}", tr(lang, "toast.lastfm_failed")),
                            duration_ms: 3500,
                        });
                    }
                }
            }
            Err(e) => {
                self.send_notification(BackendNotification::ScrobbleStatus {
                    ok: false,
                    message: e.clone(),
                });
                self.send_notification(BackendNotification::Toast {
                    message: e,
                    duration_ms: 3500,
                });
            }
        }
    }

    pub async fn finish_lastfm_auth(&self) -> bool {
        let lang = self.current_lang();
        let Some(token) = self.pending_lastfm_token.lock().await.clone() else {
            self.send_notification(BackendNotification::Toast {
                message: tr(lang, "toast.lastfm_open_browser").to_string(),
                duration_ms: 3000,
            });
            return false;
        };
        let scrob_cfg: ScrobblerConfig = self.config_store.plugin_config("scrobbler");
        let lfm = scrob_cfg.scrobblers.lastfm;
        let client = ScrobblerClient::from_strict_client(self.http.clone());
        match client.exchange_lastfm_session(&lfm, &token).await {
            Ok(session_key) => {
                *self.pending_lastfm_token.lock().await = None;
                let store = self.config_store.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    store.update(|c| {
                        c.merge_plugin_patch(
                            "scrobbler",
                            &serde_json::json!({
                                "scrobblers": {
                                    "lastfm": {
                                        "enabled": true,
                                        "sessionKey": session_key
                                    }
                                }
                            }),
                        );
                    });
                })
                .await;
                let msg = tr(lang, "toast.lastfm_connected").to_string();
                self.send_notification(BackendNotification::ScrobbleStatus {
                    ok: true,
                    message: msg.clone(),
                });
                self.send_notification(BackendNotification::Toast {
                    message: msg,
                    duration_ms: 3000,
                });
                true
            }
            Err(e) => {
                self.send_notification(BackendNotification::ScrobbleStatus {
                    ok: false,
                    message: e.clone(),
                });
                self.send_notification(BackendNotification::Toast {
                    message: e,
                    duration_ms: 3500,
                });
                false
            }
        }
    }

    pub async fn query_history(&self, query: Option<String>, limit: Option<usize>) {
        let store = self.history.lock().await;
        let (entries, total) = store.query(query.as_deref(), limit.unwrap_or(100));
        self.send_notification(BackendNotification::HistoryData { entries, total });
    }

    pub async fn export_history_content(&self, format: &str) -> (&'static str, String) {
        let store = self.history.lock().await;
        match format.to_ascii_lowercase().as_str() {
            "csv" => ("csv", store.export_csv()),
            "m3u" => ("m3u", store.export_m3u()),
            _ => ("json", store.export_json()),
        }
    }

    pub async fn clear_history(&self) {
        {
            let mut store = self.history.lock().await;
            store.clear_in_memory();
        }
        self.history_gen.fetch_add(1, Ordering::AcqRel);
        self.history_dirty.store(true, Ordering::Release);
        self.history_flush_notify.notify_one();
        self.send_notification(BackendNotification::HistoryData {
            entries: Vec::new(),
            total: 0,
        });
    }

    fn build_updater_http_client(&self, timeout: Duration) -> Result<reqwest::Client, String> {
        let proxy_url = self.config_store.read_with(|cfg| {
            if cfg.is_plugin_enabled("auth-proxy-adapter") {
                let p: proxy::AuthProxyConfig = cfg.plugin_config("auth-proxy-adapter");
                if !p.proxy.trim().is_empty() {
                    return Some(p.proxy);
                }
            }
            if !cfg.options.proxy.trim().is_empty() {
                Some(cfg.options.proxy.clone())
            } else {
                None
            }
        });
        let make_builder = || {
            reqwest::Client::builder()
                .user_agent(concat!("ripepear/", env!("CARGO_PKG_VERSION")))
                .redirect(crate::updater::build_updater_redirect_policy())
                .timeout(timeout)
        };
        if let Some(normalized) = proxy_url.as_deref().and_then(proxy::normalize_proxy_url) {
            let (safe_label, _) = crate::security::redact_proxy_url(&normalized);
            let proxy = reqwest::Proxy::all(&normalized)
                .map_err(|e| format!("Invalid configured proxy '{safe_label}' for update: {e}"))?;
            return make_builder()
                .proxy(proxy)
                .build()
                .map_err(|e| format!("Failed to build update client for proxy '{safe_label}': {e}"));
        }
        make_builder()
            .build()
            .or_else(|_| make_builder().no_proxy().build())
            .map_err(|e| format!("Failed to construct restricted HTTP client for update: {e}"))
    }

    pub async fn check_for_updates(&self, manual: bool) {
        let lang = self.current_lang();
        if manual {
            self.send_notification(BackendNotification::UpdateStatus {
                checking: true,
                available: None,
                error: None,
                manual: true,
            });
        }
        let check_http = match self.build_updater_http_client(Duration::from_secs(12)) {
            Ok(c) => c,
            Err(e) => {
                self.send_notification(BackendNotification::UpdateStatus {
                    checking: false,
                    available: None,
                    error: Some(e.clone()),
                    manual,
                });
                if manual {
                    self.send_notification(BackendNotification::Toast {
                        message: e,
                        duration_ms: 3500,
                    });
                }
                return;
            }
        };
        match crate::updater::check_latest_release(&check_http, env!("CARGO_PKG_VERSION")).await {
            Ok(Some(info)) => {
                *self.cached_update.lock().await = Some(info.clone());
                self.send_notification(BackendNotification::UpdateStatus {
                    checking: false,
                    available: Some(info),
                    error: None,
                    manual,
                });
            }
            Ok(None) => {
                *self.cached_update.lock().await = None;
                self.send_notification(BackendNotification::UpdateStatus {
                    checking: false,
                    available: None,
                    error: None,
                    manual,
                });
                if manual {
                    self.send_notification(BackendNotification::Toast {
                        message: format!(
                            "{} (v{})",
                            tr(lang, "toast.update_none"),
                            env!("CARGO_PKG_VERSION")
                        ),
                        duration_ms: 2800,
                    });
                }
            }
            Err(e) => {
                self.send_notification(BackendNotification::UpdateStatus {
                    checking: false,
                    available: None,
                    error: Some(e.clone()),
                    manual,
                });
                if manual {
                    self.send_notification(BackendNotification::Toast {
                        message: e,
                        duration_ms: 3500,
                    });
                }
            }
        }
    }

    pub async fn install_cached_update(&self) {
        let lang = self.current_lang();
        let Some(info) = self.cached_update.lock().await.clone() else {
            self.send_notification(BackendNotification::Toast {
                message: tr(lang, "toast.update_no_cached").to_string(),
                duration_ms: 3500,
            });
            return;
        };
        self.send_notification(BackendNotification::Toast {
            message: tr(lang, "toast.update_downloading").to_string(),
            duration_ms: 10000,
        });
        let updater_http = match self.build_updater_http_client(Duration::from_secs(120)) {
            Ok(client) => client,
            Err(msg) => {
                self.send_notification(BackendNotification::UpdateStatus {
                    checking: false,
                    available: None,
                    error: Some(msg.clone()),
                    manual: true,
                });
                self.send_notification(BackendNotification::Toast {
                    message: format!("{}: {msg}", tr(lang, "toast.update_failed")),
                    duration_ms: 4000,
                });
                return;
            }
        };
        match crate::updater::download_and_stage_update_verified(&updater_http, &info).await {
            Ok(exe_path) => {
                self.send_notification(BackendNotification::RestartForUpdate(exe_path));
            }
            Err(e) => {
                self.send_notification(BackendNotification::UpdateStatus {
                    checking: false,
                    available: None,
                    error: Some(e.clone()),
                    manual: true,
                });
                self.send_notification(BackendNotification::Toast {
                    message: format!("{}: {e}", tr(lang, "toast.update_failed")),
                    duration_ms: 4000,
                });
            }
        }
    }

    async fn run_event_loop(self: Arc<Self>, mut shutdown_rx: watch::Receiver<bool>) {
        let mut rx = self.player.subscribe();
        let scrobbler_client = Arc::new(ScrobblerClient::from_strict_client(self.http.clone()));
        let scrobble_tracker = Arc::new(tokio::sync::Mutex::new(ScrobbleTracker::default()));
        let mut history_tracker = HistoryTracker::default();
        let mut ap_state = AutoPauseState::default();
        let mut was_paused = true;

        // Offload slow external I/O (Notifications, Discord pipe, Tuna/Lumia HTTP) onto dedicated tasks
        // so the central event loop never stalls auto-pause, scrobbling, history, or shutdown.
        let (discord_tx, mut discord_rx) =
            watch::channel::<Option<(Option<SongInfo>, bool, f64, DiscordPluginConfig)>>(None);
        let (notif_tx, mut notif_rx) =
            mpsc::channel::<(SongInfo, NotificationsConfig, bool, &'static str)>(4);
        let (tuna_tx, mut tuna_rx) =
            watch::channel::<Option<(SongInfo, bool, f64, TunaObsConfig)>>(None);
        let (lumia_tx, mut lumia_rx) =
            watch::channel::<Option<(SongInfo, bool, LumiaStreamConfig)>>(None);

        let discord_connected = Arc::new(AtomicBool::new(false));
        let discord_connected_worker = Arc::clone(&discord_connected);
        let mut disc_shutdown = self.shutdown_tx.subscribe();
        let discord_worker = tokio::spawn(async move {
            let mut client = DiscordClient::new();
            let mut last_cfg = DiscordPluginConfig::default();
            loop {
                tokio::select! {
                    _ = disc_shutdown.changed() => {
                        if *disc_shutdown.borrow() {
                            if client.is_connected() {
                                let _ = client.send_activity(None, false, 0.0, &last_cfg).await;
                                client.disconnect();
                            }
                            discord_connected_worker.store(false, Ordering::Release);
                            break;
                        }
                    }
                    changed = discord_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        let next = discord_rx.borrow_and_update().clone();
                        if let Some((song_opt, playing, elapsed, cfg)) = next {
                            last_cfg = cfg.clone();
                            if !cfg.enabled {
                                if client.is_connected() {
                                    let _ = client.send_activity(None, false, 0.0, &cfg).await;
                                    client.disconnect();
                                }
                            } else {
                                let _ = client.send_activity(song_opt.as_ref(), playing, elapsed, &cfg).await;
                            }
                            discord_connected_worker.store(client.is_connected(), Ordering::Release);
                        }
                    }
                }
            }
        });

        let notif_http = self.http.clone();
        let notif_cmd_tx = self.cmd_tx.clone();
        let notif_cache_dir = self.config_store.config_dir().to_path_buf();
        let mut notif_shutdown = self.shutdown_tx.subscribe();
        let notif_worker = tokio::spawn(async move {
            let mut notifier = NotificationDispatcher::with_cache_dir(notif_cache_dir);
            loop {
                tokio::select! {
                    _ = notif_shutdown.changed() => {
                        if *notif_shutdown.borrow() {
                            break;
                        }
                    }
                    Some((song, cfg, force, next_label)) = notif_rx.recv() => {
                        notifier.notify_track(&song, &cfg, &notif_http, &notif_cmd_tx, force, next_label).await;
                    }
                }
            }
        });

        let tuna_http = self.loopback_http.clone();
        let mut tuna_shutdown = self.shutdown_tx.subscribe();
        let tuna_worker = tokio::spawn(async move {
            let mut failures: u32 = 0;
            let mut skip_until: Option<tokio::time::Instant> = None;
            let mut last_target: Option<(String, u16)> = None;
            loop {
                tokio::select! {
                    _ = tuna_shutdown.changed() => {
                        if *tuna_shutdown.borrow() {
                            break;
                        }
                    }
                    changed = tuna_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        let next = tuna_rx.borrow_and_update().clone();
                        if let Some((song, playing, elapsed, cfg)) = next {
                            let target = (cfg.host.trim().to_string(), cfg.port);
                            if last_target.as_ref() != Some(&target) {
                                failures = 0;
                                skip_until = None;
                                last_target = Some(target);
                            }
                            if cfg.enabled
                                && skip_until.is_none_or(|t| tokio::time::Instant::now() >= t)
                            {
                                let ok = integrations::push_tuna_obs(&tuna_http, &cfg, &song, playing, elapsed).await;
                                update_integration_backoff(ok, &mut failures, &mut skip_until);
                            }
                        }
                    }
                }
            }
        });

        let lumia_http = self.loopback_http.clone();
        let mut lumia_shutdown = self.shutdown_tx.subscribe();
        let lumia_worker = tokio::spawn(async move {
            let mut failures: u32 = 0;
            let mut skip_until: Option<tokio::time::Instant> = None;
            let mut last_target: Option<String> = None;
            loop {
                tokio::select! {
                    _ = lumia_shutdown.changed() => {
                        if *lumia_shutdown.borrow() {
                            break;
                        }
                    }
                    changed = lumia_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        let next = lumia_rx.borrow_and_update().clone();
                        if let Some((song, playing, cfg)) = next {
                            let target = cfg.endpoint.trim().to_string();
                            if last_target.as_ref() != Some(&target) {
                                failures = 0;
                                skip_until = None;
                                last_target = Some(target);
                            }
                            if cfg.enabled
                                && skip_until.is_none_or(|t| tokio::time::Instant::now() >= t)
                            {
                                let ok = integrations::push_lumiastream(&lumia_http, &cfg, &song, playing).await;
                                update_integration_backoff(ok, &mut failures, &mut skip_until);
                            }
                        }
                    }
                }
            }
        });

        let (session_tx, mut session_rx) = mpsc::channel::<SessionEvent>(16);
        let _session_guard = if !self.smoke_mode {
            auto_pause::start_windows_session_monitor(session_tx)
        } else {
            None
        };

        let mut paused_since: Option<tokio::time::Instant> = None;
        let mut paused_timed_out = false;
        let mut last_reported_pos: Option<f64> = None;
        let mut last_tuna_push: Option<tokio::time::Instant> = None;
        let mut discord_tick = tokio::time::interval(Duration::from_secs(5));
        discord_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut mic_tick = tokio::time::interval(Duration::from_secs(3));
        mic_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        let load_hot_cfg = |store: &ConfigStore, smoke_mode: bool| {
            store.read_with(|c| {
                let ap_cfg: AutoPauseConfig = c.plugin_config("auto-pause");
                (
                    !smoke_mode && c.is_plugin_enabled("discord"),
                    !smoke_mode && ap_cfg.enabled && ap_cfg.pause_on_mic_active,
                    ap_cfg.enabled,
                    c.plugin_config::<ScrobblerConfig>("scrobbler"),
                    c.plugin_config::<LocalHistoryConfig>("local-history"),
                    c.plugin_config::<DiscordPluginConfig>("discord"),
                    c.plugin_config::<TunaObsConfig>("tuna-obs"),
                    c.plugin_config::<LumiaStreamConfig>("lumiastream"),
                    Language::from_opt(c.options.language.as_deref()),
                )
            })
        };
        let mut cached_cfg_version = self.config_store.version();
        let (
            mut disc_enabled,
            mut mic_poll_active,
            _ap_enabled,
            mut scrob_cfg,
            mut hist_cfg,
            mut cached_disc_cfg,
            mut tuna_cfg_hot,
            mut lumia_cfg_hot,
            mut lang,
        ) = load_hot_cfg(&self.config_store, self.smoke_mode);
        let mut cached_song = self.player.current_song().await;

        loop {
            let cur_cfg_version = self.config_store.version();
            if cur_cfg_version != cached_cfg_version {
                let ap_enabled;
                (
                    disc_enabled,
                    mic_poll_active,
                    ap_enabled,
                    scrob_cfg,
                    hist_cfg,
                    cached_disc_cfg,
                    tuna_cfg_hot,
                    lumia_cfg_hot,
                    lang,
                ) = load_hot_cfg(&self.config_store, self.smoke_mode);
                cached_cfg_version = cur_cfg_version;
                if !mic_poll_active {
                    ap_state.paused_by_mic = false;
                }
                if !ap_enabled {
                    ap_state.paused_by_lock = false;
                }
            }

            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                _ = self.config_notify.notified() => {
                    let prev_tuna = tuna_cfg_hot.clone();
                    let prev_lumia = lumia_cfg_hot.clone();
                    let ap_enabled;
                    (
                        disc_enabled,
                        mic_poll_active,
                        ap_enabled,
                        scrob_cfg,
                        hist_cfg,
                        cached_disc_cfg,
                        tuna_cfg_hot,
                        lumia_cfg_hot,
                        lang,
                    ) = load_hot_cfg(&self.config_store, self.smoke_mode);
                    cached_cfg_version = self.config_store.version();
                    if !mic_poll_active {
                        ap_state.paused_by_mic = false;
                    }
                    if !ap_enabled {
                        ap_state.paused_by_lock = false;
                    }
                    if !self.config_store.get().is_plugin_enabled("downloader") {
                        let active = self.active_downloads.lock().await;
                        for tx in active.values() {
                            let _ = tx.send(true);
                        }
                    }
                    if !cached_disc_cfg.enabled {
                        let _ = discord_tx.send(Some((None, false, 0.0, cached_disc_cfg.clone())));
                    } else if !self.smoke_mode {
                        let (playing, elapsed) = self.player.playback_status().await;
                        let _ = discord_tx.send(Some((cached_song.clone(), playing, elapsed, cached_disc_cfg.clone())));
                    }
                    if let Some(song) = cached_song.as_ref() {
                        let (playing, elapsed) = self.player.playback_status().await;
                        if tuna_cfg_hot.enabled
                            && (!prev_tuna.enabled
                                || prev_tuna.host != tuna_cfg_hot.host
                                || prev_tuna.port != tuna_cfg_hot.port)
                        {
                            last_tuna_push = Some(tokio::time::Instant::now());
                            let _ = tuna_tx.send(Some((song.clone(), playing, elapsed, tuna_cfg_hot.clone())));
                        }
                        if lumia_cfg_hot.enabled
                            && (!prev_lumia.enabled
                                || prev_lumia.endpoint != lumia_cfg_hot.endpoint)
                        {
                            let _ = lumia_tx.send(Some((song.clone(), playing, lumia_cfg_hot.clone())));
                        }
                    }
                }
                Some(sev) = session_rx.recv() => {
                    let ap_cfg: AutoPauseConfig = self.config_store.plugin_config("auto-pause");
                    let playing = self.player.is_playing().await;
                    let cmd = match sev {
                        SessionEvent::LockedOrSuspended => ap_state.on_session_lock(playing, &ap_cfg),
                        SessionEvent::Unlocked => ap_state.on_session_unlock(playing, &ap_cfg),
                    };
                    if let Some(c) = cmd {
                        let _ = self.cmd_tx.try_send(c);
                    }
                }
                _ = mic_tick.tick(), if mic_poll_active => {
                    let playing = self.player.is_playing().await;
                    if playing || ap_state.paused_by_mic {
                        let ap_cfg: AutoPauseConfig = self.config_store.plugin_config("auto-pause");
                        let mic_active = tokio::task::spawn_blocking(auto_pause::is_any_microphone_active)
                            .await
                            .unwrap_or(false);
                        if let Some(c) = ap_state.on_mic_state(mic_active, playing, &ap_cfg) {
                            let _ = self.cmd_tx.try_send(c);
                        }
                    }
                }
                evt = rx.recv() => {
                    match evt {
                        Ok(PlayerEvent::VideoChanged { song }) => {
                            cached_song = Some((*song).clone());
                            paused_timed_out = false;
                            last_reported_pos = None;
                            let (notif_cfg, video_scrob_cfg, tuna_cfg, lumia_cfg) =
                                self.config_store.read_with(|c| {
                                    (
                                        c.plugin_config::<NotificationsConfig>("notifications"),
                                        c.plugin_config::<ScrobblerConfig>("scrobbler"),
                                        c.plugin_config::<TunaObsConfig>("tuna-obs"),
                                        c.plugin_config::<LumiaStreamConfig>("lumiastream"),
                                    )
                                });
                            let (playing, elapsed) = self.player.playback_status().await;
                            paused_since = if playing {
                                None
                            } else {
                                Some(tokio::time::Instant::now())
                            };

                            history_tracker.on_track_changed(&song);
                            // Always reset scrobble tracker on track change so re-enabling mid-track never skips.
                            scrobble_tracker
                                .lock()
                                .await
                                .on_track_changed_with_meta(&song.video_id, &song.title, &song.artist);

                            let focused = self.window_focused.load(Ordering::Relaxed);
                            if notif_cfg.enabled && !self.smoke_mode && !(notif_cfg.hide_when_focused && focused) {
                                let _ = notif_tx.try_send((*song.clone(), notif_cfg, false, tr(lang, "toast.next")));
                            }

                            if video_scrob_cfg.enabled
                                && scrobbler::has_scrobble_target(&video_scrob_cfg)
                                && scrobbler::should_scrobble_media(&song, &video_scrob_cfg)
                            {
                                let play_gen = {
                                    let mut tracker = scrobble_tracker.lock().await;
                                    tracker
                                        .mark_now_playing_needed()
                                        .then(|| tracker.play_generation())
                                };
                                if let Some(play_gen) = play_gen {
                                    let sc = Arc::clone(&scrobbler_client);
                                    let s = song.clone();
                                    let tracker = Arc::clone(&scrobble_tracker);
                                    tokio::spawn(async move {
                                        let ok = sc.send_now_playing(&s, &video_scrob_cfg).await;
                                        tracker.lock().await.confirm_now_playing(play_gen, ok);
                                    });
                                }
                            }

                            if cached_disc_cfg.enabled && !self.smoke_mode {
                                let _ = discord_tx.send(Some((Some(*song.clone()), playing, elapsed, cached_disc_cfg.clone())));
                            }

                            if tuna_cfg.enabled {
                                last_tuna_push = Some(tokio::time::Instant::now());
                                let _ = tuna_tx.send(Some((*song.clone(), playing, elapsed, tuna_cfg)));
                            }
                            if lumia_cfg.enabled {
                                let _ = lumia_tx.send(Some((*song.clone(), playing, lumia_cfg)));
                            }
                        }
                        Ok(PlayerEvent::MetadataUpdated { song }) => {
                            cached_song = Some((*song).clone());
                            let (playing, elapsed) = self.player.playback_status().await;
                            if scrob_cfg.enabled
                                && scrobbler::has_scrobble_target(&scrob_cfg)
                                && scrobbler::should_scrobble_media(&song, &scrob_cfg)
                            {
                                let play_gen = {
                                    let mut tracker = scrobble_tracker.lock().await;
                                    tracker
                                        .mark_now_playing_needed()
                                        .then(|| tracker.play_generation())
                                };
                                if let Some(play_gen) = play_gen {
                                    let sc = Arc::clone(&scrobbler_client);
                                    let s = song.clone();
                                    let sc_cfg = scrob_cfg.clone();
                                    let tracker = Arc::clone(&scrobble_tracker);
                                    tokio::spawn(async move {
                                        let ok = sc.send_now_playing(&s, &sc_cfg).await;
                                        tracker.lock().await.confirm_now_playing(play_gen, ok);
                                    });
                                }
                            }
                            if cached_disc_cfg.enabled && !self.smoke_mode {
                                let _ = discord_tx.send(Some((Some(*song.clone()), playing, elapsed, cached_disc_cfg.clone())));
                            }
                            if tuna_cfg_hot.enabled {
                                last_tuna_push = Some(tokio::time::Instant::now());
                                let _ = tuna_tx.send(Some((*song.clone(), playing, elapsed, tuna_cfg_hot.clone())));
                            }
                            if lumia_cfg_hot.enabled {
                                let _ = lumia_tx.send(Some((*song.clone(), playing, lumia_cfg_hot.clone())));
                            }
                        }
                        Ok(PlayerEvent::PlayerStateChanged { is_playing, position }) => {
                            let transitioned_to_play = is_playing && was_paused;
                            was_paused = !is_playing;
                            if is_playing {
                                paused_since = None;
                                paused_timed_out = false;
                                ap_state.on_manual_play();
                            } else if paused_since.is_none() && !paused_timed_out {
                                paused_since = Some(tokio::time::Instant::now());
                            }
                            if cached_song.is_none() {
                                cached_song = self.player.current_song().await;
                            }
                            if let Some(song) = cached_song.as_ref() {
                                let (notif_cfg, tuna_cfg, lumia_cfg) =
                                    self.config_store.read_with(|c| {
                                        (
                                            c.plugin_config::<NotificationsConfig>("notifications"),
                                            c.plugin_config::<TunaObsConfig>("tuna-obs"),
                                            c.plugin_config::<LumiaStreamConfig>("lumiastream"),
                                        )
                                    });
                                if transitioned_to_play {
                                    let focused = self.window_focused.load(Ordering::Relaxed);
                                    if notif_cfg.enabled
                                        && notif_cfg.unpause_notification
                                        && !self.smoke_mode
                                        && !(notif_cfg.hide_when_focused && focused)
                                    {
                                        let _ = notif_tx.try_send((song.clone(), notif_cfg, true, tr(lang, "toast.next")));
                                    }
                                }
                                if cached_disc_cfg.enabled && !self.smoke_mode {
                                    let _ = discord_tx.send(Some((Some(song.clone()), is_playing, position, cached_disc_cfg.clone())));
                                }
                                if tuna_cfg.enabled {
                                    let _ = tuna_tx.send(Some((song.clone(), is_playing, position, tuna_cfg)));
                                }
                                if lumia_cfg.enabled {
                                    let _ = lumia_tx.send(Some((song.clone(), is_playing, lumia_cfg)));
                                }
                            }
                        }
                        Ok(PlayerEvent::PositionChanged { position }) => {
                            let prev_pos = last_reported_pos;
                            if position.is_finite() {
                                last_reported_pos = Some(position);
                            }
                            let seeked_for_discord = position.is_finite()
                                && prev_pos.is_some_and(|p| (position - p).abs() > 5.0);
                            if !scrob_cfg.enabled
                                && !hist_cfg.enabled
                                && !tuna_cfg_hot.enabled
                                && !(seeked_for_discord && cached_disc_cfg.enabled && !self.smoke_mode)
                            {
                                continue;
                            }
                            if cached_song.is_none() {
                                cached_song = self.player.current_song().await;
                            }
                            if let Some(song) = cached_song.as_ref() {
                                if seeked_for_discord
                                    && cached_disc_cfg.enabled
                                    && !self.smoke_mode
                                {
                                    let (playing, _) = self.player.playback_status().await;
                                    if playing {
                                        let _ = discord_tx.send(Some((
                                            Some(song.clone()),
                                            true,
                                            position,
                                            cached_disc_cfg.clone(),
                                        )));
                                    }
                                }
                                if tuna_cfg_hot.enabled
                                    && last_tuna_push.is_none_or(|t| t.elapsed() >= Duration::from_millis(1500))
                                {
                                    let (playing, _) = self.player.playback_status().await;
                                    last_tuna_push = Some(tokio::time::Instant::now());
                                    let _ = tuna_tx.send(Some((song.clone(), playing, position, tuna_cfg_hot.clone())));
                                }
                                if scrob_cfg.enabled && scrobbler::has_scrobble_target(&scrob_cfg) {
                                    let (scrobbled, scrobble_gen) = {
                                        let mut tracker = scrobble_tracker.lock().await;
                                        let fired = tracker.on_position(position, song, &scrob_cfg);
                                        (fired, tracker.play_generation())
                                    };
                                    if scrobbler::should_scrobble_media(song, &scrob_cfg) {
                                        let play_gen = {
                                            let mut tracker = scrobble_tracker.lock().await;
                                            tracker
                                                .mark_now_playing_needed()
                                                .then(|| tracker.play_generation())
                                        };
                                        if let Some(play_gen) = play_gen {
                                            let sc = Arc::clone(&scrobbler_client);
                                            let s = Box::new(song.clone());
                                            let sc_cfg = scrob_cfg.clone();
                                            let tracker = Arc::clone(&scrobble_tracker);
                                            tokio::spawn(async move {
                                                let ok = sc.send_now_playing(&s, &sc_cfg).await;
                                                tracker.lock().await.confirm_now_playing(play_gen, ok);
                                            });
                                        }
                                    }
                                    if scrobbled {
                                        info!("Scrobbling '{}' by '{}'", song.title, song.artist);
                                        let play_gen = scrobble_gen;
                                        let (skip_lastfm, skip_listenbrainz) = {
                                            let tracker = scrobble_tracker.lock().await;
                                            (
                                                tracker.lastfm_scrobble_done(),
                                                tracker.listenbrainz_scrobble_done(),
                                            )
                                        };
                                        let sc = Arc::clone(&scrobbler_client);
                                        let s = Box::new(song.clone());
                                        let sc_cfg = scrob_cfg.clone();
                                        let ntx = self.notify_tx.clone();
                                        let tracker = Arc::clone(&scrobble_tracker);
                                        tokio::spawn(async move {
                                            let report = sc
                                                .send_scrobble_report(
                                                    &s,
                                                    &sc_cfg,
                                                    skip_lastfm,
                                                    skip_listenbrainz,
                                                )
                                                .await;
                                            let lastfm_ok = report.lastfm.as_ref().map(|(ok, _)| *ok);
                                            let listenbrainz_ok =
                                                report.listenbrainz.as_ref().map(|(ok, _)| *ok);
                                            tracker.lock().await.confirm_scrobble_report(
                                                play_gen,
                                                lastfm_ok,
                                                listenbrainz_ok,
                                            );
                                            if report.attempted() {
                                                let _ = ntx.try_send(BackendNotification::ScrobbleStatus {
                                                    ok: report.all_ok(),
                                                    message: report.summary(),
                                                });
                                            }
                                        });
                                    }
                                }
                                if hist_cfg.enabled && history_tracker.on_position(position, song, &hist_cfg) {
                                    let entry = HistoryEntry::from_song(song);
                                    let max_entries = hist_cfg.max_entries;
                                    {
                                        let mut store = self.history.lock().await;
                                        store.record_in_memory(entry, max_entries);
                                    }
                                    self.history_dirty.store(true, Ordering::Release);
                                    self.history_flush_notify.notify_one();
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
                _ = discord_tick.tick(), if disc_enabled => {
                    if cached_disc_cfg.activity_timeout_enabled
                        && let Some(paused_at) = paused_since
                        && paused_at.elapsed().as_millis() as u64 >= cached_disc_cfg.activity_timeout_time
                    {
                        let _ = discord_tx.send(Some((None, false, 0.0, cached_disc_cfg.clone())));
                        paused_since = None;
                        paused_timed_out = true;
                        continue;
                    }
                    if cached_disc_cfg.auto_reconnect
                        && !paused_timed_out
                        && !discord_connected.load(Ordering::Acquire)
                        && let Some(song) = cached_song.as_ref()
                    {
                        let (playing, elapsed) = self.player.playback_status().await;
                        let _ = discord_tx.send(Some((Some(song.clone()), playing, elapsed, cached_disc_cfg.clone())));
                    }
                }
            }
        }

        let discord_abort = discord_worker.abort_handle();
        if tokio::time::timeout(Duration::from_millis(500), discord_worker)
            .await
            .is_err()
        {
            discord_abort.abort();
        }
        notif_worker.abort();
        tuna_worker.abort();
        lumia_worker.abort();
    }
}

fn update_integration_backoff(
    ok: bool,
    failures: &mut u32,
    skip_until: &mut Option<tokio::time::Instant>,
) {
    if ok {
        *failures = 0;
        *skip_until = None;
    } else {
        *failures = failures.saturating_add(1);
        if *failures >= 3 {
            let secs = (5u64 << (*failures - 3).min(4)).min(60);
            *skip_until = Some(tokio::time::Instant::now() + Duration::from_secs(secs));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song_info::{MediaType, SongInfo};
    use tempfile::TempDir;

    #[tokio::test]
    async fn history_writer_flushes_recorded_entry_on_shutdown() {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        store.update(|c| {
            c.merge_plugin_patch(
                "local-history",
                &serde_json::json!({ "enabled": true, "minPlaySecs": 5 }),
            );
        });
        let player = SharedPlayerState::new();
        let (cmd_tx, _cmd_rx) = mpsc::channel(16);
        let (notify_tx, _notify_rx) = mpsc::channel(16);
        let mgr = PluginRuntimeManager::new(store, player.clone(), cmd_tx, notify_tx, true, false);
        mgr.start();

        let song = SongInfo {
            video_id: "hist_async_1".into(),
            title: "Async Track".into(),
            artist: "Test Artist".into(),
            song_duration: 180.0,
            media_type: MediaType::Audio,
            ..Default::default()
        };
        let _ = player.update_song(song).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        for pos in [1.0, 3.0, 5.0, 7.0] {
            player.update_position(pos).await;
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        // Shutdown immediately (well inside 2s debounce window) must flush history.json
        mgr.shutdown().await;

        let history_path = tmp.path().join("history.json");
        assert!(history_path.exists(), "history.json must be flushed on shutdown");
        let reloaded = HistoryStore::load(&history_path);
        let (items, total) = reloaded.query(None, 10);
        assert_eq!(total, 1);
        assert_eq!(items[0].video_id, "hist_async_1");
    }
}
