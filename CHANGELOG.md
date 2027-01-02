# Changelog

All notable changes to **RipePear** (formerly `pear-desktop-rs`) are documented in this file.

## [0.6.2] - 2027-01-02

### Fixed
- **Mini-player seek drag**: `renderMiniPlayerOverlay()` no longer treats an in-progress drag as a missing duration and snaps the slider back to `00:00`.
- **Exponential volume writers**: precise-volume, sleep-timer restore, and crossfade now mark already-curved `video.volume` writes so `volumechange` does not apply the curve a second time.
- **`--api-only` role race**: the profile lock publishes `gui` / `api-only` before the wake listener is ready, and a GUI launch waits for that role instead of forwarding `FOCUS` into a headless process.
- **Autostart profile path**: Start at login bakes `--config-dir` for `RIPEPEAR_CONFIG_DIR` / `PEAR_CONFIG_DIR` profiles, and verbatim UNC config paths are rewritten to `\\server\share\...`.

### Verification
- `cargo clippy --all-targets -- -D warnings` (default + `devtools`), 3-matrix `cargo test` (`88` lib + `5` api + `5` chaos + `3` mcp + `4` plugins + `14` security), `cargo build --release`, live QA `53/53`, Node VM volume/seek `8/8`, and `--smoke-test --url about:blank` (`passed: true`, 51 plugins).

## [0.6.1] - 2027-01-02

### Fixed
- **Scrobbler retries**: capped Now Playing/scrobble retries with backoff, skipped unconfigured providers, and tracked Last.fm/ListenBrainz completion separately so a partial success cannot re-scrobble the service that already accepted the play.
- **Exponential volume**: native slider changes now apply the curve from the last linear/curved pair, and `__PEAR_INTERNAL_VOLUME__` stays set until the async `volumechange` event.
- **`--api-only` single-instance**: headless and GUI launches share the profile mutex without forwarding `FOCUS` across modes; a GUI start against `--api-only` exits instead of reporting success with no window.
- **API WebSocket revoke**: revoked clients are closed on outbound broadcasts and pings, not only on inbound commands.
- **Mini-player / PiP seek**: pointer capture plus a drag guard keep the slider from freezing or jumping mid-drag.
- **Lyrics auto-mode**: LRCLIB/NetEase plain text is kept; Lyrics.ovh is used only when no earlier plain fallback exists.
- **Discord / URLs / autostart / yt-dlp / config / CLI**: Discord buttons require a valid video id; IPv4-mapped IPv6 loopback/private hosts are blocked; public `http://` links can open again; autostart `--config-dir` is canonicalized and quoted safely; `yt-dlp` resolves next to the executable and from `PATH` without skipping the current directory; nested plugin config salvage keeps valid sibling fields; `--mcp-token` / `--config-dir` accept `-`-prefixed values in space form.

### Verification
- `cargo clippy --all-targets -- -D warnings` (default + `devtools`), 3-matrix `cargo test` (`86` lib + `5` api + `5` chaos + `3` mcp + `4` plugins + `14` security), `cargo build --release`, live QA `53/53`, Node VM volume curve `6/6`, and `--smoke-test --url about:blank` (`passed: true`, 51 plugins).

## [0.6.0] - 2026-12-30

### Security
- **API & MCP Servers Hardening**: Rejected browser `Origin` headers on WebSocket and `text/plain` CSRF on MCP, enforced strict loopback `Host` validation (including empty `hostname`, IPv6 ports, duplicate/comma-joined headers, and HTTP/1.0 no-Host), enforced `Bearer ` prefix, validated `seek-to`, `volume` (`0..=100`), `AddToQueue`, and Unicode char-length `search` bounds, rejected whitespace `Mcp-Session-Id` and notifications with `id`, and used case-insensitive `is_loopback_host` in IPC config-patch sanitization.
- **DPAPI, Config & Filesystem Safety**: Preserved unreadable `dpapi:` blobs on load/save and failed closed (`503`) in `register_client_and_issue_token` instead of overwriting them; migrated plaintext `lastfm.token` to DPAPI; rotated `config.json.corrupt` backups on repeated corruption; fixed UTF-8 slicing panic in `normalize_ytm_url`; blocked NTFS ADS paths and Windows reserved stems (`CONIN$`, `CONOUT$`) in `downloader`; guarded leading BOM/whitespace/newline CSV formulas and M3U URL schemes in `local_history`; kept strict exact-host and default-HTTPS-port checks on external API URLs.
- **Frontend & Updater**: Fixed DNT `fetch()` returning invalid `204` body, `new URL(...)` bypasses, path-rule matching against YTM search URLs, and stale XHR microtask poisoning; rejected `apiRoot: null` in `scrobbler`; fixed `mcp-server` `authRequired` UI default drift (`true`); passed `force = true` on rejected `UpdatePluginConfig` so focused inputs revert immediately; verified proxy client creation and Ed25519/SHA-256 updater hardening.

