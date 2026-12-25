# RipePear v0.4.0 — Full Audit & Hardening Report (2026-12-25)

Branch: `audit/full-hardening-v0.4` (branched from `main` at `732c525`).
All checks ran on `F:` / `C:` using isolated temporary `--config-dir` profiles (drive `D:` and user `%APPDATA%` untouched).

---

## 1. Commits on `audit/full-hardening-v0.4`

| Commit | Summary |
|---|---|
| `4a5ebc6` | `docs(audit): record v0.4.0 baseline metrics and threat model` |
| `c87899c` | `fix(security): harden CSPRNG, updater verification, atomic persistence, proxy & downloader` |
| `76a57ae` | `fix(net): harden API/MCP auth, Host/Origin/CORS middleware, DoS caps & BridgeRpcHub` |
| `22abb38` | `fix(win32): fix auto_pause HWND/GetMessageW FFI, SMTC Drop, categorized menu, themes & i18n` |
| `0731953` | `fix(plugins): offload blocking I/O, guard SSRF/secrets, fix shutdown/rebind races & remove dead do_not_track.rs` |
| `fe5b749` | `fix(window): harden IPC boundary, fix TrySuspend race, async rfd, update restart & teardown` |
| `df67392` | `fix(frontend): harden IPC closure, fix Web Audio DSP, DNT parity & plugin lifecycle` |
| `7a17fee` | `fix(ui): fix settings/UX drift, loudness pre-gain tap, CSS perf & focus trap` |
| `b5fc0c8` | `fix(review): resolve 11 bugs from independent Rust diff review` |
| `7c39cba` | `test(hardening): fix sham chaos tests and add security/contract regression suite` |
| `beb3ae4` | `fix(window): allow path-encoded about:blank Uri in smoke-test IPC origin check` |

---

## 2. Key Fixed Defects (P0 / P1 / P2 + Review Fixes)

### Security & Trust Boundaries (P0 / P1)
- **CSPRNG & constant-time auth** — `src/security.rs`, `src/app/single_instance.rs`, `src/plugins/api_server.rs`, `src/plugins/mcp_server.rs`: replaced weak token generation with `BCryptGenRandom` (`Win32_Security_Cryptography`), added constant-time comparisons, removed hardcoded/legacy secret handling, and redacted proxy credentials in `ConfigStore::sanitized_for_frontend()` (`src/config.rs`) with `hasProxyAuth` / `hasGlobalProxyAuth` plus save-time preservation so redacted URLs never wipe stored credentials.
- **Updater verification & redirect policy** — `src/updater.rs`, `src/plugins/mod.rs`: strict URL parser rejecting `..`, `\`, `%2e/%2f/%5c`, query/fragment/userinfo/port; mandatory SHA-256 verification via GitHub `asset.digest` or `SHA256SUMS` before staging; custom redirect allowlist (`github.com`, `objects.githubusercontent.com`, `release-assets.githubusercontent.com`); `install_cached_update` honors explicit/system proxy before `.no_proxy()` and errors out rather than falling back to an unrestricted client.
- **API & MCP server hardening** — `src/plugins/api_server.rs`, `src/plugins/mcp_server.rs`, `src/cli.rs`, `Cargo.toml`: removed `CorsLayer::allow_origin(Any)` (and dropped unused `tower-http` dependency); added `guard_host_and_origin` middleware (strict loopback `Host`, `Origin` restricted to absent or `https://music.youtube.com` — even `http://localhost:*` rejected on MCP); forced auth when binding non-loopback hosts; disabled unauthenticated `POST /auth/{id}` under `AUTH_AT_FIRST`; defaulted `McpServerConfig::auth_required = true`; added 16 KiB API body cap, 256 KiB MCP body cap, batch cap (`<= 16`), 4 MiB InnerTube/stdio response cap; validated `Mcp-Session-Id` strictly (404 on unknown ID, batch bypass closed so only all-`initialize` batches skip check); added `BridgeRpcHub` cancellation-safe `PendingGuard`; refused auto-loading config tokens for non-loopback `--mcp-url` in `--mcp-stdio`; drained oversized stdin lines past `\n` in `read_bounded_line`; switched stdio reloads to `ConfigStore::load_readonly_from_dir`.
- **IPC boundary & devtools gating** — `src/frontend/mod.rs`, `src/frontend/bridge.js`, `src/app/window.rs`, `src/app/menu.rs`, `Cargo.toml`: removed `postIpc` from `window.__PEAR_CONTROL__` (kept private in outer IIFE closure `__pearInternalPostIpc`); gated `devtools` off by default (`default = []`); removed `msSmartScreenProtection` disable; blocked raw `secret`/`authorizedClients`/`downloadFolder` patches in `sanitize_plugin_config_patch`; fixed `about:blank` URI handling strictly inside `allow_local_and_about = true` (`--smoke-test` only) after live smoke test caught `wry::http::Uri` rejecting it.
- **Downloader, history & outbound SSRF guards** — `src/plugins/downloader.rs`, `src/plugins/local_history.rs`, `src/plugins/integrations.rs`, `src/plugins/sponsorblock.rs`, `src/plugins/synced_lyrics.rs`, `src/plugins/scrobbler.rs`: Win32 `JobObjectGuard` (`KILL_ON_JOB_CLOSE`), `--ignore-config --no-exec --`, UNC/drive-relative/flag/ADS/post-truncation reserved-name guards, bounded stderr drain; `HistoryStore` atomic writes + `.corrupt` backup + `read_only_fallback` + CSV formula prefix `'` + M3U CRLF strip; loopback-only enforcement for Tuna OBS & Lumia Stream; outbound URL allowlists (+ loopback for mock tests/local Maloja) inside `SponsorBlockClient`, `LyricsClient`, and `ScrobblerClient`.

