use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use ripepear::config::ConfigStore;
use ripepear::ipc::PlayerControlCommand;
use ripepear::plugins::api_server::{self, ApiServerConfig, ApiState, AuthStrategy};
use ripepear::plugins::downloader::render_filename;
use ripepear::plugins::integrations::{
    LumiaStreamConfig, TunaObsConfig, push_lumiastream, push_tuna_obs,
};
use ripepear::plugins::local_history::{HistoryEntry, HistoryStore};
use ripepear::plugins::mcp_server::{
    self, BridgeRpcHub, McpServerConfig, McpState,
};
use ripepear::plugins::registry;
use ripepear::plugins::scrobbler::{ScrobblerClient, ScrobblerConfig};
use ripepear::plugins::sponsorblock::{SponsorBlockClient, SponsorBlockConfig};
use ripepear::plugins::synced_lyrics::{LyricsClient, SyncedLyricsConfig};
use ripepear::security;
use ripepear::song_info::{MediaType, SharedPlayerState, SongInfo};
use ripepear::updater::{
    UpdateInfo, download_and_stage_update_verified, is_allowed_release_download, verify_sha256,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::sync::{Mutex, mpsc};

#[test]
fn updater_url_allowlist_and_sha256_verification() {
    for bad in [
        "https://github.com/YaPrivetik/RipePear/releases/download/v0.5.0/../../evil.exe",
        "https://github.com/YaPrivetik/RipePear/releases/download/v0.5.0/%2e%2e/evil.exe",
        "https://github.com/YaPrivetik/RipePear/releases/download/v0.5.0\\evil.exe",
        "https://github.com/YaPrivetik/RipePear/releases/download/v0.5.0/ripepear.exe?x=1",
        "https://github.com/YaPrivetik/RipePear/releases/download/v0.5.0/ripepear.exe#frag",
        "https://user:pass@github.com/YaPrivetik/RipePear/releases/download/v0.5.0/ripepear.exe",
        "http://github.com/YaPrivetik/RipePear/releases/download/v0.5.0/ripepear.exe",
        "https://evil.example/YaPrivetik/RipePear/releases/download/v0.5.0/ripepear.exe",
    ] {
        assert!(
            !is_allowed_release_download(bad),
            "expected disallowed update URL: {bad}"
        );
    }

    assert!(is_allowed_release_download(
        "https://github.com/YaPrivetik/RipePear/releases/download/v0.5.0/ripepear.exe"
    ));

    let payload = b"ripepear-test-binary-bytes";
    let expected = security::hex_encode(&Sha256::digest(payload));
    assert!(verify_sha256(payload, &expected).is_ok());
    assert!(verify_sha256(payload, &format!("sha256:{expected}")).is_ok());
    assert!(verify_sha256(b"tampered", &expected).is_err());
    assert!(verify_sha256(payload, "not-a-hash").is_err());
}

#[tokio::test]
async fn updater_rejects_missing_sha256_before_download() {
    let http = reqwest::Client::new();
    let info = UpdateInfo {
        version: "0.9.9".into(),
        tag: "v0.9.9".into(),
        download_url:
            "https://github.com/YaPrivetik/RipePear/releases/download/v0.9.9/ripepear.exe".into(),
        html_url: "https://github.com/YaPrivetik/RipePear/releases/tag/v0.9.9".into(),
        expected_sha256: None,
        expected_sig_url: None,
    };
    let err = download_and_stage_update_verified(&http, &info)
        .await
        .unwrap_err();
    assert!(
        err.to_ascii_lowercase().contains("sha-256")
            || err.to_ascii_lowercase().contains("checksum")
            || err.to_ascii_lowercase().contains("digest"),
        "unexpected error for missing SHA-256: {err}"
    );
}

#[tokio::test]
async fn api_server_hardening_host_origin_body_cap_forced_auth_and_headless() {
    let tmp = TempDir::new().unwrap();
    let store = ConfigStore::load_from_dir(tmp.path());
    let api_cfg = ApiServerConfig {
        enabled: true,
        hostname: "127.0.0.1".into(),
        port: 0,
        auth_strategy: AuthStrategy::AuthAtFirst,
        secret: String::new(),
        authorized_clients: vec![],
    };
    store.update(|c| c.set_plugin_config("api-server", &api_cfg));

    let player = SharedPlayerState::new();
    let (cmd_tx, _cmd_rx) = mpsc::channel(16);
    let state = ApiState {
        player,
        config_store: store.clone(),
        cmd_tx,
    };
    let (listener, addr) = api_server::bind_listener(&api_cfg).await.unwrap();
    let srv = tokio::spawn(async move {
        let _ = api_server::serve_with_listener_options(listener, state, true).await;
    });

    let http = reqwest::Client::new();
    let base = format!("http://{addr}");

    // DNS rebinding Host header -> 403
    let bad_host = http
        .get(format!("{base}/api/v1/health"))
        .header("Host", "evil.example:26538")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_host.status(), StatusCode::FORBIDDEN);

    // Cross-origin request -> 403
    let bad_origin = http
        .get(format!("{base}/api/v1/health"))
        .header("Origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_origin.status(), StatusCode::FORBIDDEN);

    // Unauth registration under AuthAtFirst -> 401
    let unauth_reg = http
        .post(format!("{base}/auth/attacker"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth_reg.status(), StatusCode::UNAUTHORIZED);

    // Oversized body >16 KiB -> 413
    let tok = api_server::register_client_and_issue_token(&store, "tester").unwrap();
    let huge = http
        .post(format!("{base}/api/v1/search"))
        .bearer_auth(&tok)
        .header("Content-Type", "application/json")
        .body(format!(r#"{{"query":"{}"}}"#, "a".repeat(20 * 1024)))
        .send()
        .await
        .unwrap();
    assert_eq!(huge.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // Headless control endpoint -> 503
    let headless_ctrl = http
        .post(format!("{base}/api/v1/next"))
        .bearer_auth(&tok)
        .send()
        .await
        .unwrap();
    assert_eq!(headless_ctrl.status(), StatusCode::SERVICE_UNAVAILABLE);

    srv.abort();

    // Forced auth when configured hostname is non-loopback even if AuthStrategy::None
    let tmp2 = TempDir::new().unwrap();
    let store2 = ConfigStore::load_from_dir(tmp2.path());
    let lan_cfg = ApiServerConfig {
        enabled: true,
        hostname: "0.0.0.0".into(),
        port: 0,
        auth_strategy: AuthStrategy::None,
        secret: String::new(),
        authorized_clients: vec![],
    };
    store2.update(|c| c.set_plugin_config("api-server", &lan_cfg));
    let (tx2, _rx2) = mpsc::channel(8);
    let state2 = ApiState {
        player: SharedPlayerState::new(),
        config_store: store2,
        cmd_tx: tx2,
    };
    let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let srv2 = tokio::spawn(async move {
        let _ = api_server::serve_with_listener(listener2, state2).await;
    });
    let forced = http
        .get(format!("http://{addr2}/api/v1/plugins"))
        .send()
        .await
        .unwrap();
    assert_eq!(forced.status(), StatusCode::UNAUTHORIZED);
    srv2.abort();
}

#[tokio::test]
async fn mcp_server_defaults_session_batch_guardrails_and_rpc_cancel() {
    assert!(
        McpServerConfig::default().auth_required,
        "MCP server must require auth by default"
    );

    let tmp = TempDir::new().unwrap();
    let store = ConfigStore::load_from_dir(tmp.path());
    store.update(|c| {
        c.set_plugin_config(
            "mcp-server",
            &McpServerConfig {
                enabled: true,
                hostname: "127.0.0.1".into(),
                port: 0,
                auth_required: true,
                secret: String::new(),
            },
        );
    });
    let secret = mcp_server::ensure_mcp_secret(&store);
    let token = mcp_server::issue_mcp_token(&secret);

    let (cmd_tx, _cmd_rx) = mpsc::channel(32);
    let hub = BridgeRpcHub::new(cmd_tx.clone(), false);
    let http = reqwest::Client::new();
    let state = McpState::new(
        SharedPlayerState::new(),
        store.clone(),
        cmd_tx,
        http.clone(),
        LyricsClient::new(http.clone()),
        Arc::new(Mutex::new(HistoryStore::load(tmp.path().join("history.json")))),
        Arc::clone(&hub),
    );
    let cfg: McpServerConfig = store.get().plugin_config("mcp-server");
    let (listener, addr) = mcp_server::bind_listener(&cfg).await.unwrap();
    let srv = tokio::spawn(async move {
        let _ = mcp_server::serve_with_listener(listener, state).await;
    });
    let url = format!("http://{addr}/mcp");

    // Host header check -> 403
    let bad_host = http
        .post(&url)
        .bearer_auth(&token)
        .header("Host", "attacker.example")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_host.status(), StatusCode::FORBIDDEN);

    // Localhost browser Origin -> 403
    let bad_origin = http
        .post(&url)
        .bearer_auth(&token)
        .header("Origin", "http://localhost:3000")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_origin.status(), StatusCode::FORBIDDEN);

    // Unknown Mcp-Session-Id -> 404
    let bad_sid = http
        .post(&url)
        .bearer_auth(&token)
        .header("Mcp-Session-Id", "pear-does-not-exist")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_sid.status(), StatusCode::NOT_FOUND);

    // Mixed batch [initialize, ping] with unknown Mcp-Session-Id must NOT bypass session check
    let mixed_sid = http
        .post(&url)
        .bearer_auth(&token)
        .header("Mcp-Session-Id", "pear-forged-session")
        .json(&json!([
            {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}},
            {"jsonrpc":"2.0","id":2,"method":"ping"}
        ]))
        .send()
        .await
        .unwrap();
    assert_eq!(mixed_sid.status(), StatusCode::NOT_FOUND);

    // Batch > 16 rejected
    let huge_batch: Vec<Value> = (0..17)
        .map(|i| json!({"jsonrpc":"2.0","id":i,"method":"ping"}))
        .collect();
    let batch_resp: Value = http
        .post(&url)
        .bearer_auth(&token)
        .json(&huge_batch)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(batch_resp["error"]["code"], -32600);

    // Protected plugins cannot be toggled via MCP
    for protected in ["mcp-server", "api-server", "downloader", "auth-proxy-adapter"] {
        let r: Value = http
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 99,
                "method": "tools/call",
                "params": {
                    "name": "set_plugin_enabled",
                    "arguments": { "plugin_id": protected, "enabled": true }
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            r["result"]["isError"], true,
            "MCP must block toggling protected plugin {protected}: {r}"
        );
    }

    srv.abort();

    // BridgeRpcHub: >64 cancelled calls must not leak pending slots
    for _ in 0..80 {
        let h = Arc::clone(&hub);
        let fut = h.call("ytmListPlaylists", json!({}), Duration::from_secs(5));
        let _ = tokio::time::timeout(Duration::from_millis(5), fut).await;
    }
    let last_err = hub
        .call("ytmListPlaylists", json!({}), Duration::from_millis(20))
        .await
        .unwrap_err();
    assert!(
        !last_err.to_ascii_lowercase().contains("limit")
            && !last_err.to_ascii_lowercase().contains("full")
            && !last_err.to_ascii_lowercase().contains("busy"),
        "pending slots leaked after cancellations: {last_err}"
    );
}

#[test]
fn security_history_config_and_filename_guards() {
    // Downloader path / reserved-name / flag / UNC guards
    for bad_dir in [
        r"\\server\share\music",
        r"\\?\UNC\server\share",
        r"C:relative\dir",
        "--exec=calc",
        r"..\escape",
    ] {
        assert!(
            !security::is_safe_local_dir_path(bad_dir),
            "expected unsafe dir rejected: {bad_dir}"
        );
    }
    // Post-truncation Windows reserved stem guard
    let stem_long = render_filename("{title}", "artist", "CON:evil\\stream");
    assert!(!stem_long.eq_ignore_ascii_case("CON"));
    assert!(!stem_long.contains(':'));

    // LocalHistory CSV formula injection + M3U CRLF stripping
    let tmp = TempDir::new().unwrap();
    let hist_path = tmp.path().join("history.json");
    let mut store = HistoryStore::load(&hist_path);
    store.record_in_memory(
        HistoryEntry {
            video_id: "vid1234567".into(),
            title: "=CMD|'/C calc'!A0".into(),
            artist: "+evil\r\nartist".into(),
            album: Some("@formula".into()),
            duration: 180.0,
            played_at_unix: 1000,
            url: "https://music.youtube.com/watch?v=vid1234567\r\n#EXTM3U".into(),
        },
        100,
    );
    let csv = store.export_csv();
    assert!(csv.contains("'=CMD|'/C calc'!A0"));
    assert!(csv.contains("'+evil"));
    assert!(csv.contains("'@formula"));
    let m3u = store.export_m3u();
    let m3u_lines: Vec<&str> = m3u.lines().collect();
    assert_eq!(m3u_lines.len(), 3, "M3U CRLF injection created extra lines: {m3u:?}");

    // Read-only config load never creates config.json
    let ro_dir = tmp.path().join("missing-ro-dir");
    let _ro = ConfigStore::load_readonly_from_dir(&ro_dir);
    assert!(!ro_dir.join("config.json").exists());

    // Config proxy redaction + validated startup URL
    let cfg_store = ConfigStore::load_from_dir(tmp.path());
    cfg_store.update(|c| {
        c.options.proxy = "http://alice:supersecret@127.0.0.1:8080".into();
        c.merge_plugin_patch(
            "auth-proxy-adapter",
            &json!({ "enabled": true, "proxy": "socks5://bob:topsecret@127.0.0.1:1080" }),
        );
    });
    let sanitized = cfg_store.get().sanitized_for_frontend();
    assert!(!sanitized.options.proxy.contains("supersecret"));
    assert!(!sanitized.options.proxy.contains("alice"));
    assert_eq!(
        sanitized.plugins["auth-proxy-adapter"]["hasGlobalProxyAuth"],
        true
    );
    assert_eq!(sanitized.plugins["auth-proxy-adapter"]["hasProxyAuth"], true);
    let sanitized_json = serde_json::to_string(&sanitized).unwrap();
    assert!(!sanitized_json.contains("topsecret"));
    assert!(!sanitized_json.contains("supersecret"));
    assert!(
        sanitized
            .effective_startup_url_validated(Some("http://127.0.0.1:9999/bad"), false)
            .starts_with("https://music.youtube.com")
    );
}

#[tokio::test]
async fn outbound_integrations_and_lyrics_guards() {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_millis(400))
        .build()
        .unwrap();
    let song = SongInfo {
        title: "Test".into(),
        artist: "Artist".into(),
        video_id: "dQw4w9WgXcQ".into(),
        song_duration: 180.0,
        media_type: MediaType::Audio,
        ..Default::default()
    };

    // Tuna & Lumia reject non-loopback endpoints without touching network
    assert!(
        !push_tuna_obs(
            &http,
            &TunaObsConfig {
                enabled: true,
                host: "192.0.2.1".into(),
                port: 1608,
            },
            &song,
            true,
            10.0,
        )
        .await
    );
    assert!(
        !push_lumiastream(
            &http,
            &LumiaStreamConfig {
                enabled: true,
                endpoint: "http://192.0.2.1:39231/api/send".into(),
            },
            &song,
            true,
        )
        .await
    );

    // SponsorBlock, Lyrics, Scrobbler reject disallowed external URLs
    let sb = SponsorBlockClient::new(http.clone());
    assert!(
        sb.fetch_segments(
            "dQw4w9WgXcQ",
            &SponsorBlockConfig {
                enabled: true,
                api_url: "https://evil.example".into(),
                ..Default::default()
            },
        )
        .await
        .is_err()
    );

    let lyr = LyricsClient::new(http.clone());
    assert!(
        lyr.fetch_lyrics(
            "dQw4w9WgXcQ",
            "Title",
            "Artist",
            None,
            180.0,
            &SyncedLyricsConfig {
                enabled: true,
                api_url: "https://evil.example".into(),
                ..Default::default()
            },
        )
        .await
        .is_err()
    );

    let scrob = ScrobblerClient::new(http.clone());
    let mut sc_cfg = ScrobblerConfig {
        enabled: true,
        ..Default::default()
    };
    sc_cfg.scrobblers.lastfm.enabled = true;
    sc_cfg.scrobblers.lastfm.api_key = "k".into();
    sc_cfg.scrobblers.lastfm.secret = "s".into();
    sc_cfg.scrobblers.lastfm.session_key = Some("sk".into());
    sc_cfg.scrobblers.lastfm.api_root = "https://evil.example/2.0/".into();
    let (ok, msg) = scrob.send_scrobble(&song, &sc_cfg).await.unwrap();
    assert!(!ok);
    assert!(msg.to_ascii_lowercase().contains("disallowed"));

    // SyncedLyrics: plain-only ignored when show_lyrics_even_if_inexact = false, and 503 not cached
    let hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            "/plain/api/get",
            get(|| async { Json(json!({ "plainLyrics": "Only plain text" })) }),
        )
        .route(
            "/err503/api/get",
            get({
                let hits = Arc::clone(&hits);
                move || {
                    let hits = Arc::clone(&hits);
                    async move {
                        let n = hits.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            (StatusCode::SERVICE_UNAVAILABLE, "down".to_string())
                        } else {
                            (
                                StatusCode::OK,
                                r#"{"syncedLyrics":"[00:02.00]Back"}"#.to_string(),
                            )
                        }
                    }
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let plain_res = lyr
        .fetch_lyrics(
            "vidPlain",
            "T",
            "A",
            None,
            120.0,
            &SyncedLyricsConfig {
                enabled: true,
                show_lyrics_even_if_inexact: false,
                api_url: format!("http://{addr}/plain"),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(!plain_res.synced);
    assert!(plain_res.plain_lyrics.is_none());

    let retry_cfg = SyncedLyricsConfig {
        enabled: true,
        show_lyrics_even_if_inexact: false,
        api_url: format!("http://{addr}/err503"),
        ..Default::default()
    };
    assert!(
        lyr.fetch_lyrics("vid503", "T", "A", None, 120.0, &retry_cfg)
            .await
            .is_err()
    );
    let ok_res = lyr
        .fetch_lyrics("vid503", "T", "A", None, 120.0, &retry_cfg)
        .await
        .unwrap();
    assert!(ok_res.synced);
    assert_eq!(ok_res.lines[0].text, "Back");
    srv.abort();
}

#[test]
fn frontend_backend_security_and_schema_contracts() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let read = |rel: &str| std::fs::read_to_string(manifest_dir.join(rel)).unwrap();

    let bridge = read("src/frontend/bridge.js");
    let plugins = read("src/frontend/plugins.js");
    let plugins_extra = read("src/frontend/plugins_extra.js");
    let settings = read("src/frontend/settings_ui.js");
    let plugins_css = read("src/frontend/plugins.css");

    // 1. Zero unsafe DOM sinks or dynamic eval
    for (name, src) in [
        ("bridge.js", &bridge),
        ("plugins.js", &plugins),
        ("plugins_extra.js", &plugins_extra),
        ("settings_ui.js", &settings),
    ] {
        for forbidden in [
            ".innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "eval(",
            "new Function",
        ] {
            assert!(!src.contains(forbidden), "{name} contains forbidden {forbidden}");
        }
        assert!(
            !src.contains(".postIpc("),
            "{name} must use internal __pearInternalPostIpc closure instead of .postIpc("
        );
    }

    // 2. window.__PEAR_CONTROL__ must not expose postIpc as a property or method
    let ctrl_start = bridge.find("window.__PEAR_CONTROL__ = {").unwrap();
    let ctrl_tail = &bridge[ctrl_start..];
    let boot_start = ctrl_tail.find("function boot()").unwrap();
    let ctrl_obj = &ctrl_tail[..boot_start];
    assert!(
        !ctrl_obj.contains("\n    postIpc,")
            && !ctrl_obj.contains("\n    postIpc:")
            && !ctrl_obj.contains("\n    postIpc("),
        "window.__PEAR_CONTROL__ must not expose postIpc"
    );

    // 3. Every ID in CONFIGURABLE_PLUGINS exists in registry::catalog()
    let cat_ids: HashSet<&str> = registry::catalog().iter().map(|p| p.id).collect();
    let set_start = settings.find("const CONFIGURABLE_PLUGINS = new Set([").unwrap();
    let set_end = settings[set_start..].find("]);").unwrap();
    let set_body = &settings[set_start..set_start + set_end];
    let mut found_ids = HashSet::new();
    for line in set_body.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix('"')
            && let Some(id) = rest.split('"').next()
        {
            assert!(
                cat_ids.contains(id),
                "CONFIGURABLE_PLUGINS contains unknown plugin id: {id}"
            );
            found_ids.insert(id.to_string());
        }
    }
    assert!(found_ids.len() >= 30);

    // 4. Dead toggles removed, new drawers present
    for dead in ["overrideMediaKeys", "preciseTiming", "alternativeTitles"] {
        assert!(
            !settings.contains(dead),
            "dead toggle '{dead}' still present in settings_ui.js"
        );
    }
    assert!(
        !found_ids.contains("playlist-search"),
        "empty playlist-search drawer should be removed from CONFIGURABLE_PLUGINS"
    );
    for drawer in [
        "auth-proxy-adapter",
        "tuna-obs",
        "lumiastream",
        "precise-volume",
    ] {
        assert!(
            found_ids.contains(drawer),
            "missing settings drawer for {drawer}"
        );
    }

    // 5. Key selector/DNT/perf contracts
    assert!(bridge.contains("#button-shape-like"));
    assert!(bridge.contains("repeat-mode"));
    assert!(bridge.contains("navigator.sendBeacon"));
    assert!(plugins_css.contains("animation-play-state: paused !important"));

    // 6. Verify PluginRuntimeManager channel smoke compile link
    let _unused: Option<PlayerControlCommand> = None;
}