### Fixed
- **Backend Plugins & Runtime Wiring**:
  - Added `PlayerEvent::MetadataUpdated` so late `song_duration`, `album`, or cover updates enrich `cached_song` and push to `discord`, `scrobbler`, `tuna-obs`, and `lumiastream` without resetting playback trackers.
  - Enabled `reqwest` `"socks"` feature and added `normalize_proxy_url` so `socks5://` / `socks5h://` proxies work in backend plugins and the updater (`auth-proxy-adapter`).
  - `downloader`: skipped `--embed-thumbnail` for `wav`, forwarded configured `--proxy` to `yt-dlp`, fixed `cancel_rx.changed()` busy-spin on dropped sender, and delivered `DownloadFinished` via `eval_script_resuming` while suspended in tray.
  - `taskbar-mediacontrol` & `shortcuts`: filtered `cover_url` to `http://`/`https://` with no-cover retry for `souvlaki`, synced playback state/position on song change and seek jumps (`> 3s`), kept a single `OsMediaControls` instance (`set_stopped()` on disable) to avoid listener leaks, and accepted `MediaTrackNext`/`MediaTrackPrevious`.
  - `scrobbler`: added `lastfm_auth_url_for_root` for `libre.fm`, rejected empty title/artist and `NaN` positions, trimmed credentials, triggered Now Playing on `MetadataUpdated` and `PositionChanged` (`RepeatMode::One` / mid-track enable), and removed Maloja mention from `registry.rs`.
  - `synced-lyrics` & `sponsorblock`: prevented plain-only LRCLIB results from blocking NetEase synced fallback in `auto` mode when `show_lyrics_even_if_inexact = false`; short-circuited empty SponsorBlock `categories`.
  - `discord`, `tuna-obs`, `lumiastream`: pushed Discord immediately on config change, tracked `paused_since` on `VideoChanged`, resynced progress on seeks (`> 5s`), aborted Discord worker on timeout; throttled `tuna-obs` updates (`>= 1.5s`) and reset backoff on target change.
  - `auto-pause`, `notifications`, `local-history`: handled `PBT_APMRESUMESUSPEND`/`PBT_APMRESUMEAUTOMATIC`, cleared stale `paused_by_mic`/`paused_by_lock` flags on disable, mapped `urgency = "high"` to toast `duration="long"`, synced `set_window_focused` on start/tray hide, and rejected `NaN` in `HistoryTracker::on_position`.
  - `api-server` & `mcp-server`: added graceful WebSocket close on `shutdown_rx`, isolated MCP `get_lyrics` explicit `title` queries from `current_song` metadata (and mapped `ytmusic` -> `auto`), added `401`/`404` retry and loopback token refresh to `--mcp-stdio`, and fixed `watch::Sender::send_replace(true)` shutdown race and unconditional history flush on exit.
- **Core App & Win32 Lifecycle**: Fixed `pear-perf-mode` freezing `opacity: 0` entry animations (`animation: none`), Daylight Paper contrast (`pip` button, `lyric-error`, active pills), `tray` disable visibility restore, stale `SuspendCompleted` generations, off-UI-thread `open::that()`, and `stderr_task` timeout after `_job_guard` drop.
- **Frontend Core, DSP, Extra Plugins & Settings UI**:
  - `bridge.js`: ran plugin/settings `init()` before `hookVideoElement()`, reset `lastLikeState` on track change (`skip-disliked-songs`), added follow-up SPA `runDomSync` timers (`50`/`350`/`900ms`), and forwarded `onVolumeChanged`.
  - `plugins.js` & `plugins.css`: synced `audioCtx.setSinkId` (`custom-output-device`), clamped finite EQ gains/preamp, cancelled scheduled `normGainNode` ramps, applied `playback-speed`/`varispeed` live, reset `skip-silences` on song change/disable, ignored sleep-fade and reset `fadingOutActive` on queue end in `crossfade`, guarded `disable-autoplay`, invalidated stale `album-color-theme`/`ambient-mode` loads, exited PiP on disable, restored quality on `video-toggle`/`quality-changer` disable, used `#movie_player` captions module, tracked `sponsorblock` query sig, cleared lyrics state/size on disable/dock, kept `#movie_player.setVolume` in lockstep (`precise-volume`), and updated `unobtrusive-player` height variable (`60px`).
  - `plugins_extra.js` & `settings_ui.js`: added shared `window.__PEAR_CLOSE_POPOVER__`, stabilized `sleep-timer` `pillSig`, synced `mini-player` seek/volume and labels, fixed `resume-position` on song change without deleting at `elapsed < 10s`, handled cold-start `audio-profiles` volume and `preampDb`, made `Ctrl+K` close `command-palette` from inside input with `Tab` trap/i18n, rejected `< 0.2s` `ab-loop` and refreshed pill, compensated post-volume RMS in `loudness-normalization`, fixed `quick-track-actions` `"No lyrics loaded"` toast and `encodeURIComponent`, checked computed display in `auto-confirm-when-paused`, added scoped `MutationObserver` to `playlist-search`, stopped `Escape` propagation in key capture without closing Settings, updated shortcut/scrobble banners live, clamped `resume-position`/`local-history` inputs, and added `aria-label` to 7 missing range sliders.

