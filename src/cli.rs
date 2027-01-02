use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliArgs {
    pub help: bool,
    pub version: bool,
    pub url: Option<String>,
    pub config_dir: Option<PathBuf>,
    pub devtools: bool,
    pub smoke_test: bool,
    pub smoke_timeout_secs: u64,
    pub api_only: bool,
    pub mcp_stdio: bool,
    pub mcp_url: Option<String>,
    pub mcp_token: Option<String>,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            help: false,
            version: false,
            url: None,
            config_dir: None,
            devtools: false,
            smoke_test: false,
            smoke_timeout_secs: 25,
            api_only: false,
            mcp_stdio: false,
            mcp_url: None,
            mcp_token: None,
        }
    }
}

fn has_cli_url_scheme(arg: &str) -> bool {
    ["http://", "https://", "youtubemusic://"]
        .iter()
        .any(|scheme| {
            arg.get(..scheme.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
        })
}

fn is_cli_startup_url(arg: &str) -> bool {
    has_cli_url_scheme(arg) || arg.eq_ignore_ascii_case("about:blank")
}

fn split_long_flag(arg: &str) -> Option<(&str, &str)> {
    let rest = arg.strip_prefix("--")?;
    let (name, value) = rest.split_once('=')?;
    if name.is_empty() {
        return None;
    }
    Some((name, value))
}

impl CliArgs {
    pub fn parse_from_os<I, S>(iter: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: Into<std::ffi::OsString>,
    {
        let mut args = Self::default();
        let mut it = iter.into_iter().map(Into::into);
        let _bin = it.next();

        while let Some(raw_os) = it.next() {
            let arg = raw_os.to_string_lossy();
            if let Some((name, value)) = split_long_flag(arg.as_ref()) {
                match name {
                    "url" => {
                        if value.is_empty() {
                            return Err("--url requires a value".to_string());
                        }
                        args.url = Some(value.to_string());
                    }
                    "config-dir" => {
                        if value.is_empty() {
                            return Err("--config-dir requires a path".to_string());
                        }
                        args.config_dir = Some(PathBuf::from(value));
                    }
                    "mcp-url" => {
                        if value.is_empty() {
                            return Err("--mcp-url requires a URL".to_string());
                        }
                        args.mcp_url = Some(value.to_string());
                    }
                    "mcp-token" => {
                        if value.is_empty() {
                            return Err("--mcp-token requires a bearer token".to_string());
                        }
                        args.mcp_token = Some(value.to_string());
                    }
                    "smoke-timeout" => {
                        let secs = value
                            .parse::<u64>()
                            .map_err(|_| format!("invalid --smoke-timeout: {value}"))?;
                        args.smoke_timeout_secs = secs.max(3);
                    }
                    _ => return Err(format!("unknown flag: --{name}={value}")),
                }
                continue;
            }

            match arg.as_ref() {
                "-h" | "--help" => args.help = true,
                "-v" | "--version" => args.version = true,
                "--devtools" => args.devtools = true,
                "--smoke-test" => args.smoke_test = true,
                "--api-only" => args.api_only = true,
                "--mcp-stdio" => args.mcp_stdio = true,
                "--mcp-url" => {
                    let val = it
                        .next()
                        .ok_or_else(|| "--mcp-url requires a URL".to_string())?;
                    let raw = val.to_string_lossy();
                    if raw.starts_with('-') {
                        return Err("--mcp-url requires a URL".to_string());
                    }
                    args.mcp_url = Some(raw.into_owned());
                }
                "--mcp-token" => {
                    let val = it
                        .next()
                        .ok_or_else(|| "--mcp-token requires a bearer token".to_string())?;
                    let raw = val.to_string_lossy();
                    if raw.starts_with("--") || raw == "-h" || raw == "-v" {
                        return Err("--mcp-token requires a bearer token".to_string());
                    }
                    args.mcp_token = Some(raw.into_owned());
                }
                "--url" => {
                    let val = it.next().ok_or_else(|| "--url requires a value".to_string())?;
                    let raw = val.to_string_lossy();
                    if raw.starts_with("--") {
                        return Err("--url requires a value".to_string());
                    }
                    args.url = Some(raw.into_owned());
                }
                "--config-dir" => {
                    let val = it
                        .next()
                        .ok_or_else(|| "--config-dir requires a path".to_string())?;
                    if val.to_string_lossy().starts_with("--") {
                        return Err("--config-dir requires a path".to_string());
                    }
                    args.config_dir = Some(PathBuf::from(val));
                }
                "--smoke-timeout" => {
                    let val = it
                        .next()
                        .ok_or_else(|| "--smoke-timeout requires seconds".to_string())?;
                    let s = val.to_string_lossy();
                    if s.starts_with('-') {
                        return Err("--smoke-timeout requires seconds".to_string());
                    }
                    let secs = s
                        .parse::<u64>()
                        .map_err(|_| format!("invalid --smoke-timeout: {s}"))?;
                    args.smoke_timeout_secs = secs.max(3);
                }
                other if is_cli_startup_url(other) => {
                    args.url = Some(other.to_string());
                }
                other if other.starts_with('-') => {
                    return Err(format!("unknown flag: {other}"));
                }
                other => {
                    return Err(format!("unexpected argument: {other}"));
                }
            }
        }
        Ok(args)
    }

    pub fn parse_from<I, S>(iter: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::parse_from_os(iter.into_iter().map(|s| std::ffi::OsString::from(s.into())))
    }

    pub fn help_text() -> &'static str {
        concat!(
            "RipePear\n",
            "Usage: ripepear [OPTIONS] [URL]\n\n",
            "Options:\n",
            "  --url <URL>               Open specific YouTube Music or test URL\n",
            "  --config-dir <PATH>       Override config & webview storage directory\n",
            "  --devtools                Open WebView DevTools on startup\n",
            "  --smoke-test              Run automated WebView2/IPC/plugin smoke test and exit\n",
            "  --smoke-timeout <SECS>    Smoke test timeout in seconds (default: 25)\n",
            "  --api-only                Run headless backend/API server without GUI window\n",
            "  --mcp-stdio               Run MCP JSON-RPC stdio bridge to a running RipePear instance\n",
            "  --mcp-url <URL>           Override MCP HTTP endpoint URL for --mcp-stdio\n",
            "  --mcp-token <TOKEN>       Override MCP Bearer token (prefer RIPEPEAR_MCP_TOKEN env var)\n",
            "  -v, --version             Print version\n",
            "  -h, --help                Print help\n"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_flags_and_positional_url() {
        let parsed = CliArgs::parse_from([
            "ripepear",
            "--smoke-test",
            "--smoke-timeout",
            "15",
            "--config-dir",
            "C:/tmp/pear",
            "youtubemusic://watch?v=dQw4w9WgXcQ",
        ])
        .unwrap();
        assert!(parsed.smoke_test);
        assert_eq!(parsed.smoke_timeout_secs, 15);
        assert_eq!(parsed.config_dir.unwrap(), PathBuf::from("C:/tmp/pear"));
        assert_eq!(parsed.url.unwrap(), "youtubemusic://watch?v=dQw4w9WgXcQ");
    }

    #[test]
    fn cli_rejects_unknown_flag() {
        let err = CliArgs::parse_from(["ripepear", "--bogus"]).unwrap_err();
        assert!(err.contains("unknown flag"));
    }

    #[test]
    fn cli_accepts_mixed_case_positional_url_schemes() {
        for raw in [
            "YouTubeMusic://watch?v=dQw4w9WgXcQ",
            "YOUTUBEMUSIC://watch?v=dQw4w9WgXcQ",
            "HTTPS://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "HTTP://music.youtube.com/watch?v=dQw4w9WgXcQ",
        ] {
            let parsed = CliArgs::parse_from(["ripepear", raw]).unwrap();
            assert_eq!(
                parsed.url.as_deref(),
                Some(raw),
                "dropped positional URL {raw}"
            );
        }
        assert!(
            CliArgs::parse_from(["ripepear", "YouTubeMusic:/watch?v=dQw4w9WgXcQ"])
                .unwrap_err()
                .contains("unexpected argument")
        );
        assert!(
            CliArgs::parse_from(["ripepear", "javascript:alert(1)"])
                .unwrap_err()
                .contains("unexpected argument")
        );
        let utf =
            CliArgs::parse_from(["ripepear", "HTTPS://music.youtube.com/watch?v=пример"]).unwrap();
        assert_eq!(
            utf.url.as_deref(),
            Some("HTTPS://music.youtube.com/watch?v=пример")
        );
        let parsed = CliArgs::parse_from([
            "ripepear",
            "--smoke-test",
            "YouTubeMusic://watch?v=dQw4w9WgXcQ",
        ])
        .unwrap();
        assert!(parsed.smoke_test);
        assert_eq!(
            parsed.url.as_deref(),
            Some("YouTubeMusic://watch?v=dQw4w9WgXcQ")
        );
        assert_eq!(
            crate::config::normalize_ytm_url(parsed.url.as_deref().unwrap()),
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ"
        );
    }

    #[test]
    fn cli_accepts_equals_forms_and_rejects_flag_as_value() {
        let parsed = CliArgs::parse_from([
            "ripepear",
            "--url=https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "--config-dir=C:/tmp/pear",
            "--smoke-timeout=12",
        ])
        .unwrap();
        assert_eq!(
            parsed.url.as_deref(),
            Some("https://music.youtube.com/watch?v=dQw4w9WgXcQ")
        );
        assert_eq!(parsed.config_dir.unwrap(), PathBuf::from("C:/tmp/pear"));
        assert_eq!(parsed.smoke_timeout_secs, 12);

        let err = CliArgs::parse_from(["ripepear", "--url", "--help"]).unwrap_err();
        assert!(err.contains("--url requires a value"));
        let dashed = CliArgs::parse_from(["ripepear", "--mcp-token", "-tok", "--config-dir", "-profile"]).unwrap();
        assert_eq!(dashed.mcp_token.as_deref(), Some("-tok"));
        assert_eq!(dashed.config_dir.unwrap(), PathBuf::from("-profile"));
        let err = CliArgs::parse_from(["ripepear", "library"]).unwrap_err();
        assert!(err.contains("unexpected argument"));
        let about = CliArgs::parse_from(["ripepear", "--smoke-test", "about:blank"]).unwrap();
        assert_eq!(about.url.as_deref(), Some("about:blank"));
    }

    #[test]
    fn cli_parses_mcp_flags_and_preserves_help_indentation() {
        let parsed = CliArgs::parse_from([
            "ripepear",
            "--mcp-stdio",
            "--mcp-url",
            "http://127.0.0.1:26539/mcp",
            "--mcp-token",
            "secret-tok",
        ])
        .unwrap();
        assert!(parsed.mcp_stdio);
        assert_eq!(parsed.mcp_url.as_deref(), Some("http://127.0.0.1:26539/mcp"));
        assert_eq!(parsed.mcp_token.as_deref(), Some("secret-tok"));
        let help = CliArgs::help_text();
        assert!(help.contains("\n  --mcp-stdio"));
        assert!(help.contains("\n  --mcp-url <URL>"));
        assert!(help.contains("\n  --mcp-token <TOKEN>"));
    }
}
