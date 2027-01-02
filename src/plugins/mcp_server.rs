use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Mutex, mpsc, oneshot};
use tracing::info;

use crate::config::ConfigStore;
use crate::ipc::PlayerControlCommand;
use crate::plugins::api_server;
use crate::plugins::local_history::HistoryStore;
use crate::plugins::registry;
use crate::plugins::synced_lyrics::{LyricsClient, SyncedLyricsConfig};
use crate::song_info::{RepeatMode, SharedPlayerState};

pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
pub const DEFAULT_MCP_PORT: u16 = 26539;
pub const MAX_MCP_SESSIONS: usize = 128;
pub const MCP_TOKEN_SUBJECT: &str = "pear-mcp-client";
pub const DEFAULT_INNERTUBE_BASE: &str = "https://music.youtube.com";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct McpServerConfig {
    pub enabled: bool,
    pub hostname: String,
    pub port: u16,
    pub auth_required: bool,
    pub secret: String,
}

pub const MAX_MCP_BATCH_SIZE: usize = 16;
pub const MAX_MCP_BODY_BYTES: usize = 256 * 1024;
pub const MAX_INNERTUBE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_STDIO_LINE_BYTES: usize = 256 * 1024;

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hostname: "127.0.0.1".to_string(),
            port: DEFAULT_MCP_PORT,
            auth_required: true,
            secret: String::new(),
        }
    }
}

pub fn is_loopback_host(host: &str) -> bool {
    crate::security::is_loopback_host(host)
}

/// Formats a host + port for `TcpListener::bind`, wrapping raw IPv6 literals in brackets.
pub fn format_bind_addr(host: &str, port: u16) -> String {
    crate::security::format_bind_addr(host, port)
}

/// Formats a configured bind host into a connectable URL host component.
/// Maps wildcard bind addresses (`0.0.0.0`, `::`) to loopback and brackets IPv6 literals.
pub fn format_connect_url_host(host: &str) -> String {
    crate::security::format_connect_url_host(host)
}

fn json_as_u64(val: &Value) -> Option<u64> {
    if let Some(u) = val.as_u64() {
        return Some(u);
    }
    if let Some(f) = val.as_f64()
        && f.is_finite()
        && f >= 0.0
        && f.fract() == 0.0
        && f <= (u64::MAX as f64)
    {
        return Some(f as u64);
    }
    None
}

pub fn ensure_mcp_secret(config_store: &ConfigStore) -> String {
    if config_store.has_preserved_dpapi_blob("plugins.mcp-server.secret") {
        tracing::warn!("MCP server secret could not be decrypted from DPAPI; refusing to overwrite preserved blob");
        return String::new();
    }
    let cur: McpServerConfig = config_store.plugin_config("mcp-server");
    if !cur.secret.trim().is_empty() {
        return cur.secret;
    }
    config_store.update(|cfg| {
        let mut mcp_cfg: McpServerConfig = cfg.plugin_config("mcp-server");
        if mcp_cfg.secret.trim().is_empty() {
            mcp_cfg.secret = generate_random_hex_32();
            cfg.set_plugin_config("mcp-server", &mcp_cfg);
        }
        mcp_cfg.secret
    })
}

pub fn issue_mcp_token(secret: &str) -> String {
    api_server::issue_token(secret, MCP_TOKEN_SUBJECT)
}

fn generate_random_hex_32() -> String {
    crate::security::generate_random_hex(32)
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    crate::security::constant_time_eq(a, b)
}

pub fn is_valid_video_id(raw: &str) -> bool {
    crate::security::is_valid_video_id(raw)
}

pub fn is_valid_playlist_id(raw: &str) -> bool {
    crate::security::is_valid_playlist_id(raw)
}

struct PendingGuard<'a> {
    map: &'a std::sync::Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>,
    id: String,
    active: bool,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            let mut guard = self.map.lock().unwrap_or_else(|e| e.into_inner());
            guard.remove(&self.id);
        }
    }
}

/// Async request/response hub bridging backend MCP calls to the WebView2 JS runtime.
#[derive(Debug)]
pub struct BridgeRpcHub {
    seq: AtomicU64,
    headless: AtomicBool,
    pending: std::sync::Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>,
    cmd_tx: mpsc::Sender<PlayerControlCommand>,
}

impl BridgeRpcHub {
    pub fn new(cmd_tx: mpsc::Sender<PlayerControlCommand>, headless: bool) -> Arc<Self> {
        Arc::new(Self {
            seq: AtomicU64::new(1),
            headless: AtomicBool::new(headless),
            pending: std::sync::Mutex::new(HashMap::new()),
            cmd_tx,
        })
    }

    pub fn is_headless(&self) -> bool {
        self.headless.load(Ordering::Relaxed)
    }

    pub async fn call(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        if self.is_headless() {
            return Err("RipePear is running in headless --api-only mode (no WebView session)".to_string());
        }
        let id = format!("rpc-{}", self.seq.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        {
            let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if guard.len() >= 64 {
                return Err("Too many concurrent WebView bridge requests".to_string());
            }
            guard.insert(id.clone(), tx);
        }
        let mut pending_guard = PendingGuard {
            map: &self.pending,
            id: id.clone(),
            active: true,
        };

        let cmd = PlayerControlCommand::BridgeRpc {
            request_id: id,
            method: method.to_string(),
            params,
        };
        if let Err(e) = self.cmd_tx.try_send(cmd) {
            return Err(format!("Failed to dispatch WebView bridge command: {e}"));
        }

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(res)) => {
                pending_guard.active = false;
                res
            }
            Ok(Err(_)) => {
                pending_guard.active = false;
                Err("WebView bridge channel closed".to_string())
            }
            Err(_) => Err(format!("WebView bridge RPC '{method}' timed out")),
        }
    }

    pub async fn resolve(&self, request_id: &str, ok: bool, result: Value, error: Option<String>) {
        let sender = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(request_id);
        if let Some(tx) = sender {
            let outcome = if ok {
                Ok(result)
            } else {
                Err(error.unwrap_or_else(|| "Bridge RPC failed".to_string()))
            };
            let _ = tx.send(outcome);
        }
    }
}

#[derive(Clone)]
pub struct McpState {
    pub player: SharedPlayerState,
    pub config_store: ConfigStore,
    pub cmd_tx: mpsc::Sender<PlayerControlCommand>,
    pub http: reqwest::Client,
    pub lyrics: LyricsClient,
    pub history: Arc<Mutex<HistoryStore>>,
    pub bridge_rpc: Arc<BridgeRpcHub>,
    pub innertube_base_url: String,
    pub sessions: Arc<Mutex<Vec<String>>>,
}