### Crash Safety, Win32 FFI & Concurrency (P0 / P1)
- **`auto_pause.rs` Win32 lifecycle** — switched to hidden top-level `WS_OVERLAPPED` window so `WM_POWERBROADCAST` arrives; moved `WTSUnRegisterSessionNotification` + `GWLP_USERDATA = 0` into `WM_DESTROY`; fixed `GetMessageW` loop checking `ret <= 0` (eliminates `-1` infinite loop); expanded `RegEnumKeyExW` buffer to 512 with `ERROR_MORE_DATA` skip and length clamp.
- **`window.rs` WebView2 / UI lifecycle** — `WebViewSuspendState` (`Active`/`Suspending(gen)`/`Suspended`) with late `SuspendCompleted` desync fix; dedicated `std::thread::spawn` for `rfd::FileDialog` with `FILE_DIALOG_OPEN` latch + `FileDialogGuard` drop guard; `always_on_top` restored on exit/spawn error; `copy_to_clipboard` owner HWND + 3×10ms retry + `checked_mul(2)`; `restore_compact_window` checks `position_visible_on_monitors`; update relaunch deferred until WebView2, menu, window, and tokio runtime shut down cleanly.
- **`plugins/mod.rs` offloading & shutdown** — offloaded Notifications, Discord pipe, Tuna, and Lumia to dedicated workers; fixed Discord `activity_timeout_enabled` resurrection bug & 5s `SET_ACTIVITY` spam using `discord_connected` atomic + `paused_timed_out`; replaced blocking Discord `pipe.read` with `try_read`; synchronous `shutdown_tx.subscribe()` in `start()`; `history_dirty` restored on failed flush; `download_song` emits `DownloadFinished` on `!cfg.enabled`; `reconcile_*_server` avoids no-op restarts and awaits aborted tasks before rebind.
- **`shortcuts.rs` / `config.rs` / `proxy.rs`** — `Drop for OsMediaControls`; `ConfigStore::update_if` avoids spurious disk saves on `Err`/no-op and preserves unpersisted secret rotations; `proxy.rs` retries `no_proxy()` without panic fallback.

