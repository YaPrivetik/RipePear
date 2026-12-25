use std::sync::Arc;
use std::time::Duration;

use axum::routing::post;
use axum::{Json, Router};
use ripepear::config::ConfigStore;
use ripepear::ipc::PlayerControlCommand;
use ripepear::plugins::api_server::{ApiServerConfig, ApiState, AuthStrategy};
use ripepear::plugins::local_history::{HistoryEntry, HistoryStore};
use ripepear::plugins::mcp_server::{
    self, BridgeRpcHub, MCP_PROTOCOL_VERSION, McpServerConfig, McpState,
};
use ripepear::plugins::synced_lyrics::LyricsClient;
use ripepear::song_info::{QueueItem, RepeatMode, SharedPlayerState, SongInfo};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::{Mutex, mpsc};

async fn spawn_mock_innertube() -> String {
    let app = Router::new()
        .route(
            "/youtubei/v1/search",
            post(|| async {
                Json(json!({
                    "contents": {
                        "tabbedSearchResultsRenderer": {
                            "tabs": [{
                                "tabRenderer": {
                                    "content": {
                                        "sectionListRenderer": {
                                            "contents": [{
                                                "musicShelfRenderer": {
                                                    "contents": [
                                                        {
                                                            "musicResponsiveListItemRenderer": {
                                                                "playlistItemData": { "videoId": "vidSearch01" },
                                                                "flexColumns": [
                                                                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Starlight" }] } } },
                                                                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Song • Muse • Black Holes • 4:00" }] } } }
                                                                ]
                                                            }
                                                        },
                                                        {
                                                            "musicResponsiveListItemRenderer": {
                                                                "playlistItemData": { "videoId": "vidSearch02" },
                                                                "flexColumns": [
                                                                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Hysteria" }] } } },
                                                                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Song • Muse • Absolution • 3:47" }] } } }
                                                                ]
                                                            }
                                                        }
                                                    ]
                                                }
                                            }]
                                        }
                                    }
                                }
                            }]
                        }
                    }
                }))
            }),
        )
        .route(
            "/youtubei/v1/next",
            post(|| async {
                Json(json!({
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
                                                            "contents": [
                                                                {
                                                                    "playlistPanelVideoRenderer": {
                                                                        "videoId": "vidRadio001",
                                                                        "title": { "runs": [{ "text": "Supermassive Black Hole" }] },
                                                                        "shortBylineText": { "runs": [{ "text": "Muse" }] },
                                                                        "lengthText": { "runs": [{ "text": "3:29" }] }
                                                                    }
                                                                },
                                                                {
                                                                    "playlistPanelVideoRenderer": {
                                                                        "videoId": "vidRadio002",
                                                                        "title": { "runs": [{ "text": "Knights of Cydonia" }] },
                                                                        "shortBylineText": { "runs": [{ "text": "Muse" }] },
                                                                        "lengthText": { "runs": [{ "text": "6:06" }] }
                                                                    }
                                                                }
                                                            ]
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
                }))
            }),
        )
        .route(
            "/youtubei/v1/browse",
            post(|| async {
                Json(json!({
                    "contents": {
                        "singleColumnBrowseResultsRenderer": {
                            "tabs": [{
                                "tabRenderer": {
                                    "content": {
                                        "sectionListRenderer": {
                                            "contents": [{
                                                "musicCarouselShelfRenderer": {
                                                    "contents": [{
                                                        "musicTwoRowItemRenderer": {
                                                            "title": { "runs": [{ "text": "Top Global Hits" }] },
                                                            "subtitle": { "runs": [{ "text": "YouTube Music" }] },
                                                            "navigationEndpoint": {
                                                                "browseEndpoint": { "browseId": "VLPLtopglobal123" }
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
                }))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn mcp_server_protocol_tools_resources_prompts_and_bridge_rpc() {
    let tmp = TempDir::new().unwrap();
    let store = ConfigStore::load_from_dir(tmp.path());
    store.update(|c| {
        c.set_plugin_config(
            "mcp-server",
            &McpServerConfig {
                enabled: true,
                hostname: "127.0.0.1".into(),
                port: 0,
                auth_required: false,
                secret: String::new(),
            },
        );
    });

    let player = SharedPlayerState::new();
    player
        .update_song(SongInfo {
            title: "Группа крови".into(),
            artist: "КИНО".into(),
            video_id: "kinoVid0001".into(),
            song_duration: 280.0,
            elapsed_seconds: 42.0,
            is_paused: Some(false),
            ..Default::default()
        })
        .await;
    player
        .update_queue(vec![QueueItem {
            index: 0,
            title: "Группа крови".into(),
            artist: "КИНО".into(),
            duration: Some("4:40".into()),
            video_id: Some("kinoVid0001".into()),
            selected: true,
        }])
        .await;

    let mut hist_store = HistoryStore::load(tmp.path().join("history.json"));
    hist_store.record(
        HistoryEntry {
            video_id: "kinoVid0001".into(),
            title: "Группа крови".into(),
            artist: "КИНО".into(),
            album: Some("Группа крови".into()),
            duration: 280.0,
            played_at_unix: 1_700_000_000,
            url: "https://music.youtube.com/watch?v=kinoVid0001".into(),
        },
        100,
    );
    let history = Arc::new(Mutex::new(hist_store));

    let (cmd_tx, mut cmd_rx) = mpsc::channel::<PlayerControlCommand>(64);
    let bridge_rpc = BridgeRpcHub::new(cmd_tx.clone(), false);
    let mock_innertube = spawn_mock_innertube().await;

    let http = reqwest::Client::new();
    let mut state = McpState::new(
        player.clone(),
        store.clone(),
        cmd_tx.clone(),
        http.clone(),
        LyricsClient::new(http.clone()),
        history,
        Arc::clone(&bridge_rpc),
    );
    state.innertube_base_url = mock_innertube;

    // Mock WebView consumer: answers BridgeRpc requests and records normal commands.
    let recorded_cmds = Arc::new(Mutex::new(Vec::<PlayerControlCommand>::new()));
    let rec_clone = Arc::clone(&recorded_cmds);
    let rpc_clone = Arc::clone(&bridge_rpc);
    let consumer = tokio::spawn(async move {
        while let Some(cmd) = cmd_rx.recv().await {
            match cmd {
                PlayerControlCommand::BridgeRpc {
                    request_id,
                    method,
                    params,
                } => match method.as_str() {
                    "ytmCreatePlaylist" => {
                        rpc_clone
                            .resolve(
                                &request_id,
                                true,
                                json!({
                                    "ok": true,
                                    "playlistId": "PLcreated999",
                                    "title": params["title"],
                                    "addedCount": params["videoIds"].as_array().map(|a| a.len()).unwrap_or(0),
                                    "url": "https://music.youtube.com/playlist?list=PLcreated999"
                                }),
                                None,
                            )
                            .await;
                    }
                    "ytmListPlaylists" => {
                        rpc_clone
                            .resolve(
                                &request_id,
                                true,
                                json!({
                                    "count": 1,
                                    "playlists": [{
                                        "playlistId": "PLcreated999",
                                        "title": "Agent Mix"
                                    }]
                                }),
                                None,
                            )
                            .await;
                    }
                    "ytmAddToPlaylist" => {
                        rpc_clone
                            .resolve(
                                &request_id,
                                true,
                                json!({
                                    "ok": true,
                                    "playlistId": params["playlistId"],
                                    "addedCount": params["videoIds"].as_array().map(|a| a.len()).unwrap_or(0)
                                }),
                                None,
                            )
                            .await;
                    }
                    "ytmRemoveFromPlaylist" => {
                        rpc_clone
                            .resolve(
                                &request_id,
                                true,
                                json!({ "ok": true, "playlistId": params["playlistId"], "removedCount": 1 }),
                                None,
                            )
                            .await;
                    }
                    // Let search/radio/browse fall back to mock InnerTube HTTP server
                    _ => {
                        rpc_clone
                            .resolve(&request_id, false, Value::Null, Some("fallback".into()))
                            .await;
                    }
                },
                other => {
                    rec_clone.lock().await.push(other);
                }
            }
        }
    });

    let cfg: McpServerConfig = store.get().plugin_config("mcp-server");
    let (listener, addr) = mcp_server::bind_listener(&cfg).await.unwrap();
    let srv = tokio::spawn(async move {
        let _ = mcp_server::serve_with_listener(listener, state).await;
    });

    let base = format!("http://{addr}");
    let mcp_url = format!("{base}/mcp");

    // 1. Health endpoint (+ Origin protection)
    let health: Value = http.get(format!("{base}/mcp/health")).send().await.unwrap().json().await.unwrap();
    assert_eq!(health["status"], "ok");
    assert_eq!(health["protocolVersion"], MCP_PROTOCOL_VERSION);

    let evil_health = http
        .get(format!("{base}/mcp/health"))
        .header("Origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(evil_health.status(), reqwest::StatusCode::FORBIDDEN);

    // 1b. GET /mcp returns 405 with Allow header
    let get_mcp = http.get(&mcp_url).send().await.unwrap();
    assert_eq!(get_mcp.status(), reqwest::StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(
        get_mcp.headers().get("allow").and_then(|v| v.to_str().ok()),
        Some("POST, DELETE")
    );

    // 2. Origin protection (DNS rebinding / CSRF)
    let evil = http
        .post(&mcp_url)
        .header("Origin", "https://evil.example")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(evil.status(), reqwest::StatusCode::FORBIDDEN);

    // 2b. Even http://localhost:* browser Origin must be rejected on MCP
    let localhost_origin = http
        .post(&mcp_url)
        .header("Origin", "http://localhost:3000")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(localhost_origin.status(), reqwest::StatusCode::FORBIDDEN);

    // 3. Initialize handshake + Mcp-Session-Id (no wildcard CORS headers emitted)
    let init_resp = http
        .post(&mcp_url)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "clientInfo": { "name": "test-agent", "version": "1.0" },
                "capabilities": {}
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(init_resp.status(), reqwest::StatusCode::OK);
    assert!(
        init_resp.headers().get("access-control-allow-origin").is_none(),
        "MCP must not emit Access-Control-Allow-Origin"
    );
    let session_id = init_resp
        .headers()
        .get("mcp-session-id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(session_id.starts_with("pear-"));
    let init_json: Value = init_resp.json().await.unwrap();
    assert_eq!(init_json["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init_json["result"]["serverInfo"]["name"], "ripepear");

    // 4. notifications/initialized -> 202 Accepted
    let notif = http
        .post(&mcp_url)
        .header("Mcp-Session-Id", &session_id)
        .json(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
        .send()
        .await
        .unwrap();
    assert_eq!(notif.status(), reqwest::StatusCode::ACCEPTED);

    // 4b. Non-notifications/* request without id MUST return 202 Accepted (JSON-RPC 2.0 §4.1)
    let bare_notif = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bare_notif.status(), reqwest::StatusCode::ACCEPTED);

    // 4c. UTF-8 BOM prefixed JSON-RPC body parses cleanly
    let mut bom_body = vec![0xEF, 0xBB, 0xBF];
    bom_body.extend_from_slice(br#"{"jsonrpc":"2.0","id":77,"method":"ping"}"#);
    let bom_resp: Value = http
        .post(&mcp_url)
        .header("Content-Type", "application/json")
        .body(bom_body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bom_resp["id"], 77);
    assert!(bom_resp["error"].is_null());

    // 5. tools/list
    let tools_resp: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let tools = tools_resp["result"]["tools"].as_array().unwrap();
    assert!(tools.len() >= 21);

    // 6. Playback, queue, track & playlist commands
    let state_res: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_playback_state","arguments":{}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(state_res["result"]["isError"], false);
    assert_eq!(state_res["result"]["structuredContent"]["currentSong"]["title"], "Группа крови");

    for (name, args) in [
        ("playback_control", json!({"action": "next"})),
        ("seek_to", json!({"seconds": 75.5})),
        ("set_volume", json!({"volume": 65})),
        ("set_volume", json!({"volume": 50.0})),
        ("set_repeat_mode", json!({"mode": "ONE"})),
        ("play_track", json!({"video_id": "dQw4w9WgXcQ"})),
        ("add_to_queue", json!({"video_id": "vidSearch01", "insert_next": true})),
        ("play_playlist", json!({"playlist_id": "PLcreated999"})),
    ] {
        let r: Value = http
            .post(&mcp_url)
            .json(&json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":name,"arguments":args}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["result"]["isError"], false, "tool {name} failed: {r}");
    }

    // 7. Search, recommendations, browse via mock InnerTube
    let search_res: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":20,"method":"tools/call","params":{"name":"search_music","arguments":{"query":"Muse","filter":"songs","limit":5}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(search_res["result"]["isError"], false);
    assert_eq!(search_res["result"]["structuredContent"]["count"], 2);
    assert_eq!(search_res["result"]["structuredContent"]["results"][0]["title"], "Starlight");

    let rec_res: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":21,"method":"tools/call","params":{"name":"get_recommendations","arguments":{"mood_or_query":"space rock","limit":5}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rec_res["result"]["isError"], false);
    assert!(rec_res["result"]["structuredContent"]["count"].as_u64().unwrap() >= 3);

    let browse_res: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":22,"method":"tools/call","params":{"name":"browse_music","arguments":{"browse_id":"FEmusic_charts"}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(browse_res["result"]["isError"], false);
    assert_eq!(browse_res["result"]["structuredContent"]["items"][0]["title"], "Top Global Hits");

    // 8. Authenticated playlist CRUD via WebView BridgeRpc
    let create_pl: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":30,"method":"tools/call","params":{"name":"create_playlist","arguments":{"title":"Agent Mix","privacy":"PRIVATE","video_ids":["vidSearch01","vidSearch02"]}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(create_pl["result"]["isError"], false);
    assert_eq!(create_pl["result"]["structuredContent"]["playlistId"], "PLcreated999");
    assert_eq!(create_pl["result"]["structuredContent"]["addedCount"], 2);

    let list_pl: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":31,"method":"tools/call","params":{"name":"list_playlists","arguments":{}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list_pl["result"]["structuredContent"]["count"], 1);

    let add_pl: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":32,"method":"tools/call","params":{"name":"add_to_playlist","arguments":{"playlist_id":"PLcreated999","video_ids":["vidRadio001"]}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(add_pl["result"]["structuredContent"]["addedCount"], 1);

    let rem_pl: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":33,"method":"tools/call","params":{"name":"remove_from_playlist","arguments":{"playlist_id":"PLcreated999","video_ids":["vidRadio001"]}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rem_pl["result"]["structuredContent"]["removedCount"], 1);

    // 9. Cyrillic case-insensitive local history search via MCP
    let hist_res: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":40,"method":"tools/call","params":{"name":"get_listening_history","arguments":{"query":"кино"}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(hist_res["result"]["structuredContent"]["returned"], 1);

    // 10. Plugin management guardrails (cannot disable mcp-server, rejects unknown ids)
    let bad_plug: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":41,"method":"tools/call","params":{"name":"set_plugin_enabled","arguments":{"plugin_id":"__proto__","enabled":true}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bad_plug["result"]["isError"], true);

    let self_disable: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":42,"method":"tools/call","params":{"name":"set_plugin_enabled","arguments":{"plugin_id":"mcp-server","enabled":false}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(self_disable["result"]["isError"], true);

    let ok_toggle: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":43,"method":"tools/call","params":{"name":"set_plugin_enabled","arguments":{"plugin_id":"sleep-timer","enabled":true}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ok_toggle["result"]["isError"], false);
    assert!(store.get().is_plugin_enabled("sleep-timer"));

    // 11. Resources & Prompts + Batch + Parse Error
    let res_read: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":50,"method":"resources/read","params":{"uri":"pear://state"}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(res_read["result"]["contents"][0]["text"].as_str().unwrap().contains("Группа крови"));

    let prompt_get: Value = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":51,"method":"prompts/get","params":{"name":"curate_playlist","arguments":{"mood":"synthwave"}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(prompt_get["result"]["messages"][0]["content"]["text"].as_str().unwrap().contains("synthwave"));

    let batch_res: Value = http
        .post(&mcp_url)
        .json(&json!([
            {"jsonrpc":"2.0","id":60,"method":"ping"},
            {"jsonrpc":"2.0","method":"notifications/initialized"},
            {"jsonrpc":"2.0","id":61,"method":"resources/list"}
        ]))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(batch_res.as_array().unwrap().len(), 2);

    let parse_err: Value = http
        .post(&mcp_url)
        .header("Content-Type", "application/json")
        .body("{not-json")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(parse_err["error"]["code"], -32700);

    // 12. Verify recorded commands reached player channel
    let cmds = recorded_cmds.lock().await;
    assert!(cmds.contains(&PlayerControlCommand::Next));
    assert!(cmds.contains(&PlayerControlCommand::SetVolume(65)));
    assert!(cmds.contains(&PlayerControlCommand::SetVolume(50)));
    assert!(cmds.contains(&PlayerControlCommand::SwitchRepeat(Some(RepeatMode::One))));
    assert!(cmds.contains(&PlayerControlCommand::AddToQueue {
        video_id: "vidSearch01".into(),
        insert_next: true
    }));
    assert!(cmds.contains(&PlayerControlCommand::PluginConfigChanged("sleep-timer".into())));

    // 13. Session cleanup via DELETE /mcp
    let del_resp = http
        .delete(&mcp_url)
        .header("Mcp-Session-Id", &session_id)
        .send()
        .await
        .unwrap();
    assert_eq!(del_resp.status(), reqwest::StatusCode::NO_CONTENT);

    srv.abort();
    consumer.abort();
}

#[tokio::test]
async fn mcp_server_auth_enforcement_and_stdio_bridge_process() {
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

    let player = SharedPlayerState::new();
    let (cmd_tx, _cmd_rx) = mpsc::channel::<PlayerControlCommand>(32);
    let bridge_rpc = BridgeRpcHub::new(cmd_tx.clone(), true);
    let http = reqwest::Client::new();
    let history = Arc::new(Mutex::new(HistoryStore::load(tmp.path().join("history.json"))));
    let state = McpState::new(
        player,
        store.clone(),
        cmd_tx,
        http.clone(),
        LyricsClient::new(http.clone()),
        history,
        bridge_rpc,
    );

    let cfg: McpServerConfig = store.get().plugin_config("mcp-server");
    let (listener, addr) = mcp_server::bind_listener(&cfg).await.unwrap();
    // Save actual ephemeral port into config so --mcp-stdio auto-discovers it!
    store.update(|c| {
        c.merge_plugin_patch("mcp-server", &json!({ "port": addr.port() }));
    });
    let srv = tokio::spawn(async move {
        let _ = mcp_server::serve_with_listener(listener, state).await;
    });

    let mcp_url = format!("http://{addr}/mcp");

    // Unauthorized request rejected
    let unauth = http
        .post(&mcp_url)
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Wrong bearer rejected
    let bad = http
        .post(&mcp_url)
        .bearer_auth("wrong-token")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Valid bearer accepted
    let ok = http
        .post(&mcp_url)
        .bearer_auth(&token)
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), reqwest::StatusCode::OK);

    // Real binary --mcp-stdio test using config-dir auto-discovery (URL + token)!
    let bin = env!("CARGO_BIN_EXE_ripepear");
    let mut child = std::process::Command::new(bin)
        .arg("--mcp-stdio")
        .arg("--config-dir")
        .arg(tmp.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn ripepear --mcp-stdio");

    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().unwrap();
        // Prefix first line with UTF-8 BOM (\u{FEFF}) to verify Windows PowerShell/.NET BOM stripping
        writeln!(
            stdin,
            "\u{feff}{}",
            json!({"jsonrpc":"2.0","id":101,"method":"initialize","params":{"protocolVersion":"2025-03-26"}})
        )
        .unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","id":102,"method":"tools/call","params":{"name":"get_playback_state","arguments":{}}})
        )
        .unwrap();
        stdin.flush().unwrap();
    }
    drop(child.stdin.take());

    let output = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(
        output.status.success(),
        "stdio bridge exited non-zero: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout_str = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout_str.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 2, "expected exactly 2 JSON-RPC lines, got: {stdout_str}");
    let r1: Value = serde_json::from_str(lines[0]).unwrap();
    let r2: Value = serde_json::from_str(lines[1]).unwrap();
    assert_eq!(r1["id"], 101);
    assert_eq!(r1["result"]["serverInfo"]["name"], "ripepear");
    assert_eq!(r2["id"], 102);
    assert_eq!(r2["result"]["isError"], false);

    srv.abort();
}

#[tokio::test]
async fn atypical_api_server_inputs_and_bridge_rpc_guards() {
    let tmp = TempDir::new().unwrap();
    let store = ConfigStore::load_from_dir(tmp.path());
    store.update(|c| {
        c.set_plugin_config(
            "api-server",
            &ApiServerConfig {
                enabled: true,
                hostname: "127.0.0.1".into(),
                port: 0,
                auth_strategy: AuthStrategy::None,
                secret: String::new(),
                authorized_clients: Vec::new(),
            },
        );
    });

    let player = SharedPlayerState::new();
    let (cmd_tx, _cmd_rx) = mpsc::channel::<PlayerControlCommand>(32);
    let state = ApiState {
        player,
        config_store: store.clone(),
        cmd_tx,
    };
    let api_cfg: ApiServerConfig = store.get().plugin_config("api-server");
    let (listener, addr) = ripepear::plugins::api_server::bind_listener(&api_cfg)
        .await
        .unwrap();
    let srv = tokio::spawn(async move {
        let _ = ripepear::plugins::api_server::serve_with_listener(listener, state).await;
    });

    let http = reqwest::Client::new();
    let base = format!("http://{addr}");

    // Malicious video_id in /api/v1/queue -> 400
    let bad_vid = http
        .post(format!("{base}/api/v1/queue"))
        .json(&json!({ "videoId": "../../etc/passwd" }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_vid.status(), reqwest::StatusCode::BAD_REQUEST);

    // Empty / overlong search query -> 400
    let empty_q = http
        .post(format!("{base}/api/v1/search"))
        .json(&json!({ "query": "   " }))
        .send()
        .await
        .unwrap();
    assert_eq!(empty_q.status(), reqwest::StatusCode::BAD_REQUEST);

    let long_q = http
        .post(format!("{base}/api/v1/search"))
        .json(&json!({ "query": "x".repeat(400) }))
        .send()
        .await
        .unwrap();
    assert_eq!(long_q.status(), reqwest::StatusCode::BAD_REQUEST);

    // Negative / absurd seek -> 400
    let neg_seek = http
        .post(format!("{base}/api/v1/seek-to"))
        .json(&json!({ "seconds": -5.0 }))
        .send()
        .await
        .unwrap();
    assert_eq!(neg_seek.status(), reqwest::StatusCode::BAD_REQUEST);

    let huge_seek = http
        .post(format!("{base}/api/v1/seek-to"))
        .json(&json!({ "seconds": 999_999.0 }))
        .send()
        .await
        .unwrap();
    assert_eq!(huge_seek.status(), reqwest::StatusCode::BAD_REQUEST);

    // Internal BridgeRpc and PluginConfigChanged commands must never be allowed from remote API WS
    assert!(!ripepear::plugins::api_server::is_allowed_remote_command(
        &PlayerControlCommand::BridgeRpc {
            request_id: "r1".into(),
            method: "ytmCreatePlaylist".into(),
            params: json!({}),
        }
    ));
    assert!(!ripepear::plugins::api_server::is_allowed_remote_command(
        &PlayerControlCommand::PluginConfigChanged("api-server".into())
    ));

    // Headless BridgeRpcHub fails fast instead of waiting for timeout
    let (tx2, _rx2) = mpsc::channel(4);
    let headless_hub = BridgeRpcHub::new(tx2, true);
    let started = std::time::Instant::now();
    let err = headless_hub
        .call("ytmCreatePlaylist", json!({}), Duration::from_secs(10))
        .await
        .unwrap_err();
    assert!(err.contains("headless"));
    assert!(started.elapsed() < Duration::from_millis(500));

    srv.abort();
}