impl McpState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        player: SharedPlayerState,
        config_store: ConfigStore,
        cmd_tx: mpsc::Sender<PlayerControlCommand>,
        http: reqwest::Client,
        lyrics: LyricsClient,
        history: Arc<Mutex<HistoryStore>>,
        bridge_rpc: Arc<BridgeRpcHub>,
    ) -> Self {
        Self {
            player,
            config_store,
            cmd_tx,
            http,
            lyrics,
            history,
            bridge_rpc,
            innertube_base_url: DEFAULT_INNERTUBE_BASE.to_string(),
            sessions: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

/// Rejects all browser Origin headers to protect MCP against CSRF / DNS rebinding.
fn check_origin(headers: &HeaderMap) -> Result<(), StatusCode> {
    if headers.contains_key(axum::http::header::ORIGIN) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(())
}

async fn guard_host_and_origin(
    State(state): State<Arc<McpState>>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let cfg: McpServerConfig = state.config_store.plugin_config("mcp-server");
    let effective_host = if cfg.hostname.trim().is_empty() {
        "127.0.0.1"
    } else {
        cfg.hostname.as_str()
    };
    if is_loopback_host(effective_host) {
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
    check_origin(req.headers())?;
    Ok(next.run(req).await)
}

fn check_mcp_auth(headers: &HeaderMap, state: &McpState) -> Result<(), StatusCode> {
    let cfg: McpServerConfig = state.config_store.plugin_config("mcp-server");
    let effective_host = if cfg.hostname.trim().is_empty() {
        "127.0.0.1"
    } else {
        cfg.hostname.as_str()
    };
    let enforce = cfg.auth_required || !is_loopback_host(effective_host);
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
    let expected = issue_mcp_token(&cfg.secret);
    if constant_time_eq(&expected, token) {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

pub fn build_router(state: McpState) -> Router {
    let shared = Arc::new(state);
    Router::new()
        .route("/mcp/health", get(mcp_health_handler))
        .route(
            "/mcp",
            get(mcp_get_handler)
                .post(mcp_post_handler)
                .delete(mcp_delete_handler),
        )
        .layer(middleware::from_fn_with_state(
            Arc::clone(&shared),
            guard_host_and_origin,
        ))
        .layer(DefaultBodyLimit::max(MAX_MCP_BODY_BYTES))
        .with_state(shared)
}

pub async fn bind_listener(
    cfg: &McpServerConfig,
) -> std::io::Result<(tokio::net::TcpListener, SocketAddr)> {
    let addr = format_bind_addr(&cfg.hostname, cfg.port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    let local = listener.local_addr()?;
    info!("MCP server listening on http://{}/mcp", local);
    Ok((listener, local))
}

pub async fn serve_with_listener(
    listener: tokio::net::TcpListener,
    state: McpState,
) -> std::io::Result<()> {
    let app = build_router(state);
    axum::serve(listener, app).await
}

pub async fn serve_with_listener_graceful(
    listener: tokio::net::TcpListener,
    state: McpState,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> std::io::Result<()> {
    let app = build_router(state);
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            if *shutdown_rx.borrow() {
                return;
            }
            while shutdown_rx.changed().await.is_ok() {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
        })
        .await
}

async fn mcp_health_handler(
    headers: HeaderMap,
    State(state): State<Arc<McpState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_origin(&headers)?;
    let sessions = state.sessions.lock().await.len();
    let cfg: McpServerConfig = state.config_store.plugin_config("mcp-server");
    Ok(Json(json!({
        "status": "ok",
        "server": "ripepear",
        "version": env!("CARGO_PKG_VERSION"),
        "protocolVersion": MCP_PROTOCOL_VERSION,
        "authRequired": cfg.auth_required || !is_loopback_host(&cfg.hostname),
        "webviewConnected": !state.bridge_rpc.is_headless(),
        "activeSessions": sessions,
    })))
}

async fn mcp_get_handler(
    headers: HeaderMap,
    State(state): State<Arc<McpState>>,
) -> Result<Response, StatusCode> {
    check_origin(&headers)?;
    check_mcp_auth(&headers, &state)?;
    let mut resp = StatusCode::METHOD_NOT_ALLOWED.into_response();
    resp.headers_mut().insert(
        axum::http::header::ALLOW,
        HeaderValue::from_static("POST, DELETE"),
    );
    Ok(resp)
}

async fn mcp_delete_handler(
    headers: HeaderMap,
    State(state): State<Arc<McpState>>,
) -> Result<StatusCode, StatusCode> {
    check_origin(&headers)?;
    check_mcp_auth(&headers, &state)?;
    if let Some(sid) = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
    {
        state.sessions.lock().await.retain(|s| s != sid);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn mcp_post_handler(
    headers: HeaderMap,
    State(state): State<Arc<McpState>>,
    body: axum::body::Bytes,
) -> Result<Response, StatusCode> {
    check_origin(&headers)?;
    check_mcp_auth(&headers, &state)?;

    let ct_ok = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"));
    if !ct_ok {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    if body.len() > MAX_MCP_BODY_BYTES {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }

    let raw_slice = body.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&body);
    let parsed: Value = match serde_json::from_slice(raw_slice) {
        Ok(v) => v,
        Err(e) => {
            let err = jsonrpc_error(Value::Null, -32700, format!("Parse error: {e}"));
            return Ok((StatusCode::OK, Json(err)).into_response());
        }
    };

    // Validate Mcp-Session-Id when client presents one on non-initialize requests.
    // A batch bypasses validation only when EVERY item is `initialize`.
    let is_init = parsed
        .get("method")
        .and_then(|m| m.as_str())
        .is_some_and(|m| m == "initialize")
        || parsed.as_array().is_some_and(|arr| {
            !arr.is_empty()
                && arr
                    .iter()
                    .all(|m| m.get("method").and_then(|x| x.as_str()) == Some("initialize"))
        });
    if !is_init
        && let Some(sid_hdr) = headers.get("mcp-session-id")
    {
        let Ok(sid) = sid_hdr.to_str() else {
            return Err(StatusCode::BAD_REQUEST);
        };
        let sid_trimmed = sid.trim();
        if sid_trimmed.is_empty() {
            return Err(StatusCode::BAD_REQUEST);
        }
        if !state.sessions.lock().await.iter().any(|s| s == sid_trimmed) {
            return Err(StatusCode::NOT_FOUND);
        }
    }

    let mut new_session_id: Option<String> = None;

    if let Some(arr) = parsed.as_array() {
        if arr.is_empty() {
            let err = jsonrpc_error(Value::Null, -32600, "Invalid Request: empty batch".into());
            return Ok((StatusCode::OK, Json(err)).into_response());
        }
        if arr.len() > MAX_MCP_BATCH_SIZE {
            let err = jsonrpc_error(
                Value::Null,
                -32600,
                format!("Invalid Request: batch size exceeds limit of {MAX_MCP_BATCH_SIZE}"),
            );
            return Ok((StatusCode::OK, Json(err)).into_response());
        }
        let init_count = arr
            .iter()
            .filter(|m| m.get("method").and_then(|x| x.as_str()) == Some("initialize"))
            .count();
        if init_count > 1 {
            let err = jsonrpc_error(
                Value::Null,
                -32600,
                "Invalid Request: batch may contain at most one initialize request".into(),
            );
            return Ok((StatusCode::OK, Json(err)).into_response());
        }
        let mut responses = Vec::new();
        for item in arr {
            let (resp_opt, sid_opt) = handle_jsonrpc_message(item, &state).await;
            if sid_opt.is_some() {
                new_session_id = sid_opt;
            }
            if let Some(r) = resp_opt {
                responses.push(r);
            }
        }
        if responses.is_empty() {
            return Ok(StatusCode::ACCEPTED.into_response());
        }
        let mut resp = (StatusCode::OK, Json(Value::Array(responses))).into_response();
        attach_session_header(&mut resp, new_session_id);
        return Ok(resp);
    }

    let (resp_opt, sid_opt) = handle_jsonrpc_message(&parsed, &state).await;
    new_session_id = sid_opt;
    match resp_opt {
        Some(val) => {
            let mut resp = (StatusCode::OK, Json(val)).into_response();
            attach_session_header(&mut resp, new_session_id);
            Ok(resp)
        }
        None => Ok(StatusCode::ACCEPTED.into_response()),
    }
}

fn attach_session_header(resp: &mut Response, session_id: Option<String>) {
    if let Some(sid) = session_id
        && let Ok(val) = HeaderValue::from_str(&sid)
    {
        resp.headers_mut()
            .insert(HeaderName::from_static("mcp-session-id"), val);
    }
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn jsonrpc_error(id: Value, code: i32, message: String) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    })
}

async fn handle_jsonrpc_message(
    msg: &Value,
    state: &Arc<McpState>,
) -> (Option<Value>, Option<String>) {
    let Some(obj) = msg.as_object() else {
        return (
            Some(jsonrpc_error(Value::Null, -32600, "Invalid Request".into())),
            None,
        );
    };
    let id = obj.get("id").cloned();
    let is_notification = id.is_none();

    let Some(method) = obj.get("method").and_then(|m| m.as_str()) else {
        if is_notification {
            return (None, None);
        }
        return (
            Some(jsonrpc_error(
                id.unwrap_or(Value::Null),
                -32600,
                "Invalid Request: missing method".into(),
            )),
            None,
        );
    };
    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

    if method.starts_with("notifications/") {
        if let Some(req_id) = id {
            return (
                Some(jsonrpc_error(
                    req_id,
                    -32600,
                    "Notifications must not include an 'id' field".into(),
                )),
                None,
            );
        }
        return (None, None);
    }
    if is_notification {
        return (None, None);
    }

    let req_id = id.unwrap_or(Value::Null);
    match method {
        "initialize" => {
            let client_ver = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or(MCP_PROTOCOL_VERSION);
            let negotiated = if SUPPORTED_PROTOCOL_VERSIONS.contains(&client_ver) {
                client_ver
            } else {
                MCP_PROTOCOL_VERSION
            };
            let sid = format!("pear-{}", &generate_random_hex_32()[..24]);
            {
                let mut sessions = state.sessions.lock().await;
                if sessions.len() >= MAX_MCP_SESSIONS {
                    sessions.remove(0);
                }
                sessions.push(sid.clone());
            }
            let result = json!({
                "protocolVersion": negotiated,
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "listChanged": false, "subscribe": false },
                    "prompts": { "listChanged": false },
                },
                "serverInfo": {
                    "name": "ripepear",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "instructions": "Control RipePear (YouTube Music): inspect playback state and queue, search and discover music, get recommendations, manage playlists, play tracks, read history/lyrics, and toggle plugins.",
            });
            (Some(jsonrpc_ok(req_id, result)), Some(sid))
        }
        "ping" => (Some(jsonrpc_ok(req_id, json!({}))), None),
        "tools/list" => (Some(jsonrpc_ok(req_id, json!({ "tools": tool_definitions() }))), None),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(|n| n.as_str()) else {
                return (
                    Some(jsonrpc_error(req_id, -32602, "Missing tool name".into())),
                    None,
                );
            };
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let tool_res = execute_tool(name, &args, state).await;
            (Some(jsonrpc_ok(req_id, tool_res)), None)
        }
        "resources/list" => (
            Some(jsonrpc_ok(req_id, json!({ "resources": resource_definitions() }))),
            None,
        ),
        "resources/read" => {
            let Some(uri) = params.get("uri").and_then(|u| u.as_str()) else {
                return (
                    Some(jsonrpc_error(req_id, -32602, "Missing resource uri".into())),
                    None,
                );
            };
            match read_resource(uri, state).await {
                Ok(contents) => (Some(jsonrpc_ok(req_id, json!({ "contents": contents }))), None),
                Err(msg) => (Some(jsonrpc_error(req_id, -32002, msg)), None),
            }
        }
        "prompts/list" => (
            Some(jsonrpc_ok(req_id, json!({ "prompts": prompt_definitions() }))),
            None,
        ),
        "prompts/get" => {
            let Some(name) = params.get("name").and_then(|n| n.as_str()) else {
                return (
                    Some(jsonrpc_error(req_id, -32602, "Missing prompt name".into())),
                    None,
                );
            };
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match get_prompt(name, &args) {
                Ok(prompt) => (Some(jsonrpc_ok(req_id, prompt)), None),
                Err(msg) => (Some(jsonrpc_error(req_id, -32602, msg)), None),
            }
        }
        _ => {
            if is_notification {
                (None, None)
            } else {
                (
                    Some(jsonrpc_error(
                        req_id,
                        -32601,
                        format!("Method not found: {method}"),
                    )),
                    None,
                )
            }
        }
    }
}

fn tool_ok(data: Value) -> Value {
    let text = serde_json::to_string_pretty(&data).unwrap_or_else(|_| data.to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": data,
        "isError": false,
    })
}

fn tool_err(message: impl Into<String>) -> Value {
    let msg = message.into();
    json!({
        "content": [{ "type": "text", "text": msg }],
        "isError": true,
    })
}

fn send_control(state: &McpState, cmd: PlayerControlCommand) -> Result<(), String> {
    if state.bridge_rpc.is_headless()
        && !matches!(cmd, PlayerControlCommand::PluginConfigChanged(_))
    {
        return Err(
            "RipePear is running in headless --api-only mode (no WebView session)".to_string(),
        );
    }
    state
        .cmd_tx
        .try_send(cmd)
        .map_err(|e| format!("Failed to send player command: {e}"))
}

async fn execute_tool(name: &str, args: &Value, state: &Arc<McpState>) -> Value {
    match name {
        "get_playback_state" => {
            let snap = state.player.snapshot().await;
            tool_ok(json!({
                "currentSong": snap.current_song,
                "isPlaying": snap.is_playing,
                "elapsedSeconds": snap.elapsed_seconds,
                "volume": snap.volume,
                "repeatMode": snap.repeat_mode,
                "shuffle": snap.shuffle,
                "likeState": snap.like_state,
                "queueLength": snap.queue.len(),
                "currentUrl": snap.current_url,
            }))
        }
        "playback_control" => {
            let action = args
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let cmd = match action.as_str() {
                "play" => PlayerControlCommand::Play,
                "pause" => PlayerControlCommand::Pause,
                "toggle_play" | "toggle" | "play_pause" => PlayerControlCommand::TogglePlay,
                "next" | "skip" => PlayerControlCommand::Next,
                "previous" | "prev" => PlayerControlCommand::Previous,
                "like" => PlayerControlCommand::Like,
                "dislike" => PlayerControlCommand::Dislike,
                "shuffle" => PlayerControlCommand::Shuffle,
                "toggle_mute" | "mute" => PlayerControlCommand::ToggleMute,
                "go_back" | "back" => PlayerControlCommand::GoBack,
                "go_forward" | "forward" => PlayerControlCommand::GoForward,
                other => {
                    return tool_err(format!(
                        "Unsupported playback action '{other}'. Allowed: play, pause, toggle_play, next, previous, like, dislike, shuffle, toggle_mute, go_back, go_forward"
                    ));
                }
            };
            match send_control(state, cmd) {
                Ok(()) => tool_ok(json!({ "ok": true, "action": action })),
                Err(e) => tool_err(e),
            }
        }
        "seek_to" => {
            let Some(secs) = args.get("seconds").and_then(|v| v.as_f64()) else {
                return tool_err("Missing numeric 'seconds' parameter");
            };
            if !secs.is_finite() || secs < 0.0 || secs > 86_400.0 {
                return tool_err("'seconds' must be a finite number between 0 and 86400");
            }
            match send_control(state, PlayerControlCommand::SeekTo(secs)) {
                Ok(()) => tool_ok(json!({ "ok": true, "seconds": secs })),
                Err(e) => tool_err(e),
            }
        }
        "set_volume" => {
            let Some(raw) = args.get("volume").and_then(json_as_u64) else {
                return tool_err("Missing integer 'volume' parameter (0..100)");
            };
            let vol = raw.min(100) as u8;
            match send_control(state, PlayerControlCommand::SetVolume(vol)) {
                Ok(()) => tool_ok(json!({ "ok": true, "volume": vol })),
                Err(e) => tool_err(e),
            }
        }
        "set_repeat_mode" => {
            let mode_str = args
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_uppercase();
            let mode = match mode_str.as_str() {
                "NONE" | "OFF" => RepeatMode::None,
                "ALL" => RepeatMode::All,
                "ONE" => RepeatMode::One,
                "" => {
                    return match send_control(state, PlayerControlCommand::SwitchRepeat(None)) {
                        Ok(()) => tool_ok(json!({ "ok": true, "cycled": true })),
                        Err(e) => tool_err(e),
                    };
                }
                other => {
                    return tool_err(format!("Invalid repeat mode '{other}'. Use NONE, ALL, or ONE"));
                }
            };
            match send_control(state, PlayerControlCommand::SwitchRepeat(Some(mode))) {
                Ok(()) => tool_ok(json!({ "ok": true, "mode": mode })),
                Err(e) => tool_err(e),
            }
        }
        "get_queue" => {
            let snap = state.player.snapshot().await;
            tool_ok(json!({ "count": snap.queue.len(), "items": snap.queue }))
        }
        "play_track" => {
            let vid = args
                .get("video_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !is_valid_video_id(vid) {
                return tool_err("Invalid 'video_id' (expected 6..32 URL-safe characters)");
            }
            let pid_opt = args
                .get("playlist_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let target_url = if let Some(pid) = pid_opt {
                if !is_valid_playlist_id(pid) {
                    return tool_err("Invalid 'playlist_id'");
                }
                format!("https://music.youtube.com/watch?v={vid}&list={pid}")
            } else {
                format!("https://music.youtube.com/watch?v={vid}")
            };
            match send_control(state, PlayerControlCommand::Navigate(target_url.clone())) {
                Ok(()) => tool_ok(json!({ "ok": true, "videoId": vid, "url": target_url })),
                Err(e) => tool_err(e),
            }
        }
        "add_to_queue" => {
            let vid = args
                .get("video_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !is_valid_video_id(vid) {
                return tool_err("Invalid 'video_id'");
            }
            let insert_next = args
                .get("insert_next")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            match send_control(
                state,
                PlayerControlCommand::AddToQueue {
                    video_id: vid.to_string(),
                    insert_next,
                },
            ) {
                Ok(()) => tool_ok(json!({
                    "ok": true,
                    "videoId": vid,
                    "position": if insert_next { "next" } else { "end" },
                })),
                Err(e) => tool_err(e),
            }
        }
        "play_queue_index" => {
            let Some(idx) = args.get("index").and_then(json_as_u64) else {
                return tool_err("Missing non-negative integer 'index'");
            };
            match send_control(state, PlayerControlCommand::PlayQueueIndex(idx as usize)) {
                Ok(()) => tool_ok(json!({ "ok": true, "index": idx })),
                Err(e) => tool_err(e),
            }
        }
        "remove_from_queue" => {
            let Some(idx) = args.get("index").and_then(json_as_u64) else {
                return tool_err("Missing non-negative integer 'index'");
            };
            match send_control(state, PlayerControlCommand::RemoveFromQueue(idx as usize)) {
                Ok(()) => tool_ok(json!({ "ok": true, "removedIndex": idx })),
                Err(e) => tool_err(e),
            }
        }
        "search_music" => {
            let query = args
                .get("query")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if query.is_empty() || query.chars().count() > 256 {
                return tool_err("'query' must be non-empty and at most 256 characters");
            }
            let filter = args
                .get("filter")
                .and_then(|v| v.as_str())
                .unwrap_or("all")
                .trim()
                .to_ascii_lowercase();
            let limit = args
                .get("limit")
                .and_then(json_as_u64)
                .unwrap_or(10)
                .clamp(1, 25) as usize;
            let open_in_app = args
                .get("open_in_app")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            if open_in_app {
                let _ = send_control(state, PlayerControlCommand::Search(query.to_string()));
            }

            // Try authenticated WebView bridge first if available; fall back to direct InnerTube HTTP.
            let bridge_res = if !state.bridge_rpc.is_headless() {
                state
                    .bridge_rpc
                    .call(
                        "ytmSearch",
                        json!({ "query": query, "filter": filter, "limit": limit }),
                        Duration::from_secs(10),
                    )
                    .await
                    .ok()
            } else {
                None
            };

            if let Some(raw_json) = bridge_res {
                let items = parse_innertube_search_results(&raw_json, limit);
                return tool_ok(json!({
                    "query": query,
                    "filter": filter,
                    "source": "webview-authenticated",
                    "count": items.len(),
                    "results": items,
                }));
            }

            match innertube_search(&state.http, &state.innertube_base_url, query, &filter, limit)
                .await
            {
                Ok(items) => tool_ok(json!({
                    "query": query,
                    "filter": filter,
                    "source": "innertube-direct",
                    "count": items.len(),
                    "results": items,
                })),
                Err(e) => tool_err(format!("Search failed: {e}")),
            }
        }
        "get_recommendations" => {
            let limit = args
                .get("limit")
                .and_then(json_as_u64)
                .unwrap_or(12)
                .clamp(1, 30) as usize;
            let mood_or_query = args
                .get("mood_or_query")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let mut seed_video_id = args
                .get("seed_video_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);

            if let Some(ref vid) = seed_video_id
                && !is_valid_video_id(vid)
            {
                return tool_err("Invalid 'seed_video_id'");
            }

            // If no explicit seed, try mood query first (WebView bridge -> direct InnerTube) or fall back to currently playing song.
            let mut initial_matches: Vec<Value> = Vec::new();
            if seed_video_id.is_none() {
                if let Some(ref mood) = mood_or_query {
                    let mood_limit = limit.min(8);
                    let bridge_mood = if !state.bridge_rpc.is_headless() {
                        state
                            .bridge_rpc
                            .call(
                                "ytmSearch",
                                json!({ "query": mood, "filter": "songs", "limit": mood_limit }),
                                Duration::from_secs(10),
                            )
                            .await
                            .ok()
                            .map(|raw| parse_innertube_search_results(&raw, mood_limit))
                    } else {
                        None
                    };
                    let found_opt = match bridge_mood {
                        Some(list) if !list.is_empty() => Some(list),
                        _ => innertube_search(
                            &state.http,
                            &state.innertube_base_url,
                            mood,
                            "songs",
                            mood_limit,
                        )
                        .await
                        .ok(),
                    };
                    if let Some(found) = found_opt {
                        for item in &found {
                            if let Some(vid) = item.get("videoId").and_then(|v| v.as_str())
                                && seed_video_id.is_none()
                            {
                                seed_video_id = Some(vid.to_string());
                            }
                        }
                        initial_matches = found;
                    }
                } else {
                    let snap = state.player.snapshot().await;
                    if let Some(song) = snap.current_song
                        && is_valid_video_id(&song.video_id)
                    {
                        seed_video_id = Some(song.video_id);
                    }
                }
            }

            let Some(seed) = seed_video_id else {
                return tool_err(
                    "Provide 'seed_video_id' or 'mood_or_query', or play a track in RipePear first",
                );
            };

            let radio_raw = if !state.bridge_rpc.is_headless() {
                state
                    .bridge_rpc
                    .call(
                        "ytmRadio",
                        json!({ "videoId": seed, "limit": limit }),
                        Duration::from_secs(10),
                    )
                    .await
                    .ok()
            } else {
                None
            };

            let mut tracks = if let Some(raw) = radio_raw {
                parse_innertube_next_results(&raw, limit)
            } else {
                match innertube_recommendations(
                    &state.http,
                    &state.innertube_base_url,
                    &seed,
                    limit,
                )
                .await
                {
                    Ok(list) => list,
                    Err(e) => {
                        if !initial_matches.is_empty() {
                            initial_matches.clone()
                        } else {
                            return tool_err(format!("Recommendations lookup failed: {e}"));
                        }
                    }
                }
            };

            // Merge mood matches + radio tracks without duplicating videoIds.
            if !initial_matches.is_empty() {
                let mut seen: HashSet<String> = HashSet::new();
                let mut merged = Vec::new();
                for item in initial_matches.into_iter().chain(tracks) {
                    let key = item
                        .get("videoId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if key.is_empty() || seen.insert(key) {
                        merged.push(item);
                    }
                    if merged.len() >= limit {
                        break;
                    }
                }
                tracks = merged;
            }

            tool_ok(json!({
                "seedVideoId": seed,
                "moodOrQuery": mood_or_query,
                "count": tracks.len(),
                "recommendations": tracks,
            }))
        }
        "browse_music" => {
            let browse_id = args
                .get("browse_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("FEmusic_explore");
            if browse_id.len() > 128
                || !browse_id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                return tool_err("Invalid 'browse_id'");
            }
            let limit = args
                .get("limit")
                .and_then(json_as_u64)
                .unwrap_or(15)
                .clamp(1, 40) as usize;

            let bridge_res = if !state.bridge_rpc.is_headless() {
                state
                    .bridge_rpc
                    .call("ytmBrowse", json!({ "browseId": browse_id }), Duration::from_secs(10))
                    .await
                    .ok()
            } else {
                None
            };

            if let Some(raw) = bridge_res {
                let items = parse_innertube_search_results(&raw, limit);
                return tool_ok(json!({
                    "browseId": browse_id,
                    "source": "webview-authenticated",
                    "count": items.len(),
                    "items": items,
                }));
            }

            match innertube_browse(&state.http, &state.innertube_base_url, browse_id, limit).await {
                Ok(items) => tool_ok(json!({
                    "browseId": browse_id,
                    "source": "innertube-direct",
                    "count": items.len(),
                    "items": items,
                })),
                Err(e) => tool_err(format!("Browse failed: {e}")),
            }
        }
        "list_playlists" => {
            match state
                .bridge_rpc
                .call("ytmListPlaylists", json!({}), Duration::from_secs(12))
                .await
            {
                Ok(val) => tool_ok(val),
                Err(e) => tool_err(format!(
                    "Unable to list user playlists ({e}). Make sure RipePear GUI is open and signed into YouTube Music."
                )),
            }
        }
        "create_playlist" => {
            let title = args
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if title.is_empty() || title.chars().count() > 150 {
                return tool_err("'title' must be non-empty and at most 150 characters");
            }
            let description = args
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let privacy = args
                .get("privacy")
                .and_then(|v| v.as_str())
                .unwrap_or("PRIVATE")
                .trim()
                .to_ascii_uppercase();
            if !matches!(privacy.as_str(), "PRIVATE" | "UNLISTED" | "PUBLIC") {
                return tool_err("'privacy' must be PRIVATE, UNLISTED, or PUBLIC");
            }
            let video_ids: Vec<String> = args
                .get("video_ids")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::trim))
                        .filter(|s| is_valid_video_id(s))
                        .take(100)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();

            match state
                .bridge_rpc
                .call(
                    "ytmCreatePlaylist",
                    json!({
                        "title": title,
                        "description": description,
                        "privacyStatus": privacy,
                        "videoIds": video_ids,
                    }),
                    Duration::from_secs(15),
                )
                .await
            {
                Ok(val) => tool_ok(val),
                Err(e) => tool_err(format!(
                    "Failed to create playlist ({e}). Ensure RipePear GUI is open and signed into YouTube Music."
                )),
            }
        }
        "add_to_playlist" => {
            let playlist_id = args
                .get("playlist_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !is_valid_playlist_id(playlist_id) {
                return tool_err("Invalid 'playlist_id'");
            }
            let video_ids: Vec<String> = args
                .get("video_ids")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::trim))
                        .filter(|s| is_valid_video_id(s))
                        .take(100)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if video_ids.is_empty() {
                return tool_err("'video_ids' must contain at least one valid YouTube video ID");
            }
            match state
                .bridge_rpc
                .call(
                    "ytmAddToPlaylist",
                    json!({
                        "playlistId": playlist_id,
                        "videoIds": video_ids,
                    }),
                    Duration::from_secs(15),
                )
                .await
            {
                Ok(val) => tool_ok(val),
                Err(e) => tool_err(format!("Failed to add tracks to playlist ({e})")),
            }
        }
        "remove_from_playlist" => {
            let playlist_id = args
                .get("playlist_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !is_valid_playlist_id(playlist_id) {
                return tool_err("Invalid 'playlist_id'");
            }
            let video_ids: Vec<String> = args
                .get("video_ids")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::trim))
                        .filter(|s| is_valid_video_id(s))
                        .take(100)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let set_video_ids: Vec<String> = args
                .get("set_video_ids")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::trim))
                        .filter(|s| !s.is_empty() && s.len() <= 128)
                        .take(100)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if video_ids.is_empty() && set_video_ids.is_empty() {
                return tool_err("Provide 'video_ids' or 'set_video_ids' to remove");
            }
            match state
                .bridge_rpc
                .call(
                    "ytmRemoveFromPlaylist",
                    json!({
                        "playlistId": playlist_id,
                        "videoIds": video_ids,
                        "setVideoIds": set_video_ids,
                    }),
                    Duration::from_secs(15),
                )
                .await
            {
                Ok(val) => tool_ok(val),
                Err(e) => tool_err(format!("Failed to remove tracks from playlist ({e})")),
            }
        }
        "play_playlist" => {
            let pid = args
                .get("playlist_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !is_valid_playlist_id(pid) {
                return tool_err("Invalid 'playlist_id'");
            }
            match send_control(state, PlayerControlCommand::PlayPlaylist(pid.to_string())) {
                Ok(()) => tool_ok(json!({
                    "ok": true,
                    "playlistId": pid,
                    "url": format!("https://music.youtube.com/playlist?list={pid}"),
                })),
                Err(e) => tool_err(e),
            }
        }
        "get_listening_history" => {
            let query = args
                .get("query")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let limit = args
                .get("limit")
                .and_then(json_as_u64)
                .unwrap_or(50)
                .clamp(1, 200) as usize;
            let store = state.history.lock().await;
            let (entries, total) = store.query(query, limit);
            tool_ok(json!({
                "total": total,
                "returned": entries.len(),
                "entries": entries,
            }))
        }
        "get_lyrics" => {
            let snap = state.player.snapshot().await;
            let explicit_title = args
                .get("title")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let explicit_artist = args
                .get("artist")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .map(ToString::to_string);
            let explicit_video_id = args
                .get("video_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let use_current_song = explicit_title.is_none()
                || explicit_video_id.as_deref().is_some_and(|vid| {
                    snap.current_song
                        .as_ref()
                        .is_some_and(|s| s.video_id == vid)
                });
            let title = explicit_title
                .or_else(|| snap.current_song.as_ref().map(|s| s.title.clone()))
                .unwrap_or_default();
            let artist = explicit_artist
                .or_else(|| {
                    if use_current_song {
                        snap.current_song.as_ref().map(|s| s.artist.clone())
                    } else {
                        None
                    }
                })
                .unwrap_or_default();
            let video_id = explicit_video_id
                .or_else(|| {
                    if use_current_song {
                        snap.current_song.as_ref().map(|s| s.video_id.clone())
                    } else {
                        None
                    }
                })
                .unwrap_or_default();
            let duration = if use_current_song {
                snap.current_song
                    .as_ref()
                    .map(|s| s.song_duration)
                    .unwrap_or(0.0)
            } else {
                0.0
            };
            if title.is_empty() {
                return tool_err("No current track playing and no 'title' provided");
            }
            let mut lyr_cfg: SyncedLyricsConfig =
                state.config_store.get().plugin_config("synced-lyrics");
            if !lyr_cfg.enabled {
                return tool_err("Synced lyrics plugin is disabled");
            }
            if lyr_cfg.source.trim().eq_ignore_ascii_case("ytmusic") {
                lyr_cfg.source = "auto".into();
            }
            match state
                .lyrics
                .fetch_lyrics(&video_id, &title, &artist, None, duration, &lyr_cfg)
                .await
            {
                Ok(res) => tool_ok(serde_json::to_value(res).unwrap_or_else(|_| json!({}))),
                Err(e) => tool_err(format!("Lyrics lookup failed: {e}")),
            }
        }
        "list_plugins" => {
            let cfg = state.config_store.get();
            let plugins: Vec<Value> = registry::catalog()
                .iter()
                .map(|p| {
                    json!({
                        "id": p.id,
                        "name": p.name,
                        "description": p.description,
                        "category": p.category,
                        "runtime": p.runtime,
                        "enabled": cfg.is_plugin_enabled(p.id),
                    })
                })
                .collect();
            tool_ok(json!({ "count": plugins.len(), "plugins": plugins }))
        }
        "set_plugin_enabled" => {
            let pid = args
                .get("plugin_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let Some(desc) = registry::find_plugin(pid) else {
                return tool_err(format!("Unknown plugin_id: '{pid}'"));
            };
            if matches!(pid, "mcp-server" | "api-server" | "downloader" | "auth-proxy-adapter") {
                return tool_err(format!("Cannot toggle sensitive plugin '{pid}' over MCP"));
            }
            let Some(enabled) = args.get("enabled").and_then(|v| v.as_bool()) else {
                return tool_err("Missing boolean 'enabled' parameter");
            };
            let store = state.config_store.clone();
            let pid_owned = pid.to_string();
            if let Err(e) = tokio::task::spawn_blocking(move || {
                store.update(|c| c.set_plugin_enabled(&pid_owned, enabled));
            })
            .await
            {
                return tool_err(format!("Failed to persist plugin toggle: {e}"));
            }
            if let Err(e) = send_control(
                state,
                PlayerControlCommand::PluginConfigChanged(desc.id.to_string()),
            ) {
                return tool_err(format!("Saved plugin toggle, but failed to notify runtime: {e}"));
            }
            tool_ok(json!({
                "ok": true,
                "pluginId": desc.id,
                "name": desc.name,
                "enabled": enabled,
            }))
        }
        other => tool_err(format!("Unknown tool: '{other}'")),
    }
}