### Verification
- Verified with `cargo clippy --all-targets -- -D warnings` (0 warnings), 3-matrix `cargo test` (`default`, `--features devtools`, `--no-default-features`: `107/107` each), `cargo build --release`, frontend harness (`43/43`), API/MCP chaos suite (`20/20`), and live `--smoke-test --url about:blank` (`passed: true`, 51 plugins / 51 cards).

## [0.5.0] - 2026-12-25

### Security
- **Ed25519 Signed Auto-Updates (`src/updater.rs`)**: Added mandatory Ed25519 `.sig` signature verification (`ed25519-dalek` with pinned release public key) alongside SHA-256 checksums and HTTPS redirect allowlist before staging any update binary.
- **DPAPI At-Rest Secret Encryption**: Protected stored `config.json` secrets (API/MCP HMAC keys, Last.fm/ListenBrainz tokens, and credentialed proxy URLs) with Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`, `dpapi:` prefix), transparently decrypting legacy plaintext configs on load and upgrading them on save.
- **CSPRNG & Mandatory Update Verification**: Replaced weak secret generation with `BCryptGenRandom`, added constant-time comparisons, strict release download URL validation, HTTPS redirect allowlist, and mandatory SHA-256 verification before staging updates (honoring explicit/system proxy before `.no_proxy()`).
- **Hardened API & MCP Servers**: Removed wildcard CORS (and dropped unused `tower-http`), added strict loopback `Host` and `Origin` validation (MCP rejects `http://localhost:*` origins with `403`), enforced auth on non-loopback binds, defaulted `mcp-server` `authRequired` to `true`, closed unauthenticated `POST /auth/{id}` under `AUTH_AT_FIRST`, enforced strict `Mcp-Session-Id` checks (including mixed batches), added body/batch/response size caps, stdin line draining, read-only stdio config reloads, and refused leaking auto-loaded tokens to non-loopback `--mcp-url` overrides.
- **IPC, Downloader & History Guards**: Kept `postIpc` private inside the injected frontend closure (no longer exposed on `window.__PEAR_CONTROL__`), gated `devtools` off by default (`default = []`), added Win32 `JobObjectGuard` (`KILL_ON_JOB_CLOSE`) and strict path/reserved-name guards to `downloader`, added `read_only_fallback` + CSV formula prefix `'` + M3U CRLF stripping to `local_history`, and enforced outbound URL allowlists/loopback checks in `integrations`, `sponsorblock`, `synced-lyrics`, and `scrobbler`.

### Fixed
- **Crash Safety & Win32 Lifecycle**: Fixed `auto_pause` hidden top-level `WS_OVERLAPPED` window (`WM_POWERBROADCAST`), `GetMessageW` `ret <= 0` handling, and `RegEnumKeyExW` buffer clamping; fixed late WebView2 `SuspendCompleted` desync; moved `rfd` dialogs off the UI thread with `FileDialogGuard`; removed UI-thread `block_on` when enabling `taskbar-mediacontrol`; deferred update relaunch until WebView2/runtime teardown; fixed Discord `activity_timeout_enabled` resurrection and 5s `SET_ACTIVITY` spam (plus clearing with last user config on shutdown); fixed `about:blank` URI handling in `--smoke-test`.
- **Frontend DSP, DNT & UX**: Resumed `AudioContext` on bypass when playing and suspended new contexts created while paused; cached `audioGraphKey` to prevent mid-stream teardown; moved loudness normalization analyser to a pre-gain tap; deleted dead `src/plugins/do_not_track.rs` and ported full DNT parity (including `navigator.sendBeacon`) to `bridge.js`; fixed `#button-shape-like`, `repeat-mode`, `exponential-volume` inverse curve, physical `e.code` shortcut capture, language-switch re-render, dead toggles, missing plugin drawers, `Tab` focus trap, and Daylight Paper `.pear-fui-rack` contrast.

