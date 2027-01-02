use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::config::ConfigStore;
use crate::ipc::PlayerControlCommand;
use crate::plugins::registry;
use crate::song_info::{RepeatMode, SharedPlayerState};

pub const API_VERSION: &str = "v1";
pub const LEGACY_DEFAULT_SECRET: &str = "pear-desktop-rs-secret";
pub const MAX_AUTHORIZED_CLIENTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AuthStrategy {
    #[default]
    AuthAtFirst,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ApiServerConfig {
    pub enabled: bool,
    pub hostname: String,
    pub port: u16,
    pub auth_strategy: AuthStrategy,
    pub secret: String,
    pub authorized_clients: Vec<String>,
}

impl Default for ApiServerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hostname: "127.0.0.1".to_string(),
            port: 26538,
            auth_strategy: AuthStrategy::AuthAtFirst,
            secret: String::new(),
            authorized_clients: Vec::new(),
        }
    }
}

fn generate_random_secret_hex() -> String {
    crate::security::generate_random_hex(32)
}

pub fn ensure_secret(config_store: &ConfigStore) -> String {
    if config_store.has_preserved_dpapi_blob("plugins.api-server.secret") {
        warn!("API server secret could not be decrypted from DPAPI; refusing to overwrite preserved blob");
        return String::new();
    }
    let cur: ApiServerConfig = config_store.plugin_config("api-server");
    if !cur.secret.trim().is_empty() && cur.secret != LEGACY_DEFAULT_SECRET {
        return cur.secret;
    }
    config_store.update(|cfg| {
        let mut api_cfg: ApiServerConfig = cfg.plugin_config("api-server");
        if api_cfg.secret.trim().is_empty() || api_cfg.secret == LEGACY_DEFAULT_SECRET {
            api_cfg.secret = generate_random_secret_hex();
            cfg.set_plugin_config("api-server", &api_cfg);
        }
        api_cfg.secret
    })
}