async fn read_resource(uri: &str, state: &Arc<McpState>) -> Result<Vec<Value>, String> {
    let payload = match uri {
        "pear://state" => {
            let snap = state.player.snapshot().await;
            serde_json::to_value(&snap).unwrap_or_else(|_| json!({}))
        }
        "pear://song/current" => {
            let snap = state.player.snapshot().await;
            serde_json::to_value(&snap.current_song).unwrap_or(Value::Null)
        }
        "pear://queue" => {
            let snap = state.player.snapshot().await;
            json!({ "items": snap.queue })
        }
        "pear://history" => {
            let store = state.history.lock().await;
            let (entries, total) = store.query(None, 100);
            json!({ "total": total, "entries": entries })
        }
        "pear://plugins" => {
            let cfg = state.config_store.get();
            let list: Vec<Value> = registry::catalog()
                .iter()
                .map(|p| {
                    json!({
                        "id": p.id,
                        "name": p.name,
                        "category": p.category,
                        "runtime": p.runtime,
                        "enabled": cfg.is_plugin_enabled(p.id),
                    })
                })
                .collect();
            json!({ "plugins": list })
        }
        _ => return Err(format!("Resource not found: {uri}")),
    };
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string());
    Ok(vec![json!({
        "uri": uri,
        "mimeType": "application/json",
        "text": text,
    })])
}

