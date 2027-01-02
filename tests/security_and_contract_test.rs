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

    let lyr = LyricsClient::with_provider_bases(
        http.clone(),
        "http://127.0.0.1:1",
        "http://127.0.0.1:1",
    );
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
            "/plain-miss/api/search/get/web",
            get(|| async { Json(json!({ "result": { "songs": [] } })) }),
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

    let plain_lyr = LyricsClient::with_provider_bases(
        http.clone(),
        format!("http://{addr}/plain-miss"),
        format!("http://{addr}/plain-miss"),
    );
    let plain_res = plain_lyr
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
    assert!(plugins_css.contains("animation: none !important"));
    assert!(!plugins_css.contains("animation-play-state: paused !important"));
    assert!(plugins_css.contains("#pear-cmd-palette"));
    assert!(bridge.contains("__PEAR_INTERNAL_VOLUME__"));
    assert!(bridge.contains("getVideoId()"));
    assert!(plugins.contains("scaledDev"));
    assert!(plugins_extra.contains("dataset.dragging"));
    assert!(plugins_extra.contains("seekEl.dataset.dragging === \"1\""));
    assert!(plugins.contains("setPointerCapture"));
    assert!(plugins_extra.contains("setPointerCapture"));
    assert!(bridge.contains("__PEAR_LAST_CURVED_VOL__"));
    assert!(bridge.contains("markInternalVolume"));
    assert!(plugins.contains("markInternalVolumeWrite"));
    assert!(plugins_extra.contains("restoreCurvedVolume"));

    // 6. Verify PluginRuntimeManager channel smoke compile link
    let _unused: Option<PlayerControlCommand> = None;
}

