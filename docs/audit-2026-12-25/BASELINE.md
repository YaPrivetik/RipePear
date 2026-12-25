# RipePear v0.4.0 Baseline Metrics (`732c525`)

Date: 2026-12-25
Branch: `main` (`732c525`) -> audit branch `audit/full-hardening-v0.4`
Toolchain: `rustc 1.100.1 (20ddd0171 2026-11-25)` / `cargo 1.100.1 (3acc79c0c 2026-11-05)`
Environment: Windows (`F:\Projects\YTM Rust`; temp/APPDATA isolated on `C:`, drive `D:` untouched)

## Build, Test & Static Checks

| Check | Command | Exit Code | Result | Time |
|---|---|---:|---|---:|
| Full test suite | `cargo test --all-targets` | `0` | **87 passed, 0 failed** (72 unit, 3 api, 5 chaos, 3 mcp, 4 plugins_integration) | 87.94s |
| Clippy (strict) | `cargo clippy --all-targets -- -D warnings` | `0` | 0 warnings | 39.80s |
| No default features check | `cargo check --no-default-features` | `0` | clean | 9.96s |
| No default features tests | `cargo test --no-default-features` | `0` | **87 passed, 0 failed** | 30.52s |
| Release build | `cargo build --release` | `0` | `target/release/ripepear.exe` | 131.44s |
| OSV / RustSec lockfile scan | `Cargo.lock` -> `api.osv.dev/v1/querybatch` | `0` | `432` external crates, **0 advisories** | - |

Note: `cargo-audit` binary is not installed on this machine; dependency advisories were queried directly against `api.osv.dev/v1/querybatch` using exact versions from `Cargo.lock`.

## Release Artifact Size

- `target/release/ripepear.exe`: **6,696,448 bytes** (**6.386 MiB**)

## Live Runtime Baseline (Isolated Temp Config)

User `%APPDATA%` profile was NOT touched. No existing `ripepear.exe` process was running.

### Headless `--api-only` (`127.0.0.1`, ephemeral ports, `authStrategy: "NONE"`, `authRequired: false`)

- Cold start to `/api/v1/health` 200 OK: **560.13 ms**
- Process memory (idle after benchmarks): **12.84 MiB Working Set** / **4.98 MiB Private**
- Handles / Threads: **169 handles** / **5 threads**
- `GET /api/v1/health` latency (`n=50`): `p50=1.50 ms`, `p95=2.28 ms`, `p99=14.93 ms`
- `POST /mcp` `tools/list` latency (`n=30`, payload `7,167 B`): `p50=1.82 ms`, `p95=2.41 ms`, `p99=2.60 ms`

### GUI Smoke Test (`--smoke-test --smoke-timeout 15 --url about:blank`)

- Exit code: **`0`**
- Total elapsed: **1,054.7 ms**
- Result: `passed: true`, `pluginsLoaded: 51`, `settingsCardCount: 51`, `settingsRenderedOk: true`, `settingsScrollable: true`, `noInnerHtmlUsed: true`, `adBlockVerified: true`

## Notes

- Interactive live `music.youtube.com` playback / signed-in Google account session footprint was **not** measured in the automated baseline (no user session used).
- Both baseline and post-hardening numbers are measured on the same machine under isolated temp profiles for apples-to-apples comparison.
