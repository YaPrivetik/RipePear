use serde::{Deserialize, Serialize};
use url::Url;
use wry::{ProxyConfig, ProxyEndpoint};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AuthProxyConfig {
    pub enabled: bool,
    pub proxy: String,
}

/// Normalizes a proxy string by trimming whitespace and prepending `http://` when no scheme is present.
pub fn normalize_proxy_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        Some(trimmed.to_string())
    } else {
        Some(format!("http://{trimmed}"))
    }
}

/// Parses an HTTP/HTTPS/SOCKS5 proxy string into `wry::ProxyConfig`.
pub fn parse_wry_proxy(raw: &str) -> Option<ProxyConfig> {
    let normalized = normalize_proxy_url(raw)?;
    let parsed = Url::parse(&normalized).ok()?;
    if !parsed.username().is_empty() {
        tracing::warn!(
            "WebView2 proxy endpoint does not support inline username/password credentials in URL; backend reqwest plugins will still use them"
        );
    }
    let host = parsed.host_str()?.to_string();
    let port = parsed.port_or_known_default()?.to_string();
    let endpoint = ProxyEndpoint { host, port };
    match parsed.scheme() {
        "socks" | "socks5" | "socks5h" => Some(ProxyConfig::Socks5(endpoint)),
        "http" | "https" => Some(ProxyConfig::Http(endpoint)),
        _ => None,
    }
}

pub fn build_http_client(proxy_raw: Option<&str>) -> reqwest::Client {
    let ua = concat!("ripepear/", env!("CARGO_PKG_VERSION"));
    let base_builder = || {
        reqwest::Client::builder()
            .user_agent(ua)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(12))
    };

    if let Some(normalized) = proxy_raw.and_then(normalize_proxy_url) {
        let (safe_label, _) = crate::security::redact_proxy_url(&normalized);
        match reqwest::Proxy::all(&normalized) {
            Ok(proxy) => match base_builder().proxy(proxy).build() {
                Ok(client) => return client,
                Err(e) => {
                    tracing::warn!(
                        "Failed to build HTTP client with proxy '{}': {}; falling back to direct client",
                        safe_label,
                        e
                    );
                }
            },
            Err(e) => {
                tracing::warn!(
                    "Invalid proxy URL '{}': {}; falling back to direct client",
                    safe_label,
                    e
                );
            }
        }
    }

    match base_builder().build() {
        Ok(client) => client,
        Err(e) => {
            tracing::error!("Failed to build default HTTP client ({}); retrying with no_proxy()", e);
            if let Ok(client) = base_builder().no_proxy().build() {
                return client;
            }
            match reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(std::time::Duration::from_secs(12))
                .build()
            {
                Ok(client) => client,
                Err(e2) => {
                    tracing::error!("Fallback no_proxy HTTP client build also failed: {}", e2);
                    // Last-resort client without calling std::process::exit so Drop guards run cleanly.
                    reqwest::Client::builder()
                        .no_proxy()
                        .redirect(reqwest::redirect::Policy::none())
                        .build()
                        .unwrap_or_else(|e3| {
                            tracing::error!("Minimal HTTP client build failed: {}", e3);
                            reqwest::Client::new()
                        })
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_and_socks5_proxies() {
        match parse_wry_proxy("http://127.0.0.1:8080") {
            Some(ProxyConfig::Http(ep)) => {
                assert_eq!(ep.host, "127.0.0.1");
                assert_eq!(ep.port, "8080");
            }
            other => panic!("unexpected: {:?}", other),
        }
        match parse_wry_proxy("socks5://127.0.0.1:1080") {
            Some(ProxyConfig::Socks5(ep)) => {
                assert_eq!(ep.host, "127.0.0.1");
                assert_eq!(ep.port, "1080");
            }
            other => panic!("unexpected: {:?}", other),
        }
        assert!(parse_wry_proxy("").is_none());
    }
}
