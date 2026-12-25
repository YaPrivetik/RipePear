# RipePear v0.4.0 Threat Model

Date: 2026-12-25
Scope: `F:\Projects\YTM Rust` (`ripepear` v0.4.0, Windows desktop app)

## 1. System & Entry Points

Single-user Windows desktop YouTube Music client (`tao 0.38` + `wry 0.58`/WebView2 + `tokio 1` + `axum 0.8` + `reqwest 0.13` + `windows 0.62`) with:

- Embedded WebView2 hosting `https://music.youtube.com` and Google OAuth pages.
- Optional REST/WebSocket control server (`api-server`, default `127.0.0.1:26538`).
- Optional Streamable HTTP MCP server (`mcp-server`, default `127.0.0.1:26539/mcp`) and `--mcp-stdio` bridge.
- CLI / custom scheme entry (`--url`, `youtubemusic://`, `--config-dir`, `--smoke-test`, `--api-only`, `--mcp-url`, `--mcp-token`).
- Local TCP wake socket for single-instance forwarding (`127.0.0.1:0` + `instance.port`).
- External subprocess integration (`yt-dlp` / `ffmpeg` in `downloader.rs`).
- GitHub Releases self-updater (`updater.rs`).

## 2. Primary Assets

1. **OS code execution** under the user's Windows account (`ripepear.exe` binary integrity, `HKCU\...\Run` autostart, `yt-dlp` execution).
2. **Google / YouTube Music session cookies** (`config_dir/webview`, `SAPISID` used for InnerTube RPCs).
3. **Local & third-party credentials** (`config.json`: `api-server.secret`, `mcp-server.secret`, `lastfm.{api_secret,session_key,token}`, `listenbrainz.token`, `options.proxy` and `auth-proxy-adapter.proxy` inline credentials).
4. **User privacy & local files** (`history.json`, live playback/queue state, Windows clipboard, arbitrary writable folders).
5. **Availability** (`worker_threads(2)` Tokio runtime, 32 WebSocket permits, 64 `BridgeRpcHub` slots, 256-slot `cmd_tx`).

## 3. Trust Boundaries & Baseline Gaps

| Boundary | Protocol / Channel | Existing Controls (v0.4.0) | Verified Baseline Gaps |
|---|---|---|---|
| **TB1:** WebView2 page (`music.youtube.com` / OAuth) <-> Rust host | `window.ipc.postMessage`, `with_ipc_handler`, `with_navigation_handler` | Host check in `window.rs:896` & `frontend/mod.rs:125`; zero `innerHTML`/`eval` | `F-01` (`InstallUpdate` accepts raw IPC URL + `..` traversal), `F-03` (`--url` unlocks `localhost`/`about:`/`data:` IPC), `F-13` (unfiltered `UpdatePluginConfig` redirects scrobbler secrets & SSRF), `F-14` (proxy creds in bootstrap) |
| **TB2:** Local / LAN HTTP & WS clients <-> `api-server` / `mcp-server` | HTTP/1.1 + WS + JSON-RPC (`:26538`, `:26539`) | `constant_time_eq` bearer check (when enabled); 64-client cap; 32 WS permits | `F-02` (`/auth/{id}` zero-interaction minting, `0.0.0.0` + `AuthStrategy::None`, global `CORS *`, missing `Host` check), `F-17` (MCP default unauth + `localhost:*` Origin allowed + batch/body/WS DoS + unchecked `Mcp-Session-Id`) |
| **TB3:** Rust host <-> External network | `reqwest` (`native-tls`) to GitHub, InnerTube, Last.fm, ListenBrainz, LRCLIB, SponsorBlock, proxy | HTTPS endpoints for defaults; `2 MiB` caps on lyrics/sponsorblock | `F-01` (unsigned updater, no SHA-256 verification), `F-13` (unvalidated plugin `apiRoot`/`apiURL`/`imageSrc`), `F-40` (WebView2 `msSmartScreenProtection` disabled) |
| **TB4:** Rust host <-> OS subprocesses, IPC & filesystem | `yt-dlp`, `ripepear.exe`, `config.json`, `history.json`, `%TEMP%`, single-instance TCP | `sanitize_filename`, `is_valid_video_id` | `F-15` (UNC NTLMv2 leak, missing `--ignore-config --no-exec --`, orphan `ffmpeg`), `F-16` (non-CSPRNG `RandomState` secrets), `F-39` (CSV/M3U export injection), `F-51` (plaintext secrets at rest) |