/// Registers `client_id` in `authorized_clients` (enforcing `MAX_AUTHORIZED_CLIENTS`) and returns its Bearer token.
pub fn register_client_and_issue_token(
    store: &ConfigStore,
    client_id: &str,
) -> Result<String, StatusCode> {
    let trimmed = client_id.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let secret = ensure_secret(store);
    if secret.trim().is_empty() {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    store.update_if(|cfg| {
        let mut api_cfg: ApiServerConfig = cfg.plugin_config("api-server");
        let mut dirty = false;
        if api_cfg.secret.trim().is_empty() || api_cfg.secret == LEGACY_DEFAULT_SECRET {
            api_cfg.secret = secret.clone();
            dirty = true;
        }
        if !api_cfg.authorized_clients.iter().any(|c| c == trimmed) {
            if api_cfg.authorized_clients.len() >= MAX_AUTHORIZED_CLIENTS {
                return (false, Err(StatusCode::TOO_MANY_REQUESTS));
            }
            api_cfg.authorized_clients.push(trimmed.to_string());
            dirty = true;
        }
        if dirty {
            cfg.set_plugin_config("api-server", &api_cfg);
        }
        (dirty, Ok(issue_token(&api_cfg.secret, trimmed)))
    })
}

fn reject_browser_origin(headers: &HeaderMap) -> Result<(), StatusCode> {
    if headers.contains_key(axum::http::header::ORIGIN) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(())
}

async fn guard_host_and_origin(
    State(state): State<Arc<ApiState>>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let cfg: ApiServerConfig = state.config_store.plugin_config("api-server");
    let effective_host = if cfg.hostname.trim().is_empty() {
        "127.0.0.1"
    } else {
        cfg.hostname.as_str()
    };
    if crate::security::is_loopback_host(effective_host) {
        let mut hosts = req.headers().get_all(axum::http::header::HOST).iter();
        let Some(host_hdr) = hosts.next() else {
            return Err(StatusCode::FORBIDDEN);
        };
        if hosts.next().is_some() {
            return Err(StatusCode::FORBIDDEN);
        }
        let Ok(host_str) = host_hdr.to_str() else {
            return Err(StatusCode::FORBIDDEN);
        };
        if !crate::security::is_valid_loopback_host_header(host_str) {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    reject_browser_origin(req.headers())?;
    Ok(next.run(req).await)
}

pub fn validate_remote_command(cmd: &PlayerControlCommand) -> Result<(), &'static str> {
    match cmd {
        PlayerControlCommand::SetVolume(v) if *v > 100 => Err("volume must be 0..=100"),
        PlayerControlCommand::SeekTo(s) if !s.is_finite() || !(0.0..=86_400.0).contains(s) => {
            Err("seconds must be finite and within 0..=86400")
        }
        PlayerControlCommand::Search(q) => {
            let trimmed = q.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 256 {
                Err("search query must be 1..=256 characters")
            } else {
                Ok(())
            }
        }
        PlayerControlCommand::PlayPlaylist(pid)
            if !crate::security::is_valid_playlist_id(pid) =>
        {
            Err("invalid playlistId")
        }
        PlayerControlCommand::AddToQueue { video_id, .. }
            if !crate::security::is_valid_video_id(video_id) =>
        {
            Err("invalid videoId")
        }
        _ => Ok(()),
    }
}

pub fn is_allowed_remote_command(cmd: &PlayerControlCommand) -> bool {
    !matches!(
        cmd,
        PlayerControlCommand::Navigate(_)
            | PlayerControlCommand::BridgeRpc { .. }
            | PlayerControlCommand::Reload
            | PlayerControlCommand::OpenSettings
            | PlayerControlCommand::SyncConfig
            | PlayerControlCommand::PluginConfigChanged(_)
            | PlayerControlCommand::RunSmokeCheck
    )
}

#[derive(Clone)]
pub struct ApiState {
    pub player: SharedPlayerState,
    pub config_store: ConfigStore,
    pub cmd_tx: mpsc::Sender<PlayerControlCommand>,
}

/// Computes RFC 2104 HMAC-SHA256 hex digest for API bearer tokens.
pub fn hmac_sha256_hex(secret: &str, message: &str) -> String {
    const BLOCK_SIZE: usize = 64;
    let mut key_bytes = [0u8; BLOCK_SIZE];
    let raw = secret.as_bytes();
    if raw.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(raw);
        key_bytes[..32].copy_from_slice(&hashed);
    } else {
        key_bytes[..raw.len()].copy_from_slice(raw);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_bytes[i];
        opad[i] ^= key_bytes[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message.as_bytes());
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let result = outer.finalize();

    let mut hex = String::with_capacity(64);
    for byte in result {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

pub fn issue_token(secret: &str, client_id: &str) -> String {
    hmac_sha256_hex(secret, client_id)
}

fn check_auth(headers: &HeaderMap, state: &ApiState) -> Result<(), StatusCode> {
    let cfg: ApiServerConfig = state.config_store.plugin_config("api-server");
    let effective_host = if cfg.hostname.trim().is_empty() {
        "127.0.0.1"
    } else {
        cfg.hostname.as_str()
    };
    let enforce =
        cfg.auth_strategy != AuthStrategy::None || !crate::security::is_loopback_host(effective_host);
    if !enforce {
        return Ok(());
    }
    if cfg.secret.trim().is_empty() {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let Some(auth) = headers.get(axum::http::header::AUTHORIZATION) else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    let Ok(raw) = auth.to_str() else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    let token = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?
        .trim();

    if cfg
        .authorized_clients
        .iter()
        .any(|client| constant_time_eq(&issue_token(&cfg.secret, client), token))
    {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    crate::security::constant_time_eq(a, b)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthResponse {
    access_token: String,
}

#[derive(Debug, Deserialize)]
struct VolumePayload {
    volume: u8,
}

#[derive(Debug, Deserialize)]
struct SeekPayload {
    seconds: f64,
}

#[derive(Debug, Deserialize)]
struct RepeatPayload {
    iteration: Option<usize>,
    mode: Option<RepeatMode>,
}

#[derive(Debug, Deserialize)]
struct FullscreenPayload {
    state: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddQueuePayload {
    video_id: String,
    #[serde(default)]
    insert_position: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PlayIndexPayload {
    index: usize,
}

#[derive(Debug, Deserialize)]
struct SearchPayload {
    query: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayPlaylistPayload {
    playlist_id: String,
}

#[derive(Clone, Copy)]
struct HeadlessFlag(bool);

pub fn build_router(state: ApiState) -> Router {
    build_router_with_options(state, false)
}

pub fn build_router_with_options(state: ApiState, headless: bool) -> Router {
    let shared = Arc::new(state);
    let ws_permits = Arc::new(tokio::sync::Semaphore::new(32));

    Router::new()
        .route("/api/v1/health", get(health_handler))
        .route("/auth/{id}", post(auth_client_handler))
        .route("/api/v1/song", get(get_song_handler))
        .route("/api/v1/queue", get(get_queue_handler).post(add_queue_handler))
        .route("/api/v1/queue/{index}", delete(delete_queue_handler))
        .route("/api/v1/volume", get(get_volume_handler).post(set_volume_handler))
        .route("/api/v1/repeat-mode", get(get_repeat_handler))
        .route("/api/v1/shuffle", get(get_shuffle_handler).post(shuffle_handler))
        .route("/api/v1/like-state", get(get_like_state_handler))
        .route("/api/v1/plugins", get(get_plugins_handler))
        .route("/api/v1/previous", post(previous_handler))
        .route("/api/v1/next", post(next_handler))
        .route("/api/v1/play-playlist", post(play_playlist_handler))
        .route("/api/v1/play", post(play_handler))
        .route("/api/v1/pause", post(pause_handler))
        .route("/api/v1/toggle-play", post(toggle_play_handler))
        .route("/api/v1/like", post(like_handler))
        .route("/api/v1/dislike", post(dislike_handler))
        .route("/api/v1/toggle-mute", post(toggle_mute_handler))
        .route("/api/v1/seek-to", post(seek_to_handler))
        .route("/api/v1/switch-repeat", post(switch_repeat_handler))
        .route("/api/v1/go-back", post(go_back_handler))
        .route("/api/v1/go-forward", post(go_forward_handler))
        .route("/api/v1/fullscreen", post(fullscreen_handler))
        .route("/api/v1/play-index", post(play_index_handler))
        .route("/api/v1/search", post(search_handler))
        .route("/api/v1/ws", get(ws_handler))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&shared),
            guard_host_and_origin,
        ))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(axum::Extension(ws_permits))
        .layer(axum::Extension(HeadlessFlag(headless)))
        .with_state(shared)
}

pub async fn bind_listener(cfg: &ApiServerConfig) -> std::io::Result<(tokio::net::TcpListener, SocketAddr)> {
    let addr = crate::security::format_bind_addr(&cfg.hostname, cfg.port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    let local = listener.local_addr()?;
    info!("API server listening on http://{}", local);
    Ok((listener, local))
}

pub async fn serve_with_listener(
    listener: tokio::net::TcpListener,
    state: ApiState,
) -> std::io::Result<()> {
    serve_with_listener_options(listener, state, false).await
}

pub async fn serve_with_listener_options(
    listener: tokio::net::TcpListener,
    state: ApiState,
    headless: bool,
) -> std::io::Result<()> {
    let app = build_router_with_options(state, headless);
    axum::serve(listener, app).await
}

pub async fn serve_with_listener_graceful(
    listener: tokio::net::TcpListener,
    state: ApiState,
    headless: bool,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> std::io::Result<()> {
    let app = build_router_with_options(state, headless)
        .layer(axum::Extension(shutdown_rx.clone()));
    let mut http_shutdown = shutdown_rx;
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            if *http_shutdown.borrow() {
                return;
            }
            while http_shutdown.changed().await.is_ok() {
                if *http_shutdown.borrow() {
                    break;
                }
            }
        })
        .await
}

async fn health_handler(State(state): State<Arc<ApiState>>) -> impl IntoResponse {
    let (playing, has_song) = state.player.health_status().await;
    Json(serde_json::json!({
        "status": "ok",
        "apiVersion": API_VERSION,
        "playing": playing,
        "hasSong": has_song,
    }))
}

async fn auth_client_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<AuthResponse>, StatusCode> {
    reject_browser_origin(&headers)?;
    let cfg: ApiServerConfig = state.config_store.plugin_config("api-server");
    let effective_host = if cfg.hostname.trim().is_empty() {
        "127.0.0.1"
    } else {
        cfg.hostname.as_str()
    };
    if !crate::security::is_loopback_host(effective_host) {
        return Err(StatusCode::FORBIDDEN);
    }
    // Zero-interaction self-minting is disabled under AuthAtFirst; caller must already hold a valid token
    // copied from RipePear Settings -> API Server.
    if cfg.auth_strategy == AuthStrategy::AuthAtFirst {
        check_auth(&headers, &state)?;
    }
    let trimmed = id.trim().to_string();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let store = state.config_store.clone();
    let token_res = tokio::task::spawn_blocking(move || {
        register_client_and_issue_token(&store, &trimmed)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    Ok(Json(AuthResponse {
        access_token: token_res,
    }))
}

async fn get_song_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let snap = state.player.snapshot().await;
    match snap.current_song {
        Some(song) => {
            let mut val = serde_json::to_value(&song).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(obj) = val.as_object_mut() {
                let elapsed_ms = if snap.elapsed_seconds.is_finite() && snap.elapsed_seconds > 0.0 {
                    (snap.elapsed_seconds * 1000.0).round() as u64
                } else {
                    0
                };
                obj.insert(
                    "elapsedMilliseconds".to_string(),
                    serde_json::Value::Number(elapsed_ms.into()),
                );
            }
            Ok(Json(val).into_response())
        }
        None => Ok(StatusCode::NO_CONTENT.into_response()),
    }
}

async fn get_queue_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let snap = state.player.snapshot().await;
    Ok(Json(serde_json::json!({ "items": snap.queue })))
}

async fn get_volume_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let vol = state.player.volume().await;
    Ok(Json(vol))
}

async fn get_repeat_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let mode = state.player.repeat_mode().await;
    Ok(Json(serde_json::json!({ "mode": mode })))
}

async fn get_shuffle_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let shuffle = state.player.shuffle().await;
    Ok(Json(serde_json::json!({ "state": shuffle })))
}

async fn get_like_state_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let like_state = state.player.like_state().await;
    Ok(Json(serde_json::json!({ "state": like_state })))
}

async fn get_plugins_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let cfg = state.config_store.get();
    let list: Vec<_> = registry::catalog()
        .iter()
        .map(|p| {
            serde_json::json!({
                "id": p.id,
                "name": p.name,
                "category": p.category,
                "runtime": p.runtime,
                "enabled": cfg.is_plugin_enabled(p.id),
            })
        })
        .collect();
    Ok(Json(list))
}

fn dispatch_cmd(state: &ApiState, cmd: PlayerControlCommand, headless: bool) -> StatusCode {
    if headless {
        return StatusCode::SERVICE_UNAVAILABLE;
    }
    match state.cmd_tx.try_send(cmd) {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(mpsc::error::TrySendError::Full(_)) => {
            warn!("API command channel full; returning 429");
            StatusCode::TOO_MANY_REQUESTS
        }
        Err(mpsc::error::TrySendError::Closed(_)) => {
            warn!("API command receiver dropped");
            StatusCode::SERVICE_UNAVAILABLE
        }
    }
}

async fn previous_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Previous, headless.0))
}