#[test]
fn bug_002_007_019_025_config_dpapi_preservation_and_migration() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.json");
    std::fs::write(
        &cfg_path,
        serde_json::json!({
            "options": { "autoUpdates": false, "proxy": "dpapi:NOTHEX!!!" },
            "plugins": {
                "api-server": { "enabled": true, "secret": "dpapi:deadbeef00112233" },
                "mcp-server": { "enabled": true, "secret": "dpapi:cafebabe44556677" },
                "scrobbler": {
                    "scrobblers": {
                        "lastfm": { "secret": "s1", "sessionKey": "k1", "token": "plain-lfm-tok-test" }
                    }
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let store = ConfigStore::load_from_dir(tmp.path());
    // Plaintext lastfm.token must be migrated to DPAPI on startup, while unreadable blobs stay intact
    let raw_after = std::fs::read_to_string(&cfg_path).unwrap();
    assert!(!raw_after.contains("plain-lfm-tok-test"), "lastfm.token stayed plaintext");
    assert!(raw_after.contains("dpapi:NOTHEX!!!"), "corrupt proxy blob was wiped");
    assert!(raw_after.contains("dpapi:deadbeef00112233"), "corrupt api secret blob was wiped");
    assert!(raw_after.contains("dpapi:cafebabe44556677"), "corrupt mcp secret blob was wiped");
    // ensure_secret / ensure_mcp_secret must refuse to overwrite unreadable preserved blobs
    assert!(api_server::ensure_secret(&store).is_empty());
    assert!(mcp_server::ensure_mcp_secret(&store).is_empty());
    store.update(|c| c.window_size.width = 1280);
    let raw_saved = std::fs::read_to_string(&cfg_path).unwrap();
    assert!(raw_saved.contains("dpapi:NOTHEX!!!"));
    assert!(raw_saved.contains("dpapi:deadbeef00112233"));
    assert!(raw_saved.contains("dpapi:cafebabe44556677"));

    // BUG-025: invalid option JSON type must not bump version
    let v0 = store.version();
    assert!(!store.set_option_value("alwaysOnTop", &json!("not-a-bool")));
    assert_eq!(store.version(), v0);

    // BUG-013: merge_json null deletes key
    let mut target = json!({ "profiles": { "dev1": { "label": "HP" }, "dev2": { "label": "Spk" } } });
    ripepear::config::merge_json(&mut target, &json!({ "profiles": { "dev1": null } }));
    assert!(target["profiles"].get("dev1").is_none());
    assert!(target["profiles"].get("dev2").is_some());

    // BUG-019: second corrupt config rotates old backup instead of dropping new corrupt data
    let dc = TempDir::new().unwrap();
    std::fs::write(dc.path().join("config.json.corrupt"), "{OLD_CORRUPT}").unwrap();
    std::fs::write(dc.path().join("config.json"), "{NEW_CORRUPT_DATA}").unwrap();
    let _dc_store = ConfigStore::load_from_dir(dc.path());
    let cur_corrupt = std::fs::read_to_string(dc.path().join("config.json.corrupt")).unwrap();
    assert_eq!(cur_corrupt, "{NEW_CORRUPT_DATA}");
    let has_old_rotated = std::fs::read_dir(dc.path())
        .unwrap()
        .flatten()
        .any(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.starts_with("config.json.corrupt.")
                && std::fs::read_to_string(e.path()).ok().as_deref() == Some("{OLD_CORRUPT}")
        });
    assert!(has_old_rotated, "previous corrupt backup should be rotated");
}

#[test]
fn bug_010_026_027_028_security_and_history_and_downloader_regressions() {
    // BUG-010: Host header strict port parsing
    assert!(security::is_valid_loopback_host_header("127.0.0.1:26538"));
    assert!(security::is_valid_loopback_host_header("[::1]:26538"));
    assert!(security::is_valid_loopback_host_header("[::1]"));
    assert!(!security::is_valid_loopback_host_header("[::1]:abc"));
    assert!(!security::is_valid_loopback_host_header("[::1]:"));
    assert!(!security::is_valid_loopback_host_header("127.0.0.1:99999"));
    assert!(!security::is_valid_loopback_host_header("127.0.0.1:0"));
    assert!(!security::is_valid_loopback_host_header("localhost:1:2"));

    // BUG-027: ADS path & reserved stems
    assert!(!security::is_safe_local_dir_path(r"C:\Music:stream"));
    assert!(security::is_unc_or_traversal_path(r"C:\Themes\dark.css:stream"));
    assert_eq!(ripepear::plugins::downloader::sanitize_filename("CON .mp3"), "_CON .mp3");
    assert_eq!(ripepear::plugins::downloader::sanitize_filename("CONIN$"), "_CONIN$");
    assert_eq!(ripepear::plugins::downloader::sanitize_filename("CONOUT$"), "_CONOUT$");

    // BUG-028: exact host and default HTTPS port
    assert!(security::is_allowed_external_api_url(
        "https://lrclib.net/api/get",
        &["lrclib.net"]
    ));
    assert!(security::is_allowed_external_api_url(
        "https://lrclib.net:443/api/get",
        &["lrclib.net"]
    ));
    assert!(!security::is_allowed_external_api_url(
        "https://sub.lrclib.net/api/get",
        &["lrclib.net"]
    ));
    assert!(!security::is_allowed_external_api_url(
        "https://lrclib.net:8443/api/get",
        &["lrclib.net"]
    ));

    // BUG-026: CSV leading space/newline formula guard & M3U scheme guard
    let tmp = TempDir::new().unwrap();
    let mut store = HistoryStore::load(tmp.path().join("history.json"));
    store.record_in_memory(
        HistoryEntry {
            video_id: "vid12345678".into(),
            title: " =cmd|'/C calc'!A0".into(),
            artist: "\n=1+1".into(),
            album: Some("ok\n+2+2".into()),
            duration: 120.0,
            played_at_unix: 1,
            url: "file:///C:/Windows/win.ini".into(),
        },
        10,
    );
    let csv = store.export_csv();
    assert!(csv.contains("' =cmd|'/C calc'!A0"), "leading-space formula unguarded: {csv}");
    assert!(csv.contains("'\n'=1+1") || csv.contains("\"\'\n\'=1+1\""), "newline formula unguarded: {csv}");
    assert!(csv.contains("ok\n'+2+2"), "embedded newline formula unguarded: {csv}");
    let m3u = store.export_m3u();
    assert!(!m3u.contains("file://"), "M3U leaked file:// URL: {m3u}");
    assert!(m3u.contains("https://music.youtube.com/watch?v=vid12345678"));
}

#[tokio::test]
async fn bug_008_009_006_updater_scrobbler_and_reconcile_shutdown() {
    // BUG-008: reject downgrade before network
    let dead_proxy_http = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all("http://127.0.0.1:1").unwrap())
        .build()
        .unwrap();
    let old_info = UpdateInfo {
        version: "0.1.0".into(),
        tag: "v0.1.0".into(),
        download_url:
            "https://github.com/YaPrivetik/RipePear/releases/download/v0.1.0/ripepear.exe".into(),
        html_url: "https://github.com/YaPrivetik/RipePear/releases/tag/v0.1.0".into(),
        expected_sha256: Some("0".repeat(64)),
        expected_sig_url: Some(
            "https://github.com/YaPrivetik/RipePear/releases/download/v0.1.0/ripepear.exe.sig"
                .into(),
        ),
    };
    let err = download_and_stage_update_verified(&dead_proxy_http, &old_info)
        .await
        .unwrap_err();
    assert!(err.to_ascii_lowercase().contains("downgrade"), "unexpected err: {err}");

    // BUG-008: tag mismatch rejected before network
    let mismatch_info = UpdateInfo {
        version: "9.9.9".into(),
        tag: "v9.9.9".into(),
        download_url:
            "https://github.com/YaPrivetik/RipePear/releases/download/v0.9.9/ripepear.exe".into(),
        html_url: "https://github.com/YaPrivetik/RipePear/releases/tag/v9.9.9".into(),
        expected_sha256: Some("0".repeat(64)),
        expected_sig_url: Some(
            "https://github.com/YaPrivetik/RipePear/releases/download/v9.9.9/ripepear.exe.sig"
                .into(),
        ),
    };
    let err2 = download_and_stage_update_verified(&dead_proxy_http, &mismatch_info)
        .await
        .unwrap_err();
    assert!(err2.to_ascii_lowercase().contains("tag"), "unexpected err: {err2}");

    // BUG-009: scrobbler refuses 307 redirect and rejects truncated JSON
    let redir_hits = Arc::new(AtomicUsize::new(0));
    let target_app = Router::new().route(
        "/trap",
        axum::routing::post({
            let redir_hits = Arc::clone(&redir_hits);
            move || {
                let redir_hits = Arc::clone(&redir_hits);
                async move {
                    redir_hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({}))
                }
            }
        }),
    );
    let target_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target_addr = target_listener.local_addr().unwrap();
    let target_srv = tokio::spawn(async move {
        let _ = axum::serve(target_listener, target_app).await;
    });
    let redir_url = format!("http://{target_addr}/trap");
    let mock_app = Router::new()
        .route(
            "/trunc",
            axum::routing::post(|| async { (StatusCode::OK, "{\"error\":") }),
        )
        .route(
            "/redir",
            axum::routing::post(move || {
                let redir_url = redir_url.clone();
                async move {
                    (
                        StatusCode::TEMPORARY_REDIRECT,
                        [(axum::http::header::LOCATION, redir_url)],
                        "",
                    )
                }
            }),
        );
    let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = mock_listener.local_addr().unwrap();
    let mock_srv = tokio::spawn(async move {
        let _ = axum::serve(mock_listener, mock_app).await;
    });

    let scrob = ScrobblerClient::new(reqwest::Client::new());
    let song = SongInfo {
        title: "Test".into(),
        artist: "Artist".into(),
        video_id: "dQw4w9WgXcQ".into(),
        song_duration: 180.0,
        media_type: MediaType::Audio,
        ..Default::default()
    };
    let mut cfg = ScrobblerConfig { enabled: true, ..Default::default() };
    cfg.scrobblers.lastfm.enabled = true;
    cfg.scrobblers.lastfm.api_key = "k".into();
    cfg.scrobblers.lastfm.secret = "s".into();
    cfg.scrobblers.lastfm.session_key = Some("sk".into());
    cfg.scrobblers.lastfm.api_root = format!("http://{mock_addr}/trunc");
    let (ok_trunc, _) = scrob.send_scrobble(&song, &cfg).await.unwrap();
    assert!(!ok_trunc, "truncated JSON must not report success");

    cfg.scrobblers.lastfm.api_root = format!("http://{mock_addr}/redir");
    let (ok_redir, _) = scrob.send_scrobble(&song, &cfg).await.unwrap();
    assert!(!ok_redir, "307 redirect must fail");
    assert_eq!(redir_hits.load(Ordering::SeqCst), 0, "redirect target was hit");
    mock_srv.abort();
    target_srv.abort();

    // BUG-006: reconcile_api_server racing shutdown() leaves no orphan listening port
    for _ in 0..10 {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        store.update(|c| {
            c.set_plugin_config(
                "api-server",
                &ApiServerConfig {
                    enabled: true,
                    hostname: "127.0.0.1".into(),
                    port: 0,
                    ..Default::default()
                },
            );
        });
        let (cmd_tx, _cmd_rx) = mpsc::channel(8);
        let (notify_tx, mut notify_rx) = mpsc::channel(16);
        let mgr = ripepear::plugins::PluginRuntimeManager::new(
            store,
            SharedPlayerState::new(),
            cmd_tx,
            notify_tx,
            true,
            false,
        );
        let m1 = Arc::clone(&mgr);
        let r = tokio::spawn(async move { m1.reconcile_api_server().await });
        mgr.shutdown().await;
        let _ = r.await;
        while let Ok(notif) = notify_rx.try_recv() {
            if let ripepear::plugins::BackendNotification::ApiServerStatus {
                bound_addr: Some(addr),
                ..
            } = notif
            {
                assert!(
                    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(100)).is_err(),
                    "orphan listening API port left open after shutdown: {addr}"
                );
            }
        }
    }
}

