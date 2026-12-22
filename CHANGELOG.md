# Changelog

All notable changes to **RipePear** (formerly `pear-desktop-rs`) are documented in this file.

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