### Changed & Optimized
- **Measured Performance**: Headless `--api-only` Private Bytes reduced from `4.98 MiB` to `4.37 MiB` (`-12.2%`), `/api/v1/health` p99 latency reduced from `14.93 ms` to `2.24 ms` (`6.7x` faster), MCP `tools/list` p50 reduced from `1.82 ms` to `1.62 ms`.
- **Frontend Overhead**: Throttled `timeUpdate` IPC (`1s` visible / `2s` hidden), gated `scrapeQueue()` on queue mutations, paused CSS animations in `pear-perf-mode`, deduplicated `backdrop-filter` passes, and offloaded Discord/Notifications/Tuna/Lumia to background workers.
- **Verified Live & Expanded Tests**: Added `tests/security_and_contract_test.rs` (**100** automated tests passing), zero OSV advisories across dependencies, and verified HTTP/MCP/playlists/lyrics/history live on an authenticated YouTube Music session.

## [0.4.0] - 2026-12-22

### Added
- **Rebrand to RipePear**: Renamed crate, binary (`ripepear.exe`), library (`ripepear`), GitHub repository (`YaPrivetik/RipePear`), UI, tray, notifications, MCP server, and updater, with automatic one-time migration of legacy `pear-desktop-rs` `config.json`, `history.json`, WebView2 session, and Windows autostart entry (`PearDesktopRs` -> `RipePear`).
- **Built-in MCP Server (`mcp-server`, opt-in)**: Added a Model Context Protocol (MCP) AI Agent Bridge supporting Streamable HTTP (`127.0.0.1:26539/mcp`, `GET /mcp/health`, `DELETE /mcp`) and a `--mcp-stdio` CLI bridge (`--mcp-url`, `--mcp-token`). Exposes 22 tools (playback, queue, search, recommendations, browse, playlists, history, lyrics, plugins), 5 live resources (`pear://state`, `pear://song/current`, `pear://queue`, `pear://history`, `pear://plugins`), and 3 prompts (`curate_playlist`, `discover_similar`, `listening_recap`), with Origin validation, optional Bearer auth on loopback (auto-enforced on non-loopback hosts), and one-click Settings copy actions.
- **4 Built-in CSS Themes**: Added selectable built-in themes (`OLED Obsidian`, `Warm Vinyl`, `Nordic Slate`, `Daylight Paper`) under Settings -> CSS Themes, persisted across restarts.
- **Full Russian Localization**: Localized UI, navigation, Settings modal, and all 51 plugin names/descriptions into Russian alongside English.
- **Native Frameless PiP Mode**: Added WebView2-friendly always-on-top Picture-in-Picture mode (`SetPipMode`) with hover playback controls, seek bar, resize handles, and `Esc` exit.
- **Native Windows Executable Icon Resource (`build.rs`)**: Embedded multi-resolution `assets/pear-icon.ico` (`16`–`256px`) directly into `ripepear.exe` via `assets/app.rc`.

### Changed
- **Minimalist Geometric App Icon**: Redesigned `assets/pear-icon.svg`, `assets/pear-icon.ico` (`16`–`256px`), `src/app/icon.rs`, and inline navbar/settings SVGs into a clean matte-obsidian squircle with a geometric ripe-pear silhouette, leaf, and negative-space play triangle.
- **Frameless Resizable Mini-Player**: Removed OS window borders (`set_decorations(false)` with Windows 11 rounded corners), added 8 edge/corner resize handles (`DragResizeWindow` IPC), minimum window bounds, and responsive scaling.
- **UI Polish & Adaptive Controls**: Added subtle CSS micro-animations (respecting `prefers-reduced-motion`), adaptive navbar Settings button (never collides with the search bar), and Synced Lyrics source selector (`auto`, `lrclib`, `ytmusic`) with opt-in auto-open.