### Frontend DSP, DNT Parity, UX & Performance (P1 / P2)
- **Web Audio DSP (`plugins.js`, `plugins_extra.js`)** — resumed `AudioContext` on bypass when `!video.paused` and suspended new contexts created while paused; cached `audioGraphKey` to stop mid-stream node teardown; added pre-gain `normAnalyserNode` side-branch tap to eliminate loudness feedback loops and ramped gain to `1.0` on track change; removed `|| document.hidden` block in loudness normalization.
- **Volume, controls, shortcuts & DNT (`bridge.js`, `plugins.js`, `plugins_extra.js`)** — `#button-shape-like` selector; `repeat-mode` attribute read/verify; inverse curve (`Math.pow(v, 1/2.2)`) for `exponential-volume` + `window.__PEAR_INTERNAL_FADE__` suppression during fades; physical `e.code` shortcut matching for non-Latin layouts; deleted dead `src/plugins/do_not_track.rs` and ported full DNT parity (`google-analytics.com`, `googletagmanager.com`, `SAFE_ALLOWLIST_HOSTS`, `disableDefaultLists`, `||domain^`, `navigator.sendBeacon`) into `bridge.js`; delayed `<video>` pause check for `auto-confirm-when-paused`; `album-actions` `.action-buttons` safe shuffle matching.
- **Settings UI, themes & CSS (`settings_ui.js`, `plugins.css`, `settings_ui.css`, `themes.rs`, `menu.rs`, `i18n.rs`)** — forced `renderBody()` on language switch; removed dead `overrideMediaKeys`/`preciseTiming`/`alternativeTitles` toggles and empty `playlist-search` drawer; added drawers for `auth-proxy-adapter`, `tuna-obs`, `lumiastream`, `precise-volume`; `downloader` folder input `readOnly`; plaintext-HTTP warning banners for non-loopback API/MCP hosts; focus-preserving MCP preview update (`ripepear` / `ripepear-stdio`); `Tab` focus trap, `eqTimer`/`histTimer` cleanup, debounced history filter; auto-exit Mini-Player/PiP when opening Settings; `pear-perf-mode` uses `animation-play-state: paused`, single `backdrop-filter` pass on `#nav-bar-background`, floating trigger offset (`right: 120px`), Daylight Paper `.pear-fui-rack` contrast override, categorized 51-plugin native menu, localized backend/frontend toasts.
- **Verification fixes in `tests/`** — removed live local Discord pipe probe and verified `send_scrobble` returns + oversized WS frame rejection in `tests/chaos_and_lifecycle_test.rs`; added `tests/security_and_contract_test.rs` (7 tests covering updater, API/MCP hardening, RPC cancel leak, filename/CSV/M3U/config redaction, outbound URL guards, lyrics fallback/503 cache skip, and JS/CSS/registry contracts).

---

## 3. Verification & Before vs After Metrics

All final gates ran after the last code edit (`src/app/window.rs` `beb3ae4`):