async fn next_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Next, headless.0))
}

async fn play_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Play, headless.0))
}

async fn pause_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Pause, headless.0))
}

async fn play_playlist_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
    Json(payload): Json<PlayPlaylistPayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    let pid = payload.playlist_id.trim();
    if !crate::security::is_valid_playlist_id(pid) {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::PlayPlaylist(pid.to_string()),
        headless.0,
    ))
}

async fn toggle_play_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::TogglePlay, headless.0))
}

async fn like_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Like, headless.0))
}

async fn dislike_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Dislike, headless.0))
}

async fn shuffle_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Shuffle, headless.0))
}

async fn toggle_mute_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::ToggleMute, headless.0))
}

async fn set_volume_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<VolumePayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    if body.volume > 100 {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::SetVolume(body.volume),
        headless.0,
    ))
}

async fn seek_to_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<SeekPayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    if !body.seconds.is_finite() || body.seconds < 0.0 || body.seconds > 86_400.0 {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::SeekTo(body.seconds),
        headless.0,
    ))
}

async fn switch_repeat_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
    body: Option<Json<RepeatPayload>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    let mode = match body {
        Some(Json(p)) if p.mode.is_some() => p.mode,
        Some(Json(p)) if p.iteration.is_some() => {
            let mut m = state.player.repeat_mode().await;
            for _ in 0..p.iteration.unwrap_or(1).min(3) {
                m = m.next();
            }
            Some(m)
        }
        _ => None,
    };
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::SwitchRepeat(mode),
        headless.0,
    ))
}