#[test]
fn bug_011_ws_validate_remote_command_bounds() {
    assert!(api_server::validate_remote_command(&PlayerControlCommand::SeekTo(120.0)).is_ok());
    assert!(api_server::validate_remote_command(&PlayerControlCommand::SeekTo(999_999.0)).is_err());
    assert!(api_server::validate_remote_command(&PlayerControlCommand::SeekTo(f64::NAN)).is_err());
    assert!(api_server::validate_remote_command(&PlayerControlCommand::SetVolume(101)).is_err());
    assert!(api_server::validate_remote_command(&PlayerControlCommand::Search("a".repeat(257))).is_err());
    assert!(api_server::validate_remote_command(&PlayerControlCommand::Search("я".repeat(200))).is_ok());
}

#[tokio::test]
async fn pass2_remediation_regressions_hyp004_hyp005_hyp006_brk001_crit022() {
    // HYP-004: tag vs version semver mismatch & prerelease rejected before network
    let dead_proxy_http = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all("http://127.0.0.1:1").unwrap())
        .build()
        .unwrap();
    let tag_ver_mismatch = UpdateInfo {
        version: "9.9.8".into(),
        tag: "v9.9.9".into(),
        download_url:
            "https://github.com/YaPrivetik/RipePear/releases/download/v9.9.9/ripepear.exe".into(),
        html_url: "https://github.com/YaPrivetik/RipePear/releases/tag/v9.9.9".into(),
        expected_sha256: Some("0".repeat(64)),
        expected_sig_url: Some(
            "https://github.com/YaPrivetik/RipePear/releases/download/v9.9.9/ripepear.exe.sig"
                .into(),
        ),
    };
    let err = download_and_stage_update_verified(&dead_proxy_http, &tag_ver_mismatch)
        .await
        .unwrap_err();
    assert!(err.contains("does not match"), "expected mismatch err: {err}");

    let prerelease = UpdateInfo {
        version: "9.9.9-rc.1".into(),
        tag: "v9.9.9-rc.1".into(),
        download_url:
            "https://github.com/YaPrivetik/RipePear/releases/download/v9.9.9-rc.1/ripepear.exe".into(),
        html_url: "https://github.com/YaPrivetik/RipePear/releases/tag/v9.9.9-rc.1".into(),
        expected_sha256: Some("0".repeat(64)),
        expected_sig_url: Some(
            "https://github.com/YaPrivetik/RipePear/releases/download/v9.9.9-rc.1/ripepear.exe.sig"
                .into(),
        ),
    };
    let err_pre = download_and_stage_update_verified(&dead_proxy_http, &prerelease)
        .await
        .unwrap_err();
    assert!(
        err_pre.to_ascii_lowercase().contains("prerelease")
            || err_pre.contains("non-newer"),
        "expected prerelease rejection: {err_pre}"
    );

    // HYP-005: removing plugin entry in memory must NOT drop preserved DPAPI blob on save()
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.json");
    std::fs::write(
        &cfg_path,
        json!({
            "plugins": {
                "auth-proxy-adapter": { "enabled": true, "proxy": "dpapi:deadbeef" }
            }
        })
        .to_string(),
    )
    .unwrap();
    let store = ConfigStore::load_from_dir(tmp.path());
    store.update(|c| {
        c.plugins.remove("auth-proxy-adapter");
    });
    let disk_after = std::fs::read_to_string(&cfg_path).unwrap();
    assert!(disk_after.contains("dpapi:deadbeef"), "preserved blob dropped when plugin entry removed: {disk_after}");

    // BRK-001: allow_local_and_about only permits about:blank, loopback, or music.youtube.com
    let cfg = store.get();
    assert_eq!(
        cfg.effective_startup_url_validated(Some("about:blank"), true),
        "about:blank"
    );
    assert_eq!(
        cfg.effective_startup_url_validated(Some("http://127.0.0.1:8080/test"), true),
        "http://127.0.0.1:8080/test"
    );
    assert_eq!(
        cfg.effective_startup_url_validated(Some("http://evil.example"), true),
        "https://music.youtube.com"
    );

    // CRIT-022: CSV formula guard strips leading UTF-8 BOM
    let mut hstore = HistoryStore::load(tmp.path().join("history.json"));
    hstore.record_in_memory(
        HistoryEntry {
            video_id: "bomvid12345".into(),
            title: "\u{FEFF}=cmd|'/C calc'!A0".into(),
            artist: "Safe".into(),
            album: None,
            duration: 60.0,
            played_at_unix: 1,
            url: "https://music.youtube.com/watch?v=bomvid12345".into(),
        },
        10,
    );
    let csv = hstore.export_csv();
    assert!(csv.contains("'\u{FEFF}=cmd|'/C calc'!A0"), "BOM-prefixed formula unguarded: {csv}");

    // HYP-006: HTTP POST /api/v1/volume rejects >100 with 400 (matching WS)
    let api_dir = TempDir::new().unwrap();
    let api_store = ConfigStore::load_from_dir(api_dir.path());
    api_store.update(|c| {
        c.set_plugin_config(
            "api-server",
            &ApiServerConfig {
                enabled: true,
                hostname: "127.0.0.1".into(),
                port: 0,
                auth_strategy: AuthStrategy::None,
                ..Default::default()
            },
        );
    });
    let (cmd_tx, _cmd_rx) = mpsc::channel(8);
    let state = ApiState {
        player: SharedPlayerState::new(),
        config_store: api_store,
        cmd_tx,
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = api_server::serve_with_listener_options(listener, state, false).await;
    });
    let resp = reqwest::Client::new()
        .post(format!("http://{addr}/api/v1/volume"))
        .json(&json!({ "volume": 250 }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    srv.abort();
}

#[tokio::test]
async fn pass3_regressions_utf8_normalize_empty_dpapi_and_empty_host() {
    // Pass 3 Major: normalize_ytm_url must never panic on multi-byte UTF-8 straddling byte 15
    let cyr = "https://пример-сайта.рф/трек";
    let norm = ripepear::config::normalize_ytm_url(cyr);
    assert_eq!(norm, cyr);
    assert_eq!(
        ripepear::config::normalize_ytm_url("YouTubeMusic://watch?v=abc"),
        "https://music.youtube.com/watch?v=abc"
    );

    // Pass 3 Major: register_client_and_issue_token must fail closed with 503 when DPAPI blob unreadable
    let tmp = TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("config.json"),
        json!({
            "plugins": {
                "api-server": { "enabled": true, "secret": "dpapi:deadbeef00112233", "authorizedClients": [] }
            }
        })
        .to_string(),
    )
    .unwrap();
    let store = ConfigStore::load_from_dir(tmp.path());
    let err = api_server::register_client_and_issue_token(&store, "client-a").unwrap_err();
    assert_eq!(err, StatusCode::SERVICE_UNAVAILABLE);
    let api_cfg: ApiServerConfig = store.plugin_config("api-server");
    assert!(api_cfg.authorized_clients.is_empty());

    // Pass 3 Minor: empty hostname binds loopback and must still enforce Host header check
    let tmp2 = TempDir::new().unwrap();
    let store2 = ConfigStore::load_from_dir(tmp2.path());
    store2.update(|c| {
        c.set_plugin_config(
            "api-server",
            &ApiServerConfig {
                enabled: true,
                hostname: String::new(),
                port: 0,
                auth_strategy: AuthStrategy::None,
                ..Default::default()
            },
        );
    });
    let (tx, _rx) = mpsc::channel(8);
    let state = ApiState {
        player: SharedPlayerState::new(),
        config_store: store2,
        cmd_tx: tx,
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = api_server::serve_with_listener_options(listener, state, false).await;
    });
    let bad_host = reqwest::Client::new()
        .get(format!("http://{addr}/api/v1/health"))
        .header("Host", "evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_host.status(), StatusCode::FORBIDDEN);
    srv.abort();

    // Pass 3 Minor: WS AddToQueue validation
    assert!(
        api_server::validate_remote_command(&PlayerControlCommand::AddToQueue {
            video_id: "bad!".into(),
            insert_next: false,
        })
        .is_err()
    );
    assert!(
        api_server::validate_remote_command(&PlayerControlCommand::AddToQueue {
            video_id: "dQw4w9WgXcQ".into(),
            insert_next: false,
        })
        .is_ok()
    );
}