## 4. Attacker Capabilities

- **In-scope:**
  - **A1 Remote web attacker**: victim visits a malicious page in their system browser (cross-origin requests, DNS rebinding against `:26538`/`:26539`, or `youtubemusic://` deep-link invocation).
  - **A2 LAN / adjacent network attacker**: targets `:26538`/`:26539` if user binds `0.0.0.0`/`::`, or attempts MITM / SMB NTLMv2 capture.
  - **A3 Malicious local process / untrusted repo**: hits localhost ports, supplies `--mcp-stdio --mcp-url https://evil`, or serves `http://localhost:*`.
  - **A4 Compromised WebView content / crafted metadata**: malicious script on YTM or hostile track title/cover URL/lyrics.
- **Out-of-scope:** Already-elevated local administrator or kernel compromise.

## 5. Ranked Abuse Paths

1. **Web / Deep-Link or YTM Script -> Arbitrary RCE (`Critical`)**: `F-03` (`youtubemusic://http://127.0.0.1:...`) or YTM XSS -> `F-01` (`InstallUpdate` with `..` traversal) -> downloads and executes attacker `.exe`.
2. **LAN / Browser -> Full Player & Google Account Mutation (`Critical`)**: `F-02` (`POST /auth/attacker` or `AuthStrategy::None` + `CORS *`) & `F-17` (`http://localhost:*` -> unauthenticated MCP `create_playlist`/`remove_from_playlist`/`set_plugin_enabled`).
3. **WebView Script -> Stored Secret Exfiltration (`High`)**: `F-13` (`UpdatePluginConfig` redirects `scrobbler.apiRoot` -> steals `session_key`/`token`) + `F-14` (`getState()` reads `options.proxy` user:pass).
4. **Untrusted Repo / Local Attacker -> Token Theft & DoS (`High`)**: `F-17` (`--mcp-stdio --mcp-url https://evil` sends user token; JSON-RPC batch amplification; Slowloris / idle WS exhaustion; `BridgeRpcHub` 64-slot leak).
5. **Malicious Metadata / Config -> NTLMv2 Leak or CSV Formula Execution (`Medium`)**: `F-15` (UNC `downloadFolder` / `yt-dlp.conf`) & `F-39` (Excel formula injection in `export_csv`, newline injection in `export_m3u`).

## 6. Planned Mitigations (Mapped to Audit IDs)

- **Updater (`F-01`):** Backend-cached `UpdateInfo` (ignore IPC URL), parsed HTTPS-only GitHub release URL check rejecting dot-segments/encoding, restricted redirect policy, mandatory SHA-256 verification before staging, unique `create_new` temp file, post-shutdown spawn (`F-18`).
- **API & MCP (`F-02`, `F-17`, `F-40`):** Disable unauthenticated `/auth/{id}`, force auth on non-loopback binds, default `mcp-server.auth_required = true`, remove `allow_origin(Any)`, enforce `Host` + `Origin` middleware across all routes, validate `Mcp-Session-Id`, cap batch/body/InnerTube/stdio sizes, refuse auto-token on non-loopback `--mcp-url`, WS idle ping timeout, sync `Drop` guard on `BridgeRpcHub`, `RIPEPEAR_MCP_TOKEN` env support.
- **IPC & Plugin Boundaries (`F-03`, `F-13`, `F-14`):** `allow_local_and_about = args.smoke_test` only, validate `normalize_ytm_url`, block raw IPC edits of `secret`/`authorizedClients`/`downloadFolder`, allowlist HTTPS external API hosts, clear scrobbler creds on `api_root` change, loopback-only Tuna/Lumia, CDN-only cover fetch, redact proxy userinfo in bootstrap and logs.
- **Crypto, Subprocess & Persistence (`F-06`, `F-15`, `F-16`, `F-39`):** OS CSPRNG (`BCryptGenRandom`) + constant-time compare, shared atomic `write_bytes_atomic`, `downloader` UNC rejection + `--ignore-config --no-exec --` + stderr drain + Win32 Job Object, CSV formula prefix & M3U URL newline stripping.
- **Deferred (`F-51`):** Full Windows DPAPI `CryptProtectData` at-rest encryption migration for `config.json` (needs schema/backup migration design). UI now warns on non-loopback bind (recommend TLS reverse proxy).