async fn go_back_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::GoBack, headless.0))
}

async fn go_forward_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::GoForward, headless.0))
}

async fn fullscreen_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<FullscreenPayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::SetFullscreen(body.state),
        headless.0,
    ))
}

async fn add_queue_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<AddQueuePayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    let vid = body.video_id.trim();
    if !crate::security::is_valid_video_id(vid) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let insert_next = body
        .insert_position
        .as_deref()
        .is_some_and(|p| p == "INSERT_AFTER_CURRENT_VIDEO");
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::AddToQueue {
            video_id: vid.to_string(),
            insert_next,
        },
        headless.0,
    ))
}

async fn delete_queue_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    Path(index): Path<usize>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::RemoveFromQueue(index),
        headless.0,
    ))
}

async fn play_index_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<PlayIndexPayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::PlayQueueIndex(body.index),
        headless.0,
    ))
}

async fn search_handler(
    headers: HeaderMap,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<SearchPayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    let query = body.query.trim();
    if query.is_empty() || query.chars().count() > 256 {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::Search(query.to_string()),
        headless.0,
    ))
}

async fn ws_handler(
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    axum::Extension(ws_permits): axum::Extension<Arc<tokio::sync::Semaphore>>,
    axum::Extension(headless): axum::Extension<HeadlessFlag>,
    shutdown_ext: Option<axum::Extension<tokio::sync::watch::Receiver<bool>>>,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let auth_headers = headers.clone();
    let permit = ws_permits
        .try_acquire_owned()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let shutdown_rx = shutdown_ext.map(|e| e.0);
    Ok(ws
        .max_message_size(64 * 1024)
        .max_frame_size(64 * 1024)
        .on_upgrade(move |socket| {
            handle_ws(socket, state, permit, headless.0, shutdown_rx, auth_headers)
        }))
}