fn get_prompt(name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "curate_playlist" => {
            let mood = args
                .get("mood")
                .and_then(|v| v.as_str())
                .unwrap_or("focus and chill");
            let count = args.get("count").and_then(|v| v.as_str()).unwrap_or("12");
            Ok(json!({
                "description": "Search YouTube Music and create a curated playlist in RipePear",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!(
                            "Use RipePear MCP tools (search_music, get_recommendations, create_playlist) to find {count} cohesive tracks matching the vibe '{mood}', create a new private playlist with them, and summarize the selected tracks."
                        )
                    }
                }]
            }))
        }
        "discover_similar" => Ok(json!({
            "description": "Recommend songs similar to what is currently playing in RipePear",
            "messages": [{
                "role": "user",
                "content": {
                    "type": "text",
                    "text": "Inspect the currently playing track via get_playback_state, then call get_recommendations with its video_id and present a curated list of similar tracks with reasons why each fits."
                }
            }]
        })),
        "listening_recap" => Ok(json!({
            "description": "Summarize recent listening history and suggest what to play next",
            "messages": [{
                "role": "user",
                "content": {
                    "type": "text",
                    "text": "Read recent tracks via get_listening_history, identify patterns in genres and artists, and use get_recommendations to suggest 5 fresh tracks to queue next."
                }
            }]
        })),
        _ => Err(format!("Unknown prompt: '{name}'")),
    }
}