### Fixed
- **Settings Modal & Overlay Scrolling**: Fixed CSS Flexbox shrinking (`flex-shrink: 0` on scrollable lists), replaced nested-scroller wheel blocking with ancestor-walking wheel handling, and added keyboard scroll navigation.
- **Themes & Startup Persistence**: Fixed theme CSS seams and contrast against live YouTube Music styles (`html[music-web-color-migration]`, repeating background gradients, chip heights, dark navbar blur overrides) and ensured the saved theme applies cleanly on reload instead of falling back.
- **Bottom Player-Bar Toolbar**: Anchored `#pear-player-pills` before `#volume-slider` with compact icon-only mode at 4+ pills or narrow widths, stopped click/pointer bubbling so pill clicks no longer toggle the full-screen player page, and added automatic re-attachment after exiting Mini-Player or PiP.
- **Crossfade Volume Spike**: Frozen loudness normalization during crossfade, filtered async `volumechange` echoes, handled early `onSongChanged` prefetch with `pendingFadeIn`, and enforced a strictly monotonic fade-out curve.
- **Runtime & Frontend Overhead**: Offloaded `history.json` persistence to a debounced background writer (`spawn_blocking` + compact JSON + shutdown flush), narrowed and filtered the frontend `MutationObserver` to player/nav/popup/queue containers (ignoring own UI, ripples, and browse feed churn), and eliminated repeated `AppConfig`/`PlayerState` cloning on `500ms` `PositionChanged` ticks.

## [0.3.0] - 2026-12-17

### Added
- **50 Built-in Plugins**: Added Sleep Timer, Mini Player, Auto-Pause (lock/sleep & mic), Resume Playback Position, Audio Profiles per Device, Command Palette (`Ctrl+K`), A-B Loop & Bookmarks, Loudness Normalization, Local History & Export (`JSON`/`CSV`/`M3U`), Quick Track Actions, Auto-Confirm When Paused, and Playlist Searcher.
- **Built-in Auto-Updater**: Automatic GitHub Releases check on startup (`src/updater.rs`) with one-click download, self-replace, and restart from Settings -> Status.
- **Head-to-Head Benchmarks**: Added clean-session comparison against official `pear-desktop` `v3.12.1` in `README.md`.

### Changed
- **Redesigned Settings UI (`Ctrl+,`)**: Two-pane layout with left navigation rail, category counters, `/` search shortcut, progressive-disclosure `Configure` drawers, and custom-styled controls.
- **10 Plugin UX Upgrades**: Key-capture UI for Shortcuts, Equalizer presets + Preamp + dB readouts, Last.fm browser OAuth + custom API URLs, Downloader progress/cancel/folder picker/quality selector, draggable/dockable Synced Lyrics + YTM fallback, native WinRT Toasts with cover art, SponsorBlock category colors + Undo, Crossfade Fade-Out/Fade-In, player-bar Video Toggle, and API Server status/token copy.

### Fixed
- **12 Upstream Issue Fixes**: Resolved keybind conflicts, audio/DSP edge cases, lyrics matching, downloader reliability, and UI polish items ported from upstream issues.

## [0.2.0] - 2026-12-16

### Added
- **WebView2 & Tray Memory Diet**: Added `TrySuspend` / `Resume`, `MemoryUsageLevel::Low`, throttled `K32EmptyWorkingSet` trim during tray playback, `--disable-gpu` option, and capped Tokio worker threads (`2` workers, `4` blocking).
- **Chaos & Lifecycle Test Suite**: Added `tests/chaos_and_lifecycle_test.rs` covering config fuzzing, metadata fuzzing, network chaos, single-instance locking, and soak tests (52 total automated tests).

### Fixed
- **Zero-Panic Hardening (`panic = abort`)**: Eliminated runtime panics on `Duration::from_secs_f64`, `Instant::now() - 5s`, `ConfigStore` lock poisoning, missing HWND in `souvlaki`, and non-UTF-16 args; added HTTP body limits (`2 MiB`), bounded channels (`256`), and graceful plugin shutdown.
- **Frontend & DSP**: Fixed `isPaused` playback-state drift, guarded script injection to top-frame `music.youtube.com`, bypassed idle Web Audio DSP nodes, suspended `AudioContext` on pause, and throttled hidden DOM/CSS work.
- **Win32 Lifecycle**: Enforced single-instance lock before Tokio/EventLoop with loopback wake, fixed UTF-16 autostart registry writes, switched to `run_return` + `Event::LoopDestroyed` tray cleanup, and fixed multi-monitor DPI geometry.

## [0.1.0] - 2026-12-12

### Added
- Initial release of `pear-desktop-rs` (Apache-2.0): native Rust + Win32 + WebView2 YouTube Music desktop client (`4.99 MB` x86_64 Windows binary).
- Core plugin architecture, IPC bridge, HTTP/WebSocket remote control API (`--api-only` headless support), system tray, global media keys, and initial plugin set.
