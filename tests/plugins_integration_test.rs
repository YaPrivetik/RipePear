use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use ripepear::config::ConfigStore;
use ripepear::frontend;
use ripepear::plugins::integrations::{self, LumiaStreamConfig, TunaObsConfig};
use ripepear::plugins::scrobbler::{ScrobblerClient, ScrobblerConfig};
use ripepear::plugins::sponsorblock::{SponsorBlockClient, SponsorBlockConfig};
use ripepear::plugins::synced_lyrics::{LyricsClient, SyncedLyricsConfig};
use ripepear::song_info::{MediaType, SongInfo};
use tempfile::TempDir;
use tokio::sync::Mutex;

#[derive(Clone, Default)]
struct MockState {
    sb_hits: Arc<AtomicUsize>,
    lastfm_calls: Arc<Mutex<Vec<HashMap<String, String>>>>,
    lb_calls: Arc<Mutex<Vec<(String, serde_json::Value)>>>,
    webhook_hits: Arc<Mutex<Vec<serde_json::Value>>>,
}

async fn sb_handler(
    State(st): State<MockState>,
    Query(_q): Query<HashMap<String, String>>,
) -> Json<serde_json::Value> {
    st.sb_hits.fetch_add(1, Ordering::SeqCst);
    Json(serde_json::json!([
        { "segment": [15.0, 30.0], "category": "sponsor", "UUID": "u2" },
        { "segment": [0.0, 18.0], "category": "intro", "UUID": "u1" }
    ]))
}

async fn lrclib_get_handler() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "syncedLyrics": "[00:05.00]Hello world\n[00:12.50]Second line",
        "plainLyrics": "Hello world\nSecond line"
    }))
}

async fn lastfm_handler(
    State(st): State<MockState>,
    Form(form): Form<HashMap<String, String>>,
) -> Json<serde_json::Value> {
    st.lastfm_calls.lock().await.push(form);
    Json(serde_json::json!({ "ok": true }))
}

async fn listenbrainz_handler(
    State(st): State<MockState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    st.lb_calls.lock().await.push((auth, body));
    Json(serde_json::json!({ "status": "ok" }))
}

async fn webhook_handler(
    State(st): State<MockState>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    st.webhook_hits.lock().await.push(body);
    Json(serde_json::json!({ "ok": true }))
}