fn resource_definitions() -> Value {
    json!([
        {
            "uri": "pear://state",
            "name": "Playback State",
            "description": "Full live playback snapshot including current song, volume, repeat, shuffle, and queue.",
            "mimeType": "application/json"
        },
        {
            "uri": "pear://song/current",
            "name": "Current Song",
            "description": "Metadata for the currently playing YouTube Music track.",
            "mimeType": "application/json"
        },
        {
            "uri": "pear://queue",
            "name": "Playback Queue",
            "description": "Current RipePear playback queue items.",
            "mimeType": "application/json"
        },
        {
            "uri": "pear://history",
            "name": "Listening History",
            "description": "Recent locally recorded listening history.",
            "mimeType": "application/json"
        },
        {
            "uri": "pear://plugins",
            "name": "Installed Plugins",
            "description": "Catalog of RipePear plugins and their enabled status.",
            "mimeType": "application/json"
        }
    ])
}

fn prompt_definitions() -> Value {
    json!([
        {
            "name": "curate_playlist",
            "description": "Search and curate a new YouTube Music playlist for a given mood or activity.",
            "arguments": [
                { "name": "mood", "description": "Mood, genre, or activity (e.g. 'late night synthwave')", "required": true },
                { "name": "count", "description": "Approximate number of tracks", "required": false }
            ]
        },
        {
            "name": "discover_similar",
            "description": "Find tracks similar to the currently playing song in RipePear."
        },
        {
            "name": "listening_recap",
            "description": "Analyze recent listening history and suggest next tracks."
        }
    ])
}

pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "get_playback_state",
            "description": "Get live RipePear playback state: current song, playing/paused, elapsed time, volume, repeat, shuffle, like state, and queue size.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "playback_control",
            "description": "Control playback in RipePear (play, pause, toggle_play, next, previous, like, dislike, shuffle, toggle_mute, go_back, go_forward).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["play", "pause", "toggle_play", "next", "previous", "like", "dislike", "shuffle", "toggle_mute", "go_back", "go_forward"]
                    }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        },
        {
            "name": "seek_to",
            "description": "Seek the currently playing track to a specific timestamp in seconds.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "seconds": { "type": "number", "minimum": 0, "maximum": 86400 }
                },
                "required": ["seconds"],
                "additionalProperties": false
            }
        },
        {
            "name": "set_volume",
            "description": "Set RipePear volume percentage (0 to 100).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "volume": { "type": "integer", "minimum": 0, "maximum": 100 }
                },
                "required": ["volume"],
                "additionalProperties": false
            }
        },
        {
            "name": "set_repeat_mode",
            "description": "Set playback repeat mode (NONE, ALL, or ONE).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["NONE", "ALL", "ONE"] }
                },
                "required": ["mode"],
                "additionalProperties": false
            }
        },
        {
            "name": "get_queue",
            "description": "List tracks currently in the RipePear playback queue.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "play_track",
            "description": "Immediately play a YouTube Music track by its video_id (optionally within a playlist_id).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "video_id": { "type": "string", "description": "YouTube Music video ID (e.g. 'dQw4w9WgXcQ')" },
                    "playlist_id": { "type": "string", "description": "Optional playlist ID context" }
                },
                "required": ["video_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "add_to_queue",
            "description": "Add a YouTube Music track to the active playback queue (either play next or append to end).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "video_id": { "type": "string" },
                    "insert_next": { "type": "boolean", "default": false, "description": "If true, insert right after the current track" }
                },
                "required": ["video_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "play_queue_index",
            "description": "Start playing the item at the given 0-based index in the current queue.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "index": { "type": "integer", "minimum": 0 }
                },
                "required": ["index"],
                "additionalProperties": false
            }
        },
        {
            "name": "remove_from_queue",
            "description": "Remove the item at the given 0-based index from the current queue.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "index": { "type": "integer", "minimum": 0 }
                },
                "required": ["index"],
                "additionalProperties": false
            }
        },
        {
            "name": "search_music",
            "description": "Search YouTube Music for songs, videos, albums, artists, or playlists and return structured metadata with videoId/browseId/playlistId.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Search query" },
                    "filter": { "type": "string", "enum": ["all", "songs", "videos", "albums", "artists", "playlists"], "default": "all" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 25, "default": 10 },
                    "open_in_app": { "type": "boolean", "default": false, "description": "Also navigate RipePear UI to the search results page" }
                },
                "required": ["query"],
                "additionalProperties": false
            }
        },
        {
            "name": "get_recommendations",
            "description": "Discover and pick recommended YouTube Music tracks based on a seed video_id, a mood/query, or the currently playing song.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "seed_video_id": { "type": "string", "description": "Optional seed track video ID (defaults to currently playing track)" },
                    "mood_or_query": { "type": "string", "description": "Optional mood, genre, or description (e.g. 'upbeat indie rock')" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 30, "default": 12 }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "browse_music",
            "description": "Browse YouTube Music sections (FEmusic_home, FEmusic_explore, FEmusic_charts, FEmusic_moods_and_genres, FEmusic_liked_playlists) or a specific artist/album browse_id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "browse_id": { "type": "string", "default": "FEmusic_explore" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 40, "default": 15 }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "list_playlists",
            "description": "List the signed-in user's YouTube Music library playlists (requires RipePear GUI session).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "create_playlist",
            "description": "Create a new YouTube Music playlist in the signed-in user's library, optionally pre-populated with tracks.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Playlist title" },
                    "description": { "type": "string", "default": "" },
                    "privacy": { "type": "string", "enum": ["PRIVATE", "UNLISTED", "PUBLIC"], "default": "PRIVATE" },
                    "video_ids": { "type": "array", "items": { "type": "string" }, "description": "Optional initial video IDs to add" }
                },
                "required": ["title"],
                "additionalProperties": false
            }
        },
        {
            "name": "add_to_playlist",
            "description": "Add one or more tracks (by video_id) to an existing YouTube Music playlist.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playlist_id": { "type": "string" },
                    "video_ids": { "type": "array", "items": { "type": "string" }, "minItems": 1 }
                },
                "required": ["playlist_id", "video_ids"],
                "additionalProperties": false
            }
        },
        {
            "name": "remove_from_playlist",
            "description": "Remove tracks from a YouTube Music playlist by video_ids or set_video_ids.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playlist_id": { "type": "string" },
                    "video_ids": { "type": "array", "items": { "type": "string" } },
                    "set_video_ids": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["playlist_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "play_playlist",
            "description": "Open and start playing a YouTube Music playlist by its playlist_id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playlist_id": { "type": "string" }
                },
                "required": ["playlist_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "get_listening_history",
            "description": "Query RipePear's local listening history with optional search query and limit.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50 }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "get_lyrics",
            "description": "Fetch synced or plain lyrics for the currently playing track or a specified title/artist.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "video_id": { "type": "string" },
                    "title": { "type": "string" },
                    "artist": { "type": "string" }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "list_plugins",
            "description": "List all RipePear plugins and whether each is enabled.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "set_plugin_enabled",
            "description": "Enable or disable a RipePear plugin by plugin_id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plugin_id": { "type": "string" },
                    "enabled": { "type": "boolean" }
                },
                "required": ["plugin_id", "enabled"],
                "additionalProperties": false
            }
        }
    ])
}

// =========================================================================
// Direct InnerTube WEB_REMIX HTTP Client & Parsers
// =========================================================================

fn innertube_context() -> Value {
    json!({
        "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": "1.20250101.01.00",
            "hl": "en",
            "gl": "US"
        }
    })
}

fn search_filter_params(filter: &str) -> Option<&'static str> {
    match filter {
        "songs" => Some("EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D"),
        "videos" => Some("EgWKAQIQAWoKEAkQChAFEAMQBA%3D%3D"),
        "albums" => Some("EgWKAQIYAWoKEAkQChAFEAMQBA%3D%3D"),
        "artists" => Some("EgWKAQIgAWoKEAkQChAFEAMQBA%3D%3D"),
        "playlists" => Some("EgeKAQQoAEABagoQAxAEEAoQCRAF"),
        _ => None,
    }
}