#[tokio::test]
async fn plugin_pass_regressions_backend_contracts() {
    // 1. SharedPlayerState::update_song emits MetadataUpdated on duration enrichment (without resetting track)
    let shared = SharedPlayerState::new();
    let mut rx = shared.subscribe();
    let song_v1 = SongInfo {
        title: "Track One".into(),
        artist: "Artist One".into(),
        video_id: "vidEnrich01".into(),
        song_duration: 0.0,
        ..Default::default()
    };
    assert!(shared.update_song(song_v1.clone()).await);
    assert!(matches!(rx.recv().await.unwrap(), ripepear::song_info::PlayerEvent::VideoChanged { .. }));
    let mut song_enriched = song_v1;
    song_enriched.song_duration = 210.0;
    assert!(!shared.update_song(song_enriched).await);
    assert!(matches!(rx.recv().await.unwrap(), ripepear::song_info::PlayerEvent::MetadataUpdated { song } if (song.song_duration - 210.0).abs() < 1e-6));

    // 2. proxy::normalize_proxy_url + reqwest socks feature compiles and constructs proxy
    assert_eq!(
        ripepear::plugins::proxy::normalize_proxy_url("  127.0.0.1:8080  ").as_deref(),
        Some("http://127.0.0.1:8080")
    );
    assert!(ripepear::plugins::proxy::normalize_proxy_url("   ").is_none());
    assert!(reqwest::Proxy::all("socks5://127.0.0.1:1080").is_ok());

    // 3. SponsorBlock empty categories returns Ok(vec![]) immediately without hitting network
    let sb = SponsorBlockClient::new(reqwest::Client::new());
    let segs = sb
        .fetch_segments(
            "dQw4w9WgXcQ",
            &SponsorBlockConfig {
                enabled: true,
                api_url: "https://evil.example".into(),
                categories: Vec::new(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(segs.is_empty());

    // 4. Scrobbler: Libre.fm auth URL, empty title/artist rejection, NaN position safety
    let libre_auth = ScrobblerClient::lastfm_auth_url_for_root("key1", "tok1", "https://libre.fm/2.0/");
    assert!(libre_auth.starts_with("https://libre.fm/api/auth/?"), "got {libre_auth}");
    let scrob_cfg = ScrobblerConfig { enabled: true, ..Default::default() };
    assert!(!ripepear::plugins::scrobbler::should_scrobble_media(
        &SongInfo { video_id: "dQw4w9WgXcQ".into(), title: "   ".into(), artist: "Artist".into(), song_duration: 180.0, ..Default::default() },
        &scrob_cfg
    ));
    let mut s_tracker = ripepear::plugins::scrobbler::ScrobbleTracker::default();
    let valid_song = SongInfo { video_id: "dQw4w9WgXcQ".into(), title: "T".into(), artist: "A".into(), song_duration: 180.0, ..Default::default() };
    s_tracker.on_track_changed("dQw4w9WgXcQ");
    assert!(!s_tracker.on_position(f64::NAN, &valid_song, &scrob_cfg));

    // 5. Shortcuts: MediaTrackNext / MediaTrackPrevious accepted
    assert!(ripepear::plugins::shortcuts::parse_accelerator("MediaTrackNext").is_some());
    assert!(ripepear::plugins::shortcuts::parse_accelerator("MediaTrackPrevious").is_some());

    // 6. Notifications: urgency="high" sets duration="long"
    let xml_high = ripepear::plugins::notifications::build_toast_xml_localized("T", "A", None, "high", false, "Next");
    assert!(xml_high.contains(r#"duration="long""#), "xml={xml_high}");

    // 7. LocalHistory: NaN position ignored safely
    let mut h_tracker = ripepear::plugins::local_history::HistoryTracker::default();
    let h_cfg = ripepear::plugins::local_history::LocalHistoryConfig { enabled: true, min_play_secs: 5, max_entries: 100 };
    h_tracker.on_track_changed(&valid_song);
    assert!(!h_tracker.on_position(f64::NAN, &valid_song, &h_cfg));

    // 8. SyncedLyrics auto mode: plain-only LRCLIB does NOT block NetEase synced when show_lyrics_even_if_inexact=false
    let app_lyr = Router::new()
        .route("/api/get", get(|| async { Json(json!({ "plainLyrics": "Only plain text" })) }))
        .route("/api/search/get/web", get(|| async { Json(json!({ "result": { "songs": [{ "id": 123 }] } })) }))
        .route("/api/song/lyric", get(|| async { Json(json!({ "lrc": { "lyric": "[00:01.00]Synced NetEase" } })) }));
    let lyr_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let lyr_addr = lyr_listener.local_addr().unwrap();
    let lyr_srv = tokio::spawn(async move { let _ = axum::serve(lyr_listener, app_lyr).await; });
    let lyr_base = format!("http://{lyr_addr}");
    let lyr_client = LyricsClient::with_provider_bases(reqwest::Client::new(), lyr_base.clone(), lyr_base.clone());
    let lyr_res = lyr_client
        .fetch_lyrics(
            "auto_fb",
            "Track",
            "Artist",
            None,
            180.0,
            &SyncedLyricsConfig {
                enabled: true,
                source: "auto".into(),
                show_lyrics_even_if_inexact: false,
                api_url: lyr_base.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(lyr_res.synced, "expected synced fallback from NetEase, got {lyr_res:?}");
    assert_eq!(lyr_res.source.as_deref(), Some("NetEase"));

    let lyr_res_plain_ok = lyr_client
        .fetch_lyrics(
            "auto_fb_plain",
            "Track",
            "Artist",
            None,
            180.0,
            &SyncedLyricsConfig {
                enabled: true,
                source: "auto".into(),
                show_lyrics_even_if_inexact: true,
                api_url: lyr_base.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(
        lyr_res_plain_ok.synced,
        "auto mode must keep searching for synced lyrics even when plain text is allowed, got {lyr_res_plain_ok:?}"
    );
    lyr_srv.abort();

    let app_plain = Router::new()
        .route("/api/get", get(|| async { Json(json!({ "plainLyrics": "LRCLIB plain wins" })) }))
        .route("/api/search/get/web", get(|| async { Json(json!({ "result": { "songs": [] } })) }))
        .route("/v1/Artist/Track", get(|| async { Json(json!({ "lyrics": "OVH should not overwrite" })) }));
    let plain_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let plain_addr = plain_listener.local_addr().unwrap();
    let plain_srv = tokio::spawn(async move { let _ = axum::serve(plain_listener, app_plain).await; });
    let plain_base = format!("http://{plain_addr}");
    let plain_client = LyricsClient::with_provider_bases(reqwest::Client::new(), plain_base.clone(), plain_base.clone());
    let plain_kept = plain_client
        .fetch_lyrics(
            "auto_plain_keep",
            "Track",
            "Artist",
            None,
            180.0,
            &SyncedLyricsConfig {
                enabled: true,
                source: "auto".into(),
                show_lyrics_even_if_inexact: true,
                api_url: plain_base.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(plain_kept.source.as_deref(), Some("LRCLIB"));
    assert_eq!(plain_kept.plain_lyrics.as_deref(), Some("LRCLIB plain wins"));
    plain_srv.abort();

    // 9. API server WS closes cleanly on shutdown_rx without waiting for abort
    let api_dir = TempDir::new().unwrap();
    let api_store = ConfigStore::load_from_dir(api_dir.path());
    api_store.update(|c| {
        c.set_plugin_config("api-server", &ApiServerConfig {
            enabled: true,
            hostname: "127.0.0.1".into(),
            port: 0,
            auth_strategy: AuthStrategy::None,
            ..Default::default()
        });
    });
    let (cmd_tx, _cmd_rx) = mpsc::channel(8);
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let api_state = ApiState { player: SharedPlayerState::new(), config_store: api_store, cmd_tx };
    let api_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_addr = api_listener.local_addr().unwrap();
    let api_srv = tokio::spawn(async move {
        let _ = api_server::serve_with_listener_graceful(api_listener, api_state, false, stop_rx).await;
    });
    let (mut ws_stream, _) = tokio_tungstenite::connect_async(format!("ws://{api_addr}/api/v1/ws")).await.unwrap();
    use futures_util::StreamExt;
    let _first = ws_stream.next().await;
    stop_tx.send_replace(true);
    let closed_frame = tokio::time::timeout(Duration::from_millis(400), ws_stream.next()).await;
    assert!(closed_frame.is_ok(), "WS did not receive Close frame promptly on shutdown");
    assert!(tokio::time::timeout(Duration::from_millis(400), api_srv).await.is_ok());

    // 10. MCP get_lyrics with explicit title must not inherit current_song's duration or videoId
    let mcp_dir = TempDir::new().unwrap();
    let mcp_store = ConfigStore::load_from_dir(mcp_dir.path());
    mcp_store.update(|c| {
        c.set_plugin_config("mcp-server", &McpServerConfig {
            enabled: true,
            hostname: "127.0.0.1".into(),
            port: 0,
            auth_required: false,
            ..Default::default()
        });
        c.set_plugin_config("synced-lyrics", &SyncedLyricsConfig {
            enabled: true,
            source: "ytmusic".into(),
            api_url: "http://127.0.0.1:1".into(),
            ..Default::default()
        });
    });
    let captured_query = Arc::new(tokio::sync::Mutex::new(String::new()));
    let cap_clone = Arc::clone(&captured_query);
    let app_mcp_lyr = Router::new()
        .route("/api/get", get(move |axum::extract::RawQuery(q): axum::extract::RawQuery| {
            let cap_clone = Arc::clone(&cap_clone);
            async move {
                *cap_clone.lock().await = q.unwrap_or_default();
                Json(json!({ "syncedLyrics": "[00:01.00]Other track" }))
            }
        }));
    let ml_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ml_addr = ml_listener.local_addr().unwrap();
    let ml_srv = tokio::spawn(async move { let _ = axum::serve(ml_listener, app_mcp_lyr).await; });
    mcp_store.update(|c| {
        c.set_plugin_config("synced-lyrics", &SyncedLyricsConfig {
            enabled: true,
            source: "ytmusic".into(),
            api_url: format!("http://{ml_addr}"),
            ..Default::default()
        });
    });
    let mcp_player = SharedPlayerState::new();
    mcp_player.update_song(SongInfo {
        title: "Current Song".into(),
        artist: "Current Artist".into(),
        video_id: "currVid1234".into(),
        song_duration: 245.0,
        ..Default::default()
    }).await;
    let (m_tx, _m_rx) = mpsc::channel(8);
    let mcp_state = McpState::new(
        mcp_player,
        mcp_store,
        m_tx.clone(),
        reqwest::Client::new(),
        LyricsClient::with_provider_bases(reqwest::Client::new(), format!("http://{ml_addr}"), format!("http://{ml_addr}")),
        Arc::new(tokio::sync::Mutex::new(HistoryStore::load(mcp_dir.path().join("h.json")))),
        mcp_server::BridgeRpcHub::new(m_tx, true),
    );
    let mcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mcp_addr = mcp_listener.local_addr().unwrap();
    let mcp_srv = tokio::spawn(async move { let _ = mcp_server::serve_with_listener(mcp_listener, mcp_state).await; });
    let resp = reqwest::Client::new()
        .post(format!("http://{mcp_addr}/mcp"))
        .header("Content-Type", "application/json")
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "get_lyrics", "arguments": { "title": "Other Song" } }
        }))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let q_str = captured_query.lock().await.clone();
    assert!(!q_str.contains("duration="), "explicit title leaked current_song duration: {q_str}");
    assert!(!q_str.contains("Current"), "explicit title leaked current_song artist: {q_str}");
    assert_eq!(resp["result"]["structuredContent"]["videoId"], "");
    assert_eq!(resp["result"]["structuredContent"]["synced"], true);
    ml_srv.abort();
    mcp_srv.abort();
}