async fn handle_ws(
    mut socket: WebSocket,
    state: Arc<ApiState>,
    _permit: tokio::sync::OwnedSemaphorePermit,
    headless: bool,
    mut shutdown_rx: Option<tokio::sync::watch::Receiver<bool>>,
    auth_headers: HeaderMap,
) {
    let snap = state.player.snapshot().await;
    if let Ok(initial) = serde_json::to_string(&serde_json::json!({
        "type": "PLAYER_INFO",
        "song": snap.current_song,
        "isPlaying": snap.is_playing,
        "position": snap.elapsed_seconds,
        "volume": snap.volume.state,
        "muted": snap.volume.is_muted,
        "repeat": snap.repeat_mode,
        "shuffle": snap.shuffle,
    })) && tokio::time::timeout(
        std::time::Duration::from_secs(5),
        socket.send(Message::Text(initial.into())),
    )
    .await
    .is_err()
    {
        return;
    }

    let mut rx = state.player.subscribe();
    let mut ping_interval = tokio::time::interval(std::time::Duration::from_secs(60));
    ping_interval.tick().await;
    loop {
        tokio::select! {
            _ = async {
                if let Some(ref mut srx) = shutdown_rx {
                    if *srx.borrow() {
                        return;
                    }
                    while srx.changed().await.is_ok() {
                        if *srx.borrow() {
                            return;
                        }
                    }
                }
                std::future::pending::<()>().await;
            } => {
                let _ = tokio::time::timeout(
                    std::time::Duration::from_millis(250),
                    socket.send(Message::Close(None)),
                ).await;
                break;
            }
            _ = ping_interval.tick() => {
                if check_auth(&auth_headers, &state).is_err() {
                    let err = serde_json::json!({ "type": "ERROR", "status": 401, "message": "unauthorized" });
                    let _ = tokio::time::timeout(
                        std::time::Duration::from_secs(2),
                        socket.send(Message::Text(err.to_string().into())),
                    ).await;
                    let _ = tokio::time::timeout(
                        std::time::Duration::from_millis(250),
                        socket.send(Message::Close(None)),
                    ).await;
                    break;
                }
                if !matches!(
                    tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        socket.send(Message::Ping(axum::body::Bytes::new())),
                    ).await,
                    Ok(Ok(()))
                ) {
                    break;
                }
            }
            recv = rx.recv() => {
                match recv {
                    Ok(evt) => {
                        if check_auth(&auth_headers, &state).is_err() {
                            let err = serde_json::json!({ "type": "ERROR", "status": 401, "message": "unauthorized" });
                            let _ = tokio::time::timeout(
                                std::time::Duration::from_secs(2),
                                socket.send(Message::Text(err.to_string().into())),
                            ).await;
                            let _ = tokio::time::timeout(
                                std::time::Duration::from_millis(250),
                                socket.send(Message::Close(None)),
                            ).await;
                            break;
                        }
                        if let Ok(text) = serde_json::to_string(&evt) {
                            let send_res = tokio::time::timeout(
                                std::time::Duration::from_secs(5),
                                socket.send(Message::Text(text.into())),
                            )
                            .await;
                            if !matches!(send_res, Ok(Ok(()))) {
                                break;
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
            ws_msg = socket.recv() => {
                match ws_msg {
                    Some(Ok(Message::Text(txt))) => {
                        if let Ok(cmd) = serde_json::from_str::<PlayerControlCommand>(&txt)
                            && is_allowed_remote_command(&cmd)
                        {
                            if let Err(msg) = validate_remote_command(&cmd) {
                                let err = serde_json::json!({ "type": "ERROR", "status": 400, "message": msg });
                                let _ = tokio::time::timeout(
                                    std::time::Duration::from_secs(2),
                                    socket.send(Message::Text(err.to_string().into())),
                                ).await;
                                continue;
                            }
                            if check_auth(&auth_headers, &state).is_err() {
                                let err = serde_json::json!({ "type": "ERROR", "status": 401, "message": "unauthorized" });
                                let _ = tokio::time::timeout(
                                    std::time::Duration::from_secs(2),
                                    socket.send(Message::Text(err.to_string().into())),
                                ).await;
                                let _ = tokio::time::timeout(
                                    std::time::Duration::from_millis(250),
                                    socket.send(Message::Close(None)),
                                ).await;
                                break;
                            }
                            let status = dispatch_cmd(&state, cmd, headless);
                            if status != StatusCode::NO_CONTENT {
                                let msg = if headless {
                                    "headless --api-only mode (no WebView session)"
                                } else {
                                    "command rejected"
                                };
                                let err = serde_json::json!({ "type": "ERROR", "status": status.as_u16(), "message": msg });
                                let _ = tokio::time::timeout(
                                    std::time::Duration::from_secs(2),
                                    socket.send(Message::Text(err.to_string().into())),
                                ).await;
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_token_is_deterministic_and_hex() {
        let tok = issue_token("my-secret", "client-1");
        assert_eq!(tok.len(), 64);
        assert_eq!(tok, issue_token("my-secret", "client-1"));
        assert_ne!(tok, issue_token("other-secret", "client-1"));
        assert!(constant_time_eq(&tok, &tok));
        assert!(!constant_time_eq(&tok, "0000"));
    }
}