async fn post_innertube(
    http: &reqwest::Client,
    base_url: &str,
    endpoint: &str,
    body: Value,
) -> Result<Value, String> {
    let url = format!(
        "{}/youtubei/v1/{}?prettyPrint=false",
        base_url.trim_end_matches('/'),
        endpoint.trim_start_matches('/')
    );
    let mut resp = http
        .post(&url)
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .header("X-YouTube-Client-Name", "67")
        .header("X-YouTube-Client-Version", "1.20250101.01.00")
        .timeout(Duration::from_secs(12))
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("InnerTube HTTP {status}"));
    }
    if let Some(len) = resp.content_length()
        && len > MAX_INNERTUBE_BYTES as u64
    {
        return Err("InnerTube response exceeded 4 MiB limit".to_string());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len().saturating_add(chunk.len()) > MAX_INNERTUBE_BYTES {
            return Err("InnerTube response exceeded 4 MiB limit".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

pub async fn innertube_search(
    http: &reqwest::Client,
    base_url: &str,
    query: &str,
    filter: &str,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let mut body = json!({
        "context": innertube_context(),
        "query": query,
    });
    if let Some(p) = search_filter_params(filter)
        && let Some(obj) = body.as_object_mut()
    {
        obj.insert("params".to_string(), Value::String(p.to_string()));
    }
    let raw = post_innertube(http, base_url, "search", body).await?;
    Ok(parse_innertube_search_results(&raw, limit))
}

pub async fn innertube_recommendations(
    http: &reqwest::Client,
    base_url: &str,
    seed_video_id: &str,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let body = json!({
        "context": innertube_context(),
        "videoId": seed_video_id,
        "playlistId": format!("RDAMVM{seed_video_id}"),
        "isAudioOnly": true,
    });
    let raw = post_innertube(http, base_url, "next", body).await?;
    Ok(parse_innertube_next_results(&raw, limit))
}

pub async fn innertube_browse(
    http: &reqwest::Client,
    base_url: &str,
    browse_id: &str,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let body = json!({
        "context": innertube_context(),
        "browseId": browse_id,
    });
    let raw = post_innertube(http, base_url, "browse", body).await?;
    Ok(parse_innertube_search_results(&raw, limit))
}

fn runs_text(val: &Value) -> String {
    if let Some(s) = val.get("simpleText").and_then(|v| v.as_str()) {
        return s.trim().to_string();
    }
    if let Some(runs) = val.get("runs").and_then(|v| v.as_array()) {
        let joined: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
            .collect();
        return joined.trim().to_string();
    }
    String::new()
}

fn best_thumbnail(val: &Value) -> Option<String> {
    let thumbs = val
        .get("thumbnail")
        .and_then(|t| t.get("musicThumbnailRenderer"))
        .and_then(|m| m.get("thumbnail"))
        .and_then(|t| t.get("thumbnails"))
        .or_else(|| val.get("thumbnail").and_then(|t| t.get("thumbnails")))
        .and_then(|a| a.as_array())?;
    thumbs
        .last()
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(ToString::to_string)
}

fn find_first_string_key<'a>(val: &'a Value, target_key: &str, depth: usize) -> Option<&'a str> {
    if depth > 12 {
        return None;
    }
    match val {
        Value::Object(map) => {
            if let Some(s) = map.get(target_key).and_then(|v| v.as_str())
                && !s.is_empty()
            {
                return Some(s);
            }
            for v in map.values() {
                if let Some(found) = find_first_string_key(v, target_key, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(found) = find_first_string_key(item, target_key, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

pub fn parse_innertube_search_results(root: &Value, limit: usize) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    collect_music_items(root, &mut out, &mut seen, limit, 0);
    out
}

fn collect_music_items(
    node: &Value,
    out: &mut Vec<Value>,
    seen: &mut HashSet<String>,
    limit: usize,
    depth: usize,
) {
    if out.len() >= limit || depth > 28 {
        return;
    }
    match node {
        Value::Object(map) => {
            if let Some(item) = map.get("musicResponsiveListItemRenderer")
                && let Some(parsed) = parse_responsive_list_item(item)
            {
                push_unique_item(parsed, out, seen);
                if out.len() >= limit {
                    return;
                }
            }
            if let Some(item) = map.get("musicTwoRowItemRenderer")
                && let Some(parsed) = parse_two_row_item(item)
            {
                push_unique_item(parsed, out, seen);
                if out.len() >= limit {
                    return;
                }
            }
            if let Some(card) = map.get("musicCardShelfRenderer")
                && let Some(parsed) = parse_card_shelf(card)
            {
                push_unique_item(parsed, out, seen);
                if out.len() >= limit {
                    return;
                }
            }
            for v in map.values() {
                collect_music_items(v, out, seen, limit, depth + 1);
                if out.len() >= limit {
                    return;
                }
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_music_items(v, out, seen, limit, depth + 1);
                if out.len() >= limit {
                    return;
                }
            }
        }
        _ => {}
    }
}

fn push_unique_item(item: Value, out: &mut Vec<Value>, seen: &mut HashSet<String>) {
    let key = item
        .get("videoId")
        .and_then(|v| v.as_str())
        .or_else(|| item.get("playlistId").and_then(|v| v.as_str()))
        .or_else(|| item.get("browseId").and_then(|v| v.as_str()))
        .map(ToString::to_string)
        .unwrap_or_else(|| {
            format!(
                "{}:{}",
                item.get("title").and_then(|v| v.as_str()).unwrap_or(""),
                item.get("artist").and_then(|v| v.as_str()).unwrap_or("")
            )
        });
    if seen.insert(key) {
        out.push(item);
    }
}

fn parse_responsive_list_item(item: &Value) -> Option<Value> {
    let cols = item.get("flexColumns").and_then(|v| v.as_array())?;
    let title = cols
        .first()
        .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        .and_then(|r| r.get("text"))
        .map(runs_text)
        .unwrap_or_default();
    if title.is_empty() {
        return None;
    }

    let subtitle_raw = cols
        .get(1)
        .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        .and_then(|r| r.get("text"))
        .map(runs_text)
        .unwrap_or_default();

    let parts: Vec<&str> = subtitle_raw
        .split('•')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let mut artist = String::new();
    let mut album: Option<String> = None;
    let mut duration: Option<String> = None;
    for part in &parts {
        if looks_like_duration(part) {
            duration = Some((*part).to_string());
        } else if matches!(
            part.to_ascii_lowercase().as_str(),
            "song" | "video" | "album" | "single" | "ep" | "artist" | "playlist" | "episode"
        ) {
            continue;
        } else if artist.is_empty() {
            artist = (*part).to_string();
        } else if album.is_none() {
            album = Some((*part).to_string());
        }
    }

    let browse_id = item
        .get("navigationEndpoint")
        .and_then(|n| n.get("browseEndpoint"))
        .and_then(|b| b.get("browseId"))
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let is_browse_entity = browse_id
        .as_deref()
        .is_some_and(|b| b.starts_with("MPREb_") || b.starts_with("UC") || b.starts_with("VL"));
    let set_video_id = item
        .get("playlistItemData")
        .and_then(|p| p.get("playlistSetVideoId"))
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let video_id = if is_browse_entity {
        None
    } else {
        item.get("playlistItemData")
            .and_then(|p| p.get("videoId"))
            .and_then(|v| v.as_str())
            .or_else(|| {
                cols.first()
                    .and_then(|c| find_first_string_key(c, "videoId", 0))
            })
            .or_else(|| {
                item.get("overlay")
                    .and_then(|o| find_first_string_key(o, "videoId", 0))
            })
            .map(ToString::to_string)
    };
    let playlist_id = item
        .get("navigationEndpoint")
        .and_then(|n| n.get("watchPlaylistEndpoint"))
        .and_then(|w| w.get("playlistId"))
        .and_then(|v| v.as_str())
        .or_else(|| browse_id.as_deref().and_then(|b| b.strip_prefix("VL")))
        .or_else(|| {
            item.get("overlay")
                .and_then(|o| find_first_string_key(o, "playlistId", 0))
        })
        .or_else(|| find_first_string_key(item, "playlistId", 0))
        .map(ToString::to_string);

    let (item_type, url) = infer_type_and_url(
        video_id.as_deref(),
        playlist_id.as_deref(),
        browse_id.as_deref(),
    );

    let mut out = json!({
        "type": item_type,
        "title": title,
        "artist": artist,
        "album": album,
        "duration": duration,
        "videoId": video_id,
        "playlistId": playlist_id,
        "browseId": browse_id,
        "thumbnail": best_thumbnail(item),
        "url": url,
    });
    if let Some(svid) = set_video_id
        && let Some(obj) = out.as_object_mut()
    {
        obj.insert("setVideoId".to_string(), Value::String(svid));
    }
    Some(out)
}

fn parse_two_row_item(item: &Value) -> Option<Value> {
    let title = item.get("title").map(runs_text).unwrap_or_default();
    if title.is_empty() {
        return None;
    }
    let subtitle = item.get("subtitle").map(runs_text).unwrap_or_default();
    let browse_id = item
        .get("navigationEndpoint")
        .and_then(|n| n.get("browseEndpoint"))
        .and_then(|b| b.get("browseId"))
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let is_browse_entity = browse_id
        .as_deref()
        .is_some_and(|b| b.starts_with("MPREb_") || b.starts_with("UC") || b.starts_with("VL"));
    let video_id = if is_browse_entity {
        None
    } else {
        item.get("navigationEndpoint")
            .and_then(|n| find_first_string_key(n, "videoId", 0))
            .or_else(|| {
                item.get("thumbnailOverlay")
                    .and_then(|o| find_first_string_key(o, "videoId", 0))
            })
            .map(ToString::to_string)
    };
    let playlist_id = item
        .get("navigationEndpoint")
        .and_then(|n| find_first_string_key(n, "playlistId", 0))
        .or_else(|| browse_id.as_deref().and_then(|b| b.strip_prefix("VL")))
        .or_else(|| {
            item.get("thumbnailOverlay")
                .and_then(|o| find_first_string_key(o, "playlistId", 0))
        })
        .map(ToString::to_string);
    let (item_type, url) = infer_type_and_url(
        video_id.as_deref(),
        playlist_id.as_deref(),
        browse_id.as_deref(),
    );
    Some(json!({
        "type": item_type,
        "title": title,
        "artist": subtitle,
        "videoId": video_id,
        "playlistId": playlist_id,
        "browseId": browse_id,
        "thumbnail": best_thumbnail(item),
        "url": url,
    }))
}

fn parse_card_shelf(card: &Value) -> Option<Value> {
    let title = card.get("title").map(runs_text).unwrap_or_default();
    if title.is_empty() {
        return None;
    }
    let subtitle = card.get("subtitle").map(runs_text).unwrap_or_default();
    // Inspect only the card's own header/title/onTap navigation endpoints — never `card.contents`,
    // which holds nested songs that would misclassify an Artist/Album top card as a song and drop them.
    let browse_id = card
        .get("title")
        .and_then(|t| find_first_string_key(t, "browseId", 0))
        .or_else(|| card.get("onTap").and_then(|t| find_first_string_key(t, "browseId", 0)))
        .map(ToString::to_string);
    let is_browse_entity = browse_id
        .as_deref()
        .is_some_and(|b| b.starts_with("MPREb_") || b.starts_with("UC") || b.starts_with("VL"));
    let video_id = if is_browse_entity {
        None
    } else {
        card.get("title")
            .and_then(|t| find_first_string_key(t, "videoId", 0))
            .or_else(|| card.get("onTap").and_then(|t| find_first_string_key(t, "videoId", 0)))
            .or_else(|| {
                card.get("thumbnailOverlay")
                    .and_then(|t| find_first_string_key(t, "videoId", 0))
            })
            .map(ToString::to_string)
    };
    let playlist_id = card
        .get("title")
        .and_then(|t| find_first_string_key(t, "playlistId", 0))
        .or_else(|| browse_id.as_deref().and_then(|b| b.strip_prefix("VL")))
        .or_else(|| card.get("onTap").and_then(|t| find_first_string_key(t, "playlistId", 0)))
        .or_else(|| card.get("buttons").and_then(|b| find_first_string_key(b, "playlistId", 0)))
        .map(ToString::to_string);
    let (item_type, url) = infer_type_and_url(
        video_id.as_deref(),
        playlist_id.as_deref(),
        browse_id.as_deref(),
    );
    Some(json!({
        "type": item_type,
        "title": title,
        "artist": subtitle,
        "videoId": video_id,
        "playlistId": playlist_id,
        "browseId": browse_id,
        "thumbnail": best_thumbnail(card),
        "url": url,
    }))
}

pub fn parse_innertube_next_results(root: &Value, limit: usize) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    collect_next_panel_items(root, &mut out, &mut seen, limit, 0);
    out
}

fn collect_next_panel_items(
    node: &Value,
    out: &mut Vec<Value>,
    seen: &mut HashSet<String>,
    limit: usize,
    depth: usize,
) {
    if out.len() >= limit || depth > 28 {
        return;
    }
    match node {
        Value::Object(map) => {
            if let Some(vr) = map.get("playlistPanelVideoRenderer") {
                let title = vr.get("title").map(runs_text).unwrap_or_default();
                let video_id = vr
                    .get("videoId")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string);
                if !title.is_empty()
                    && let Some(vid) = video_id
                    && seen.insert(vid.clone())
                {
                    let artist = vr
                        .get("shortBylineText")
                        .or_else(|| vr.get("longBylineText"))
                        .map(runs_text)
                        .unwrap_or_default();
                    let duration = vr.get("lengthText").map(runs_text).filter(|s| !s.is_empty());
                    out.push(json!({
                        "type": "song",
                        "title": title,
                        "artist": artist,
                        "duration": duration,
                        "videoId": vid,
                        "thumbnail": best_thumbnail(vr),
                        "url": format!("https://music.youtube.com/watch?v={vid}"),
                    }));
                }
            }
            for v in map.values() {
                collect_next_panel_items(v, out, seen, limit, depth + 1);
                if out.len() >= limit {
                    return;
                }
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_next_panel_items(v, out, seen, limit, depth + 1);
                if out.len() >= limit {
                    return;
                }
            }
        }
        _ => {}
    }
}

fn looks_like_duration(s: &str) -> bool {
    let parts: Vec<&str> = s.split(':').collect();
    (2..=3).contains(&parts.len()) && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn infer_type_and_url(
    video_id: Option<&str>,
    playlist_id: Option<&str>,
    browse_id: Option<&str>,
) -> (&'static str, Option<String>) {
    if let Some(vid) = video_id {
        return ("song", Some(format!("https://music.youtube.com/watch?v={vid}")));
    }
    if let Some(bid) = browse_id {
        if bid.starts_with("MPREb_") {
            return ("album", Some(format!("https://music.youtube.com/browse/{bid}")));
        }
        if bid.starts_with("UC") {
            return ("artist", Some(format!("https://music.youtube.com/channel/{bid}")));
        }
        if let Some(pid) = bid.strip_prefix("VL") {
            return (
                "playlist",
                Some(format!("https://music.youtube.com/playlist?list={pid}")),
            );
        }
        return ("item", Some(format!("https://music.youtube.com/browse/{bid}")));
    }
    if let Some(pid) = playlist_id {
        return (
            "playlist",
            Some(format!("https://music.youtube.com/playlist?list={pid}")),
        );
    }
    ("item", None)
}

// =========================================================================
// Client Configuration Snippet Builder & Stdio Bridge
// =========================================================================

pub fn build_client_config_snippet(
    cfg: &McpServerConfig,
    token: Option<&str>,
    exe_path: Option<&str>,
) -> Value {
    let host = format_connect_url_host(&cfg.hostname);
    let url = format!("http://{host}:{}/mcp", cfg.port);
    let mut http_entry = json!({ "url": url });
    if let Some(tok) = token
        && !tok.is_empty()
        && let Some(obj) = http_entry.as_object_mut()
    {
        obj.insert(
            "headers".to_string(),
            json!({ "Authorization": format!("Bearer {tok}") }),
        );
    }

    let bin = exe_path.unwrap_or("ripepear.exe");
    json!({
        "mcpServers": {
            "ripepear": http_entry,
            "ripepear-stdio": {
                "command": bin,
                "args": ["--mcp-stdio"]
            }
        }
    })
}

fn read_bounded_line<R: std::io::BufRead>(reader: &mut R, max_bytes: usize) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    loop {
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return if buf.is_empty() {
                Ok(None)
            } else {
                Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
            };
        }
        if let Some(nl_pos) = avail.iter().position(|&b| b == b'\n') {
            let take = nl_pos + 1;
            if buf.len().saturating_add(take) > max_bytes {
                reader.consume(take);
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "stdin line exceeded max size",
                ));
            }
            buf.extend_from_slice(&avail[..take]);
            reader.consume(take);
            return Ok(Some(String::from_utf8_lossy(&buf).into_owned()));
        }
        let n = avail.len();
        if buf.len().saturating_add(n) > max_bytes {
            reader.consume(n);
            // Drain the remainder of the oversized line until '\n' or EOF so the tail is not parsed as a new request.
            loop {
                let rest = reader.fill_buf()?;
                if rest.is_empty() {
                    break;
                }
                if let Some(nl_pos) = rest.iter().position(|&b| b == b'\n') {
                    reader.consume(nl_pos + 1);
                    break;
                }
                let rlen = rest.len();
                reader.consume(rlen);
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "stdin line exceeded max size",
            ));
        }
        buf.extend_from_slice(avail);
        reader.consume(n);
    }
}