#[tokio::test]
async fn backend_plugins_http_integrations_end_to_end() {
    let state = MockState::default();
    let app = Router::new()
        .route("/api/skipSegments", get(sb_handler))
        .route("/api/get", get(lrclib_get_handler))
        .route("/lastfm", post(lastfm_handler))
        .route("/lb/1/submit-listens", post(listenbrainz_handler))
        .route("/", post(webhook_handler))
        .route("/lumia", post(webhook_handler))
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base = format!("http://{addr}");
    let http = reqwest::Client::new();

    // 1. SponsorBlock fetch + merge + cache
    let sb_client = SponsorBlockClient::new(http.clone());
    let sb_cfg = SponsorBlockConfig {
        enabled: true,
        api_url: base.clone(),
        ..Default::default()
    };
    let segs = sb_client.fetch_segments("vid123", &sb_cfg).await.unwrap();
    assert_eq!(segs.len(), 1);
    assert_eq!(segs[0].start, 0.0);
    assert_eq!(segs[0].end, 30.0);
    // Second call uses cache -> sb_hits stays 1
    let _ = sb_client.fetch_segments("vid123", &sb_cfg).await.unwrap();
    assert_eq!(state.sb_hits.load(Ordering::SeqCst), 1);

    // 2. Synced Lyrics LRCLIB fetch + parse
    let lyr_client = LyricsClient::with_provider_bases(http.clone(), base.clone(), base.clone());
    let lyr_cfg = SyncedLyricsConfig {
        enabled: true,
        source: "lrclib".into(),
        api_url: base.clone(),
        ..Default::default()
    };
    let lyr = lyr_client
        .fetch_lyrics("vid123", "Hello", "Artist", None, 120.0, &lyr_cfg)
        .await
        .unwrap();
    assert!(lyr.synced);
    assert_eq!(lyr.lines.len(), 2);
    assert_eq!(lyr.lines[0].text, "Hello world");
    assert!((lyr.lines[1].time_secs - 12.5).abs() < 1e-6);

    // 3. Scrobbler (Last.fm + ListenBrainz)
    let song = SongInfo {
        title: "Track One".into(),
        artist: "Synth Band".into(),
        album: Some("LP".into()),
        video_id: "vid123".into(),
        song_duration: 180.0,
        media_type: MediaType::Audio,
        ..Default::default()
    };
    let scrobbler = ScrobblerClient::new(http.clone());
    let mut scrob_cfg = ScrobblerConfig {
        enabled: true,
        ..Default::default()
    };
    scrob_cfg.scrobblers.lastfm.enabled = true;
    scrob_cfg.scrobblers.lastfm.api_root = format!("{base}/lastfm");
    scrob_cfg.scrobblers.lastfm.api_key = "test-lfm-key".into();
    scrob_cfg.scrobblers.lastfm.secret = "test-lfm-secret".into();
    scrob_cfg.scrobblers.lastfm.session_key = Some("sk-test".into());
    scrob_cfg.scrobblers.listenbrainz.enabled = true;
    scrob_cfg.scrobblers.listenbrainz.api_root = format!("{base}/lb/1/submit-listens");
    scrob_cfg.scrobblers.listenbrainz.token = Some("lb-tok".into());

    scrobbler.send_now_playing(&song, &scrob_cfg).await;
    scrobbler.send_scrobble(&song, &scrob_cfg).await;

    let lfm = state.lastfm_calls.lock().await;
    assert_eq!(lfm.len(), 2);
    assert_eq!(lfm[0]["method"], "track.updateNowPlaying");
    assert_eq!(lfm[1]["method"], "track.scrobble");
    assert_eq!(lfm[1]["api_sig"].len(), 32);

    let lb = state.lb_calls.lock().await;
    assert_eq!(lb.len(), 2);
    assert_eq!(lb[0].0, "Token lb-tok");
    assert_eq!(lb[0].1["listen_type"], "playing_now");
    assert_eq!(lb[1].1["listen_type"], "single");

    // 4. Tuna OBS & Lumia Stream webhooks
    let tuna_cfg = TunaObsConfig {
        enabled: true,
        host: "127.0.0.1".into(),
        port: addr.port(),
    };
    integrations::push_tuna_obs(&http, &tuna_cfg, &song, true, 22.0).await;

    let lumia_cfg = LumiaStreamConfig {
        enabled: true,
        endpoint: format!("{base}/lumia"),
    };
    integrations::push_lumiastream(&http, &lumia_cfg, &song, true).await;

    let hooks = state.webhook_hits.lock().await;
    assert_eq!(hooks.len(), 2);
}

#[test]
fn custom_css_theme_is_loaded_into_bootstrap_script() {
    let tmp = TempDir::new().unwrap();
    let theme_path = tmp.path().join("neon.css");
    std::fs::write(&theme_path, "body { --pear-test-theme: #ff00aa; }").unwrap();

    let store = ConfigStore::load_from_dir(tmp.path());
    store.update(|c| {
        c.options.themes.push(theme_path.to_string_lossy().into_owned());
    });
    let themes = store.load_theme_css();
    assert_eq!(themes.len(), 1);
    let script = frontend::build_initialization_script(&store.get(), &themes);
    assert!(script.contains("--pear-test-theme: #ff00aa"));
}

