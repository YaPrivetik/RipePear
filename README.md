# RipePear

[![Release](https://img.shields.io/github/v/release/YaPrivetik/RipePear)](https://github.com/YaPrivetik/RipePear/releases/latest)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D6.svg)](#requirements--build)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](#requirements--build)

Native Rust YouTube Music desktop client inspired by [pear-devs/pear-desktop](https://github.com/pear-devs/pear-desktop): built on native OS WebViews (`tao` + `wry`) with 51 built-in plugins, 4 built-in CSS themes (`OLED Obsidian`, `Warm Vinyl`, `Nordic Slate`, `Daylight Paper`), full Russian/English UI localization, a frameless resizable Mini-Player, native always-on-top Picture-in-Picture, an async HTTP/WebSocket remote control API, a Model Context Protocol (MCP) server for AI agents, Discord Rich Presence, Last.fm/ListenBrainz scrobbling, SponsorBlock, synced lyrics, and OS media controls.

> **Early Release Notice:** `RipePear` is under active development (`v0.5.0`). If YouTube Music changes its web UI and something breaks, please [open an issue](https://github.com/YaPrivetik/RipePear/issues) with reproduction steps.

## Quick Download

1. Download `ripepear.exe` (`6.67 MiB`) from [GitHub Releases](https://github.com/YaPrivetik/RipePear/releases/latest).
2. Run the executable directly on Windows 10/11 (uses the built-in Microsoft Edge WebView2 Runtime).

## Pear Desktop (Electron) vs RipePear

| Feature | Pear Desktop (Electron) | RipePear |
|---|---|---|
| **Core Stack** | Electron (Node.js + bundled Chromium) | Rust (`tao` + `wry` + `tokio` + `axum`) |
| **WebView Engine** | Bundled Chromium | OS native WebView (Edge WebView2 on Windows) |
| **Executable Size** | `238.47 MB` EXE (`399.34 MB` unpacked) | `6.67 MiB` single binary |
| **Plugins** | JS/TS in Node.js | Native async Rust (`tokio`) + 51 built-in plugins |
| **Audio DSP Overhead** | Depends on loaded scripts | Lazy `AudioContext` (initialized only when EQ/Compressor/Normalization/Visualizer/Skip-Silences are enabled) |
| **Remote API (`26538`)** | Fastify / Node.js | `axum` HTTP + WebSocket with `--api-only` headless mode |
| **AI Agent Bridge (MCP)** | - | Built-in `mcp-server` plugin (Streamable HTTP `26539` + `--mcp-stdio` bridge) |
| **License** | MIT | Apache-2.0 |

## Benchmarks & Resource Usage (`v0.5.0` vs Official `v3.12.1`)

> Measured on clean isolated profiles (`--user-data-dir` / `--config-dir`): Windows 11 Pro, AMD Ryzen 5 5500 (12 threads), 15.9 GB RAM, `--release` (`6.67 MiB` binary vs official `238.47 MB` EXE / `399.34 MB` unpacked). Official `pear-desktop` `v3.12.1` numbers were recorded previously on the same machine.

| Scenario | Official `pear-desktop` `v3.12.1` (Total WS / Private, CPU) | `RipePear` `v0.5.0` (Total WS / Private, CPU) | Rust Host Only (WS / Private) |
|---|---|---|---|
| **Cold Startup (Window Ready)** | `2,277 ms` | `252 ms` *(median of 3: 250.5–254.1 ms)* | `252 ms` |
| **Initial Page Load (`0-8s`)** | `994.83 MB` / `753.29 MB`, `5%` (`79.02 MB` VRAM) | `636.75 MiB` / `468.16 MiB`, `1.6%` | `35.37 MiB` / `8.34 MiB` |
| **Active GUI (`music.youtube.com`)** | `1,186.21 MB` / `821.53 MB`, `3%` | `636.66 MiB` / `467.95 MiB`, `0.1%` | `35.37 MiB` / `8.34 MiB` |
| **Minimized Window** | `883.55 MB` / `668.45 MB`, `1%` | `606.05 MiB` / `429.33 MiB`, `0.5%` | `35.38 MiB` / `9.08 MiB` |
| **Tray (`TrySuspend`)** | - | `451.39 MiB` / `362.27 MiB`, `0.0%` | `35.38 MiB` / `9.08 MiB` |
| **Headless `--api-only`** | - | `13.60 MiB` / `4.61 MiB`, `0.0%` | `13.60 MiB` / `4.61 MiB` |

- **Memory savings vs Electron**: `-46.3%` Working Set (`-43.0%` Private) in Active GUI, `-31.4%` Working Set (`-35.8%` Private) when Minimized.
- **Tray (`TrySuspend`) savings**: `-29.1%` Working Set vs Active GUI (`451.39 MiB` vs `593.90 MB` on `v0.3.0`), `0.0%` CPU.
- **Headless API throughput & latency (`--api-only`, `d185af1`)**:
  - `/api/v1/health` keep-alive (`1` thread, `n=1000`): **`1,815.7 req/s`**, avg `0.550 ms` (`p95=0.658 ms`, `p99=0.769 ms`).
  - `/api/v1/health` keep-alive (`8` threads, `n=1600`): **`7,504.2 req/s`**, avg `1.045 ms` (`p95=1.348 ms`, `p99=1.546 ms`).
  - MCP `tools/list` (`7,167 B`, `n=50`): `p50=0.83 ms` / `p95=0.99 ms` / `p99=1.02 ms`.
- **Automated WebView2 smoke test (`--smoke-test --url about:blank`, `d185af1`)**: `845.3 ms` (`51/51` plugins).

## Architecture

- **Window & WebView**: `tao` + `wry` using native Edge WebView2 with tray memory trimming (`MemoryUsageLevel::Low`, `TrySuspend`).
- **Event-Driven Backend**: Multi-threaded `tokio` runtime with `broadcast::Sender<PlayerEvent>` and `Arc<RwLock<PlayerState>>`.
- **Trusted-Types-Safe Frontend**: Embedded vanilla JS/CSS (`innerHTML`-free, private IPC closure), lazy `AudioContext` with pre-gain loudness tap, and a two-pane Settings modal (`Ctrl+,`).
- **Hardened IPC, Updates & API**: Origin/Host-validated WebView IPC and API/MCP endpoints (no wildcard CORS), DPAPI-encrypted secrets at rest in `config.json`, per-install `BCryptGenRandom` HMAC-SHA256 tokens, mandatory SHA-256 + Ed25519 `.sig` update verification, and native WinRT toast notifications.

## Requirements & Build

- **OS**: Windows 10/11 with Edge WebView2 Runtime
- **Toolchain**: Rust **1.88+** (Edition 2024)
- **Optional**: `yt-dlp` and `ffmpeg` on `PATH` for **Downloader**; Last.fm API Key/Secret or ListenBrainz token for **Scrobbler**

```powershell
cargo build --release
.\target\release\ripepear.exe
```

### CLI Options

```text
Usage: ripepear [OPTIONS] [URL]

Options:
  --url <URL>               Open specific YouTube Music or test URL
  --config-dir <PATH>       Override config & webview storage directory
  --devtools                Open WebView DevTools on startup
  --smoke-test              Run automated WebView2/IPC/plugin smoke test and exit
  --smoke-timeout <SECS>    Smoke test timeout in seconds (default: 25)
  --api-only                Run headless backend/API server without GUI window
  --mcp-stdio               Run MCP JSON-RPC stdio bridge to a running RipePear instance
  --mcp-url <URL>           Override MCP HTTP endpoint URL for --mcp-stdio
  --mcp-token <TOKEN>       Override MCP Bearer token for --mcp-stdio
  -v, --version             Print version
  -h, --help                Print help
```

## Built-in Plugins (51)

- **Privacy & Performance (3)**: `do-not-track` *(default)*, `performance-improvement`, `auth-proxy-adapter`
- **Core & UI (20)**: `navigation` *(default)*, `in-app-menu` *(default)*, `notifications`, `shortcuts` *(default)*, `taskbar-mediacontrol` *(default)*, `album-color-theme`, `ambient-mode`, `blur-nav-bar`, `transparent-player`, `unobtrusive-player`, `picture-in-picture`, `visualizer`, `clock`, `album-actions`, `video-toggle`, `captions-selector`, `mini-player`, `command-palette`, `quick-track-actions`, `playlist-search`
- **Audio & Playback (20)**: `sponsorblock`, `synced-lyrics`, `equalizer`, `audio-compressor`, `exponential-volume`, `precise-volume`, `playback-speed`, `quality-changer`, `skip-disliked-songs`, `skip-silences`, `crossfade`, `disable-autoplay`, `custom-output-device`, `sleep-timer`, `auto-pause`, `resume-position`, `audio-profiles`, `ab-loop`, `loudness-normalization`, `auto-confirm-when-paused` *(default)*
- **Integrations (8)**: `discord`, `api-server`, `mcp-server`, `scrobbler`, `downloader`, `tuna-obs`, `lumiastream`, `local-history`

Press `Ctrl+,` (or click `Settings` in the navbar) to browse, search (`/`), switch languages (Russian/English), pick one of the 4 built-in CSS themes (`OLED Obsidian`, `Warm Vinyl`, `Nordic Slate`, `Daylight Paper`), or load custom `.css` themes.

## Remote Control API (`api-server`)

When `api-server` is enabled (or with `--api-only`), the server listens on `127.0.0.1:26538`:

1. Under `AUTH_AT_FIRST` (default), copy a Bearer token from Settings → API Server (unauthenticated `POST /auth/{id}` is rejected with `401`). For open loopback access, switch Auth Strategy to `NONE`:
   ```powershell
   curl.exe -X POST http://127.0.0.1:26538/auth/my-client -H "Authorization: Bearer <existingToken>"
   ```
2. Use `Authorization: Bearer <accessToken>` with:
   - `GET /api/v1/health`, `/api/v1/song` (includes `elapsedMilliseconds`), `/api/v1/queue`, `/api/v1/volume`, `/api/v1/repeat-mode`, `/api/v1/shuffle`, `/api/v1/like-state`, `/api/v1/plugins`
   - `POST /api/v1/play`, `/pause`, `/toggle-play`, `/next`, `/previous`, `/like`, `/dislike`, `/toggle-mute`, `/shuffle`, `/seek-to`, `/volume`, `/switch-repeat`, `/search`, `/play-playlist`, `/queue`, `DELETE /api/v1/queue/{index}`
   - `GET /api/v1/ws` (real-time event stream & WebSocket control)

## MCP Server (`mcp-server`)

Enable **MCP Server (AI Agent Bridge)** in Settings (`Ctrl+,` → Integrations) to connect AI agents and MCP clients to RipePear over Streamable HTTP or stdio:

- **Streamable HTTP endpoint**: `http://127.0.0.1:26539/mcp` (health check at `GET /mcp/health`, session teardown via `DELETE /mcp`).
- **Stdio bridge**: run `ripepear.exe --mcp-stdio` (auto-reads endpoint & Bearer token from `config.json`; override with `--mcp-url <URL>`, `--mcp-token <TOKEN>`, or `--config-dir <PATH>`).
- **Authentication**: Bearer token required by default (`authRequired: true`, toggleable on loopback and automatically enforced on non-loopback hosts), with one-click **Copy MCP Config JSON**, **Copy Bearer Token**, and **Copy Endpoint URL** buttons in Settings.

Example MCP client configuration (use **Copy MCP Config JSON** in Settings to auto-fill the full executable path and Bearer header):

```json
{
  "mcpServers": {
    "ripepear": {
      "url": "http://127.0.0.1:26539/mcp"
    },
    "ripepear-stdio": {
      "command": "C:\\path\\to\\ripepear.exe",
      "args": ["--mcp-stdio"]
    }
  }
}
```

When Bearer auth is enabled, include `"headers": { "Authorization": "Bearer <token>" }` on the HTTP entry; for `--mcp-stdio`, the endpoint and token are auto-loaded from `config.json` (pass `--config-dir <PATH>`, or `--mcp-url` / `--mcp-token`, when targeting another profile or remote host).

Exposed MCP capabilities:

- **22 tools**:
  - *Playback & Queue*: `get_playback_state`, `playback_control`, `seek_to`, `set_volume`, `set_repeat_mode`, `get_queue`, `play_track`, `add_to_queue`, `play_queue_index`, `remove_from_queue`
  - *Search & Discovery*: `search_music`, `get_recommendations`, `browse_music`
  - *Playlists*: `list_playlists`, `create_playlist`, `add_to_playlist`, `remove_from_playlist`, `play_playlist` *(library playlist listing/editing requires a signed-in GUI session)*
  - *History, Lyrics & Plugins*: `get_listening_history`, `get_lyrics`, `list_plugins`, `set_plugin_enabled`
- **5 resources**: `pear://state`, `pear://song/current`, `pear://queue`, `pear://history`, `pear://plugins`
- **3 prompts**: `curate_playlist`, `discover_similar`, `listening_recap`

## Configuration & Verification

- **Config path (Windows)**: `%APPDATA%\RipePear\RipePear\config\config.json` (auto-migrates legacy `%APPDATA%\pear-devs\pear-desktop-rs\config` on first launch; override via `--config-dir`, `RIPEPEAR_CONFIG_DIR`, or `PEAR_CONFIG_DIR`).

```powershell
cargo clippy --all-targets -- -D warnings
cargo test --no-fail-fast
cargo run -- --smoke-test --config-dir "$env:TEMP\pear-smoke" --smoke-timeout 25
```

## Attribution & License

Inspired by [pear-devs/pear-desktop](https://github.com/pear-devs/pear-desktop) (MIT). Licensed under **Apache-2.0** ([LICENSE](LICENSE)).
