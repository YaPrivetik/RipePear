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
                    args.mcp_url = Some(val.to_string_lossy().into_owned());
                }
                "--mcp-token" => {
                    let val = it
                        .next()
                        .ok_or_else(|| "--mcp-token requires a bearer token".to_string())?;
                    args.mcp_token = Some(val.to_string_lossy().into_owned());
                }
                "--url" => {
                    let val = it.next().ok_or_else(|| "--url requires a value".to_string())?;
                    args.url = Some(val.to_string_lossy().into_owned());
                }
                "--config-dir" => {
                    let val = it
                        .next()
                        .ok_or_else(|| "--config-dir requires a path".to_string())?;
                    args.config_dir = Some(PathBuf::from(val));
                }
                "--smoke-timeout" => {
                    let val = it
                        .next()
                        .ok_or_else(|| "--smoke-timeout requires seconds".to_string())?;
                    let s = val.to_string_lossy();
                    let secs = s
                        .parse::<u64>()
                        .map_err(|_| format!("invalid --smoke-timeout: {s}"))?;
                    args.smoke_timeout_secs = secs.max(3);
                }
                other if other.starts_with("http://")
                    || other.starts_with("https://")
                    || other.starts_with("youtubemusic://") =>
                {
                    args.url = Some(other.to_string());
                }
                other if other.starts_with('-') => {
                    return Err(format!("unknown flag: {other}"));
                }
                _ => {}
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