/// Runs a newline-delimited JSON-RPC 2.0 MCP stdio bridge forwarding to the live RipePear HTTP MCP server.
pub fn run_stdio_bridge(
    config_store: &ConfigStore,
    url_override: Option<&str>,
    token_override: Option<&str>,
) -> i32 {
    use std::io::Write;

    let explicit_url = url_override.map(str::trim).filter(|s| !s.is_empty());
    let env_token = std::env::var("RIPEPEAR_MCP_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let explicit_token = token_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or(env_token);

    let resolve_endpoint_and_token = || -> (String, Option<String>) {
        let cfg: McpServerConfig = config_store.plugin_config("mcp-server");
        let host = format_connect_url_host(&cfg.hostname);
        let endpoint = explicit_url
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("http://{host}:{}/mcp", cfg.port));
        let endpoint_is_loopback = url::Url::parse(&endpoint)
            .ok()
            .and_then(|u| u.host_str().map(is_loopback_host))
            .unwrap_or(false);
        // Never leak the auto-loaded config.json token to a non-loopback --mcp-url override.
        let token = explicit_token.clone().or_else(|| {
            if endpoint_is_loopback && !cfg.secret.trim().is_empty() {
                Some(issue_mcp_token(&cfg.secret))
            } else {
                None
            }
        });
        (endpoint, token)
    };

    let (mut endpoint, mut token) = resolve_endpoint_and_token();

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("pear-mcp-stdio: failed to start runtime: {e}");
            return 1;
        }
    };
    let client = match reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("pear-mcp-stdio: failed to build HTTP client: {e}");
            return 1;
        }
    };

    let stdin = std::io::stdin();
    let mut reader = std::io::BufReader::new(stdin.lock());
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut session_id: Option<String> = None;

    loop {
        let line = match read_bounded_line(&mut reader, MAX_STDIO_LINE_BYTES) {
            Ok(Some(l)) => l,
            Ok(None) => break,
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                let err = jsonrpc_error(Value::Null, -32600, format!("Invalid stdin message: {e}"));
                let _ = writeln!(out, "{err}");
                let _ = out.flush();
                continue;
            }
            Err(e) => {
                eprintln!("pear-mcp-stdio: stdin read error: {e}");
                break;
            }
        };
        let trimmed = line.trim().trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err = jsonrpc_error(Value::Null, -32700, format!("Parse error: {e}"));
                let _ = writeln!(out, "{err}");
                let _ = out.flush();
                continue;
            }
        };
        let req_id = parsed.get("id").cloned();
        let is_notification =
            parsed.get("id").is_none() && parsed.get("method").is_some();

        let resp_line = rt.block_on(async {
            let mut attempt = 0u8;
            loop {
                let mut req = client
                    .post(&endpoint)
                    .header("Content-Type", "application/json")
                    .header("Accept", "application/json")
                    .body(trimmed.to_string());
                if let Some(ref tok) = token {
                    req = req.header("Authorization", format!("Bearer {tok}"));
                }
                if let Some(ref sid) = session_id {
                    req = req.header("Mcp-Session-Id", sid);
                }
                match req.send().await {
                    Ok(mut resp) => {
                        if let Some(sid) = resp
                            .headers()
                            .get("mcp-session-id")
                            .and_then(|v| v.to_str().ok())
                        {
                            session_id = Some(sid.to_string());
                        }
                        let status = resp.status();
                        if status == StatusCode::UNAUTHORIZED {
                            let fresh = ConfigStore::load_readonly_from_dir(config_store.config_dir());
                            let fresh_cfg: McpServerConfig = fresh.plugin_config("mcp-server");
                            let endpoint_is_loopback = url::Url::parse(&endpoint)
                                .ok()
                                .and_then(|u| u.host_str().map(is_loopback_host))
                                .unwrap_or(false);
                            if explicit_token.is_none()
                                && endpoint_is_loopback
                                && !fresh_cfg.secret.trim().is_empty()
                            {
                                let next_tok = issue_mcp_token(&fresh_cfg.secret);
                                let changed = token.as_deref() != Some(next_tok.as_str());
                                token = Some(next_tok);
                                if changed && attempt == 0 {
                                    attempt += 1;
                                    continue;
                                }
                            }
                        }
                        if status == StatusCode::NOT_FOUND && session_id.is_some() {
                            session_id = None;
                            if attempt == 0 {
                                attempt += 1;
                                continue;
                            }
                        }
                        if status == StatusCode::ACCEPTED || status == StatusCode::NO_CONTENT {
                            return None;
                        }
                        let mut buf = Vec::new();
                        let mut truncated = false;
                        loop {
                            match resp.chunk().await {
                                Ok(Some(chunk)) => {
                                    if buf.len().saturating_add(chunk.len()) > MAX_INNERTUBE_BYTES {
                                        truncated = true;
                                        break;
                                    }
                                    buf.extend_from_slice(&chunk);
                                }
                                Ok(None) => break,
                                Err(e) => {
                                    if is_notification {
                                        return None;
                                    }
                                    let err = jsonrpc_error(
                                        req_id.unwrap_or(Value::Null),
                                        -32000,
                                        format!("RipePear MCP response read failed: {e}"),
                                    );
                                    return Some(err.to_string());
                                }
                            }
                        }
                        if truncated {
                            if is_notification {
                                return None;
                            }
                            let err = jsonrpc_error(
                                req_id.unwrap_or(Value::Null),
                                -32000,
                                format!("RipePear MCP response exceeded {MAX_INNERTUBE_BYTES} bytes limit"),
                            );
                            return Some(err.to_string());
                        }
                        let text = String::from_utf8_lossy(&buf).into_owned();
                        if !status.is_success() {
                            if is_notification {
                                return None;
                            }
                            let err = jsonrpc_error(
                                req_id.unwrap_or(Value::Null),
                                -32000,
                                format!("RipePear MCP HTTP {status}: {text}"),
                            );
                            return Some(err.to_string());
                        }
                        return if text.trim().is_empty() {
                            None
                        } else {
                            Some(text)
                        };
                    }
                    Err(e) => {
                        let fresh = ConfigStore::load_readonly_from_dir(config_store.config_dir());
                        let fresh_cfg: McpServerConfig = fresh.plugin_config("mcp-server");
                        if explicit_url.is_none() {
                            let host = format_connect_url_host(&fresh_cfg.hostname);
                            endpoint = format!("http://{host}:{}/mcp", fresh_cfg.port);
                            if explicit_token.is_none() {
                                if is_loopback_host(&fresh_cfg.hostname)
                                    && !fresh_cfg.secret.trim().is_empty()
                                {
                                    token = Some(issue_mcp_token(&fresh_cfg.secret));
                                } else {
                                    token = None;
                                }
                            }
                        }
                        if is_notification {
                            return None;
                        }
                        let err = jsonrpc_error(
                            req_id.unwrap_or(Value::Null),
                            -32001,
                            format!(
                                "Cannot reach RipePear MCP server at {endpoint} ({e}). Launch RipePear and enable the 'MCP Server' plugin in Settings."
                            ),
                        );
                        return Some(err.to_string());
                    }
                }
            }
        });

        if let Some(payload) = resp_line {
            let single_line = payload.replace(['\r', '\n'], " ");
            if writeln!(out, "{single_line}").is_err() || out.flush().is_err() {
                break;
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_video_and_playlist_ids() {
        assert!(is_valid_video_id("dQw4w9WgXcQ"));
        assert!(!is_valid_video_id(""));
        assert!(!is_valid_video_id("../evil"));
        assert!(!is_valid_video_id("abc"));
        assert!(is_valid_playlist_id("PL1234567890abcdef"));
        assert!(is_valid_playlist_id("LM"));
        assert!(!is_valid_playlist_id("bad id with spaces"));
    }

    #[test]
    fn parses_innertube_search_and_next_payloads() {
        let search_json = json!({
            "contents": {
                "tabbedSearchResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "musicShelfRenderer": {
                                            "contents": [{
                                                "musicResponsiveListItemRenderer": {
                                                    "playlistItemData": { "videoId": "abcDEF12345" },
                                                    "flexColumns": [
                                                        {
                                                            "musicResponsiveListItemFlexColumnRenderer": {
                                                                "text": { "runs": [{ "text": "Midnight City" }] }
                                                            }
                                                        },
                                                        {
                                                            "musicResponsiveListItemFlexColumnRenderer": {
                                                                "text": { "runs": [{ "text": "Song • M83 • Hurry Up, We're Dreaming • 4:03" }] }
                                                            }
                                                        }
                                                    ],
                                                    "thumbnail": {
                                                        "musicThumbnailRenderer": {
                                                            "thumbnail": { "thumbnails": [{ "url": "https://img.example/1.jpg" }] }
                                                        }
                                                    }
                                                }
                                            }]
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });

        let items = parse_innertube_search_results(&search_json, 10);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["title"], "Midnight City");
        assert_eq!(items[0]["artist"], "M83");
        assert_eq!(items[0]["album"], "Hurry Up, We're Dreaming");
        assert_eq!(items[0]["duration"], "4:03");
        assert_eq!(items[0]["videoId"], "abcDEF12345");

        let next_json = json!({
            "contents": {
                "singleColumnMusicWatchNextResultsRenderer": {
                    "tabbedRenderer": {
                        "watchNextTabbedResultsRenderer": {
                            "tabs": [{
                                "tabRenderer": {
                                    "content": {
                                        "musicQueueRenderer": {
                                            "content": {
                                                "playlistPanelRenderer": {
                                                    "contents": [{
                                                        "playlistPanelVideoRenderer": {
                                                            "videoId": "recVid99999",
                                                            "title": { "runs": [{ "text": "Wait" }] },
                                                            "shortBylineText": { "runs": [{ "text": "M83" }] },
                                                            "lengthText": { "runs": [{ "text": "5:43" }] }
                                                        }
                                                    }]
                                                }
                                            }
                                        }
                                    }
                                }
                            }]
                        }
                    }
                }
            }
        });
        let recs = parse_innertube_next_results(&next_json, 10);
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0]["videoId"], "recVid99999");
        assert_eq!(recs[0]["title"], "Wait");
        assert_eq!(recs[0]["artist"], "M83");
    }

    #[test]
    fn tool_catalog_contains_all_core_capabilities() {
        let tools = tool_definitions();
        let names: Vec<&str> = tools
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t.get("name").and_then(|n| n.as_str()))
            .collect();
        for required in [
            "get_playback_state",
            "playback_control",
            "play_track",
            "add_to_queue",
            "search_music",
            "get_recommendations",
            "browse_music",
            "list_playlists",
            "create_playlist",
            "add_to_playlist",
            "remove_from_playlist",
            "play_playlist",
            "get_listening_history",
            "get_lyrics",
        ] {
            assert!(names.contains(&required), "missing MCP tool: {required}");
        }
    }

    #[test]
    fn host_formatting_handles_ipv6_and_wildcard_hosts() {
        assert_eq!(format_bind_addr("", 26539), "127.0.0.1:26539");
        assert_eq!(format_bind_addr("127.0.0.1", 26539), "127.0.0.1:26539");
        assert_eq!(format_bind_addr("0.0.0.0", 26539), "0.0.0.0:26539");
        assert_eq!(format_bind_addr("::1", 26539), "[::1]:26539");
        assert_eq!(format_bind_addr("[::1]", 26539), "[::1]:26539");
        assert_eq!(format_bind_addr("::", 26539), "[::]:26539");

        assert_eq!(format_connect_url_host(""), "127.0.0.1");
        assert_eq!(format_connect_url_host("0.0.0.0"), "127.0.0.1");
        assert_eq!(format_connect_url_host("::"), "[::1]");
        assert_eq!(format_connect_url_host("::1"), "[::1]");
        assert_eq!(format_connect_url_host("[::1]"), "[::1]");
        assert_eq!(format_connect_url_host("192.168.1.5"), "192.168.1.5");

        let cfg = McpServerConfig {
            enabled: true,
            hostname: "0.0.0.0".into(),
            port: 26539,
            auth_required: false,
            secret: "abc".into(),
        };
        let snippet = build_client_config_snippet(&cfg, Some("tok123"), None);
        assert_eq!(
            snippet["mcpServers"]["ripepear"]["url"],
            "http://127.0.0.1:26539/mcp"
        );
        let cfg6 = McpServerConfig {
            hostname: "::1".into(),
            ..cfg
        };
        let snippet6 = build_client_config_snippet(&cfg6, None, None);
        assert_eq!(
            snippet6["mcpServers"]["ripepear"]["url"],
            "http://[::1]:26539/mcp"
        );
    }

    #[test]
    fn card_shelf_artist_does_not_steal_nested_song_video_id() {
        let search_json = json!({
            "contents": {
                "tabbedSearchResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "musicCardShelfRenderer": {
                                            "title": {
                                                "runs": [{
                                                    "text": "Daft Punk",
                                                    "navigationEndpoint": {
                                                        "browseEndpoint": { "browseId": "UCRr1xG_2WIDs18a6cIiCxeA" }
                                                    }
                                                }]
                                            },
                                            "subtitle": { "runs": [{ "text": "Artist • 75M monthly audience" }] },
                                            "contents": [{
                                                "musicResponsiveListItemRenderer": {
                                                    "playlistItemData": { "videoId": "_vOcbrUsmjM", "playlistSetVideoId": "SET_001" },
                                                    "flexColumns": [
                                                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Instant Crush" }] } } },
                                                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Song • Daft Punk • 5:37" }] } } }
                                                    ]
                                                }
                                            }]
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });
        let items = parse_innertube_search_results(&search_json, 10);
        assert_eq!(items.len(), 2, "expected artist card + nested song, got: {items:?}");
        assert_eq!(items[0]["type"], "artist");
        assert_eq!(items[0]["title"], "Daft Punk");
        assert_eq!(items[0]["browseId"], "UCRr1xG_2WIDs18a6cIiCxeA");
        assert!(items[0]["videoId"].is_null());
        assert_eq!(items[1]["type"], "song");
        assert_eq!(items[1]["title"], "Instant Crush");
        assert_eq!(items[1]["videoId"], "_vOcbrUsmjM");
        assert_eq!(items[1]["setVideoId"], "SET_001");
    }
}