| Metric / Gate | Baseline (`732c525`) | Post-Audit (`beb3ae4`) | Delta / Status |
|---|---|---|---|
| `cargo clippy --all-targets -- -D warnings` | exit 0 (0 warnings) | exit 0 (0 warnings, 3.53s) | Clean |
| `cargo clippy --all-targets --features devtools -- -D warnings` | not measured | exit 0 (0 warnings, 3.34s) | Clean |
| `cargo test --all-targets` | 87 passed, 0 failed | **97 passed, 0 failed** (75 unit + 22 integration) | **+10 tests** |
| `cargo test --all-targets --features devtools` | not measured | **97 passed, 0 failed** | Clean |
| `cargo test --no-default-features` | 87 passed, 0 failed | **97 passed, 0 failed** (0 doc-tests) | Clean |
| `cargo build --release` | exit 0 (131.44s) | exit 0 (36.85s incremental) | Clean |
| `target/release/ripepear.exe` size | 6,696,448 B (6.386 MiB) | 6,736,384 B (6.424 MiB) | +39,936 B (+0.6%) |
| `Cargo.lock` OSV/RustSec scan (baseline) | 432 crates, 0 advisories | `tower-http` removed (fewer deps) | Clean baseline |
| Live `--api-only` cold ready | 560.13 ms | 558.76 ms | -1.37 ms |
| Live `--api-only` RAM (WS / Private) | 12.84 MiB / 4.98 MiB | 13.24 MiB / **4.37 MiB** | +0.40 WS / **-0.61 Private** |
| Live `--api-only` handles / threads | 169 / 5 | 184 / 5 | +15 handles / same |
| `/api/v1/health` latency (n=50) | p50=1.50 / p95=2.28 / p99=14.93 ms | **p50=1.27 / p95=1.68 / p99=2.24 ms** | **p99 6.7× faster** |
| MCP `tools/list` latency (n=30, 7167 B) | p50=1.82 / p95=2.41 / p99=2.60 ms | **p50=1.62 / p95=2.19 / p99=2.20 ms** | Faster across p50–p99 |
| Live security checks (`--api-only`) | unauth MCP open, bad Origin/Host untested | Host 403, MCP `localhost` Origin 403, headless ctrl 503, default MCP unauth 401, unauth `/auth/{id}` 401 | Verified |
| Live `--smoke-test --url about:blank` | exit 0, 1054.7 ms, `passed: true` | **exit 0, 1291.0 ms, `passed: true`**, `pluginsLoaded: 51`, `settingsCardCount: 51`, `settingsScrollable: true`, `noInnerHtmlUsed: true`, `adBlockVerified: true` | Passed (caught & fixed `about:blank` URI bug!) |

> Note: First post-fix `--api-only` Python run hit `WinError 10054` when `urllib` sent a POST body and Axum returned `403` early; re-running with `curl.exe` recorded exact HTTP status codes (`403`/`503`/`401`). The orphaned temp process (`PID 13220`) was stopped cleanly before the final release rebuild.

---

## 4. Honestly Unfixed / Deferred / Unverified

- **Deferred (`F-51`)**: Windows DPAPI (`CryptProtectData`) at-rest encryption for secrets stored in `config.json` (API/MCP secrets, Last.fm/ListenBrainz tokens, proxy credentials). Mitigated for now with `hasSecret`/redaction in UI payloads, plaintext-HTTP warnings on non-loopback hosts, and `BCryptGenRandom` tokens.
- **Deferred (`F-01` follow-up)**: Asymmetric Ed25519 `.sig` signature verification for auto-updates (currently mandatory SHA-256 verification via GitHub `asset.digest` / `SHA256SUMS` over strict HTTPS redirect allowlist).
- **Deferred minor**: `on_plugin_config_changed` in `src/app/window.rs` still uses `Handle::current().block_on(player.snapshot())` when toggling `taskbar-mediacontrol` on (reviewed as non-deadlocking, short async `RwLock` read, but stalls UI thread briefly under contention). `discord_worker` shutdown clears activity with `DiscordPluginConfig::default()`.
- **Not re-run post-fix**: `api.osv.dev` batch query was run at baseline (432 crates, 0 advisories) before removing `tower-http`, not re-queried after `Cargo.lock` changed (no new crates were added).
- **Not tested live**: Interactive Google-signed-in `music.youtube.com` playback/UI, real YouTube ads/DOM selectors on the live site, real audio DSP listening test, physical global hotkeys & Windows lock/sleep/mic `auto-pause` transitions, real Discord Desktop IPC pipe, real `yt-dlp` binary download, and live GitHub Releases self-update flow.
- **Pre-existing note**: Original prompt mentioned "50 plugins"; actual catalog in `src/plugins/registry.rs` contains **51** plugins.

---

## 5. Merge Command

Once you inspect the branch and smoke-test interactively on `music.youtube.com`:

```powershell
git checkout main
git merge --no-ff audit/full-hardening-v0.4
```