#[tokio::test]
async fn lastfm_oauth_token_and_session_exchange() {
    use ripepear::plugins::scrobbler::LastFmConfig;

    async fn lfm_oauth_handler(Form(form): Form<HashMap<String, String>>) -> Json<serde_json::Value> {
        match form.get("method").map(String::as_str) {
            Some("auth.getToken") => Json(serde_json::json!({ "token": "tok_abc_123" })),
            Some("auth.getSession") => {
                assert_eq!(form.get("token").map(String::as_str), Some("tok_abc_123"));
                Json(serde_json::json!({ "session": { "name": "user", "key": "sk_live_999" } }))
            }
            _ => Json(serde_json::json!({ "error": 6, "message": "unknown" })),
        }
    }

    let app = Router::new().route("/2.0/", post(lfm_oauth_handler));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = ScrobblerClient::new(reqwest::Client::new());
    let lfm = LastFmConfig {
        enabled: true,
        api_root: format!("http://{addr}/2.0/"),
        api_key: "key123".into(),
        secret: "sec456".into(),
        ..Default::default()
    };

    let tok = client.fetch_lastfm_auth_token(&lfm).await.unwrap();
    assert_eq!(tok, "tok_abc_123");
    assert!(ScrobblerClient::lastfm_auth_url(&lfm.api_key, &tok).contains("token=tok_abc_123"));

    let sk = client.exchange_lastfm_session(&lfm, &tok).await.unwrap();
    assert_eq!(sk, "sk_live_999");
}

#[tokio::test]
async fn synced_lyrics_multi_source_and_auto_fallback() {
    async fn lrclib_404() -> axum::http::StatusCode {
        axum::http::StatusCode::NOT_FOUND
    }
    async fn netease_search() -> Json<serde_json::Value> {
        Json(serde_json::json!({ "result": { "songs": [{ "id": 777 }] } }))
    }
    async fn netease_lyric() -> Json<serde_json::Value> {
        Json(serde_json::json!({ "lrc": { "lyric": "[00:02.00]NetEase line" } }))
    }
    async fn lyrics_ovh() -> Json<serde_json::Value> {
        Json(serde_json::json!({ "lyrics": "Plain OVH lyrics text" }))
    }

    let app = Router::new()
        .route("/api/get", get(lrclib_404))
        .route("/api/search", get(lrclib_404))
        .route("/api/search/get/web", get(netease_search))
        .route("/api/song/lyric", get(netease_lyric))
        .route("/v1/{artist}/{title}", get(lyrics_ovh));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base = format!("http://{addr}");
    let client = LyricsClient::with_provider_bases(reqwest::Client::new(), base.clone(), base.clone());

    // Explicit NetEase
    let ne_cfg = SyncedLyricsConfig {
        enabled: true,
        source: "netease".into(),
        api_url: base.clone(),
        ..Default::default()
    };
    let ne = client.fetch_lyrics("v1", "Track", "Band", None, 120.0, &ne_cfg).await.unwrap();
    assert!(ne.synced);
    assert_eq!(ne.source.as_deref(), Some("NetEase"));
    assert_eq!(ne.lines[0].text, "NetEase line");

    // Explicit Lyrics.ovh
    let ovh_cfg = SyncedLyricsConfig {
        enabled: true,
        source: "lyrics_ovh".into(),
        api_url: base.clone(),
        ..Default::default()
    };
    let ovh = client.fetch_lyrics("v2", "Track", "Band", None, 120.0, &ovh_cfg).await.unwrap();
    assert!(!ovh.synced);
    assert_eq!(ovh.source.as_deref(), Some("Lyrics.ovh"));
    assert_eq!(ovh.plain_lyrics.as_deref(), Some("Plain OVH lyrics text"));

    // Auto mode falls back from LRCLIB 404 -> NetEase
    let auto_cfg = SyncedLyricsConfig {
        enabled: true,
        source: "auto".into(),
        api_url: base,
        ..Default::default()
    };
    let auto_res = client.fetch_lyrics("v3", "Track", "Band", None, 120.0, &auto_cfg).await.unwrap();
    assert!(auto_res.synced);
    assert_eq!(auto_res.source.as_deref(), Some("NetEase"));
}
