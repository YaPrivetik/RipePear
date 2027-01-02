use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tracing::{debug, warn};

pub const DEFAULT_YTM_URL: &str = "https://music.youtube.com";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct WindowSizeConfig {
    pub width: u32,
    pub height: u32,
}

impl Default for WindowSizeConfig {
    fn default() -> Self {
        Self {
            width: 1100,
            height: 550,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct WindowPositionConfig {
    pub x: i32,
    pub y: i32,
}

impl Default for WindowPositionConfig {
    fn default() -> Self {
        Self { x: -1, y: -1 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub tray: bool,
    pub app_visible: bool,
    pub auto_updates: bool,
    pub always_on_top: bool,
    pub hide_menu: bool,
    pub start_at_login: bool,
    pub disable_hardware_acceleration: bool,
    pub remove_upgrade_button: bool,
    pub tray_click_play_pause: bool,
    pub resume_on_start: bool,
    pub like_buttons: String,
    pub swap_like_buttons_order: bool,
    pub proxy: String,
    pub starting_page: String,
    pub override_user_agent: bool,
    pub themes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_window_title: Option<String>,
}

impl Default for AppOptions {
    fn default() -> Self {
        Self {
            language: None,
            tray: false,
            app_visible: true,
            auto_updates: true,
            always_on_top: false,
            hide_menu: false,
            start_at_login: false,
            disable_hardware_acceleration: false,
            remove_upgrade_button: false,
            tray_click_play_pause: false,
            resume_on_start: true,
            like_buttons: String::new(),
            swap_like_buttons_order: false,
            proxy: String::new(),
            starting_page: String::new(),
            override_user_agent: false,
            themes: Vec::new(),
            custom_window_title: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppConfig {
    #[serde(rename = "window-size")]
    pub window_size: WindowSizeConfig,
    #[serde(rename = "window-maximized")]
    pub window_maximized: bool,
    #[serde(rename = "window-position")]
    pub window_position: WindowPositionConfig,
    pub url: String,
    pub options: AppOptions,
    pub plugins: BTreeMap<String, serde_json::Value>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut cfg = Self {
            window_size: WindowSizeConfig::default(),
            window_maximized: false,
            window_position: WindowPositionConfig::default(),
            url: DEFAULT_YTM_URL.to_string(),
            options: AppOptions::default(),
            plugins: BTreeMap::new(),
        };
        cfg.ensure_default_plugins();
        cfg
    }
}

fn is_valid_ytm_url(raw: &str) -> bool {
    if raw.len() > 2048 {
        return false;
    }
    url::Url::parse(raw).is_ok_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && matches!(u.port(), None | Some(443))
            && u.host_str()
                .is_some_and(|h| h.eq_ignore_ascii_case("music.youtube.com"))
    })
}

impl AppConfig {
    /// Seeds missing entries for plugins marked `default_enabled` without overriding user choices.
    pub fn ensure_default_plugins(&mut self) {
        for p in crate::plugins::registry::catalog() {
            if p.default_enabled {
                self.plugins
                    .entry(p.id.to_string())
                    .or_insert_with(|| serde_json::json!({ "enabled": true }));
            }
        }
    }

    /// Returns true if the given plugin is explicitly enabled in config.
    pub fn is_plugin_enabled(&self, plugin_id: &str) -> bool {
        self.plugins
            .get(plugin_id)
            .and_then(|v| v.get("enabled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    /// Reads typed plugin configuration merged with `T::default()` for missing fields.
    /// Invalid individual fields are skipped so one bad value cannot reset `enabled`.
    pub fn plugin_config<T>(&self, plugin_id: &str) -> T
    where
        T: Default + Serialize + DeserializeOwned,
    {
        let mut base = serde_json::to_value(T::default()).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(existing) = self.plugins.get(plugin_id) {
            salvage_plugin_config::<T>(&mut base, existing);
        }
        serde_json::from_value(base).unwrap_or_default()
    }

    /// Writes typed plugin configuration.
    pub fn set_plugin_config<T>(&mut self, plugin_id: &str, value: &T)
    where
        T: Serialize,
    {
        if let Ok(json_val) = serde_json::to_value(value) {
            self.plugins.insert(plugin_id.to_string(), json_val);
        }
    }

    /// Sets only the `enabled` field of a plugin, preserving its remaining settings.
    pub fn set_plugin_enabled(&mut self, plugin_id: &str, enabled: bool) {
        let entry = self
            .plugins
            .entry(plugin_id.to_string())
            .or_insert_with(|| serde_json::json!({}));
        if let Some(obj) = entry.as_object_mut() {
            obj.insert("enabled".to_string(), serde_json::Value::Bool(enabled));
        } else {
            *entry = serde_json::json!({ "enabled": enabled });
        }
    }

    /// Merges a partial JSON patch into a plugin's config object.
    pub fn merge_plugin_patch(&mut self, plugin_id: &str, patch: &serde_json::Value) {
        let entry = self
            .plugins
            .entry(plugin_id.to_string())
            .or_insert_with(|| serde_json::json!({}));
        merge_json(entry, patch);
    }

    /// Returns the startup URL taking `resumeOnStart` and `startingPage` into account.
    pub fn effective_startup_url(&self, cli_override: Option<&str>) -> String {
        self.effective_startup_url_validated(cli_override, false)
    }

    pub fn effective_startup_url_validated(
        &self,
        cli_override: Option<&str>,
        allow_local_and_about: bool,
    ) -> String {
        if let Some(raw) = cli_override {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                let normalized = normalize_ytm_url(trimmed);
                let local_ok = allow_local_and_about
                    && (normalized.eq_ignore_ascii_case("about:blank")
                        || crate::security::is_loopback_http_url(&normalized));
                if local_ok || is_valid_ytm_url(&normalized) {
                    return normalized;
                }
                warn!("Rejected untrusted CLI startup URL: {}", normalized);
            }
        }
        if !self.options.starting_page.trim().is_empty() {
            let page = self.options.starting_page.trim();
            let lower = page.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                let normalized = url::Url::parse(page)
                    .map(|u| u.to_string())
                    .unwrap_or_else(|_| normalize_ytm_url(page));
                if is_valid_ytm_url(&normalized) {
                    return normalized;
                }
            } else {
                let slash = if page.starts_with('/') { "" } else { "/" };
                return format!("{DEFAULT_YTM_URL}{slash}{page}");
            }
        }
        if self.options.resume_on_start && is_valid_ytm_url(&self.url) {
            return self.url.clone();
        }
        DEFAULT_YTM_URL.to_string()
    }

    fn transform_secret_fields(
        &mut self,
        f: fn(&str) -> Result<String, &'static str>,
        encrypt_only_authed_proxy: bool,
    ) -> Result<(), &'static str> {
        let transform_proxy = |raw: &mut String| -> Result<(), &'static str> {
            if raw.is_empty() {
                return Ok(());
            }
            if encrypt_only_authed_proxy {
                let (_, had_auth) = crate::security::redact_proxy_url(raw);
                if had_auth {
                    *raw = f(raw)?;
                }
            } else {
                *raw = f(raw)?;
            }
            Ok(())
        };
        transform_proxy(&mut self.options.proxy)?;

        if let Some(obj) = self
            .plugins
            .get_mut("auth-proxy-adapter")
            .and_then(|v| v.as_object_mut())
            && let Some(raw) = obj.get("proxy").and_then(|v| v.as_str()).map(str::to_string)
        {
            let mut updated = raw;
            transform_proxy(&mut updated)?;
            obj.insert("proxy".to_string(), serde_json::Value::String(updated));
        }
        for plugin_id in ["api-server", "mcp-server"] {
            if let Some(obj) = self.plugins.get_mut(plugin_id).and_then(|v| v.as_object_mut())
                && let Some(raw) = obj.get("secret").and_then(|v| v.as_str()).map(str::to_string)
                && !raw.is_empty()
            {
                obj.insert("secret".to_string(), serde_json::Value::String(f(&raw)?));
            }
        }
        if let Some(scrobblers) = self
            .plugins
            .get_mut("scrobbler")
            .and_then(|v| v.as_object_mut())
            .and_then(|m| m.get_mut("scrobblers"))
            .and_then(|v| v.as_object_mut())
        {
            if let Some(lfm) = scrobblers.get_mut("lastfm").and_then(|v| v.as_object_mut()) {
                for key in ["secret", "sessionKey", "token"] {
                    if let Some(raw) = lfm.get(key).and_then(|v| v.as_str()).map(str::to_string)
                        && !raw.is_empty()
                    {
                        lfm.insert(key.to_string(), serde_json::Value::String(f(&raw)?));
                    }
                }
            }
            if let Some(lb) = scrobblers
                .get_mut("listenbrainz")
                .and_then(|v| v.as_object_mut())
                && let Some(raw) = lb.get("token").and_then(|v| v.as_str()).map(str::to_string)
                && !raw.is_empty()
            {
                lb.insert("token".to_string(), serde_json::Value::String(f(&raw)?));
            }
        }
        Ok(())
    }

    fn get_secret_field(&self, key: &str) -> Option<String> {
        match key {
            "options.proxy" => Some(self.options.proxy.clone()),
            "plugins.auth-proxy-adapter.proxy" => self
                .plugins
                .get("auth-proxy-adapter")
                .and_then(|v| v.get("proxy"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            "plugins.api-server.secret" => self
                .plugins
                .get("api-server")
                .and_then(|v| v.get("secret"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            "plugins.mcp-server.secret" => self
                .plugins
                .get("mcp-server")
                .and_then(|v| v.get("secret"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            "plugins.scrobbler.scrobblers.lastfm.secret"
            | "plugins.scrobbler.scrobblers.lastfm.sessionKey"
            | "plugins.scrobbler.scrobblers.lastfm.token" => {
                let field = key.rsplit('.').next()?;
                self.plugins
                    .get("scrobbler")
                    .and_then(|v| v.get("scrobblers"))
                    .and_then(|v| v.get("lastfm"))
                    .and_then(|v| v.get(field))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            }
            "plugins.scrobbler.scrobblers.listenbrainz.token" => self
                .plugins
                .get("scrobbler")
                .and_then(|v| v.get("scrobblers"))
                .and_then(|v| v.get("listenbrainz"))
                .and_then(|v| v.get("token"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            _ => None,
        }
    }

    fn set_secret_field(&mut self, key: &str, value: String) {
        let jval = serde_json::Value::String(value);
        match key {
            "options.proxy" => {
                if let serde_json::Value::String(s) = jval {
                    self.options.proxy = s;
                }
            }
            "plugins.auth-proxy-adapter.proxy" => {
                let entry = self
                    .plugins
                    .entry("auth-proxy-adapter".to_string())
                    .or_insert_with(|| serde_json::json!({}));
                if !entry.is_object() {
                    *entry = serde_json::json!({});
                }
                if let Some(obj) = entry.as_object_mut() {
                    obj.insert("proxy".to_string(), jval);
                }
            }
            "plugins.api-server.secret" => {
                let entry = self
                    .plugins
                    .entry("api-server".to_string())
                    .or_insert_with(|| serde_json::json!({}));
                if !entry.is_object() {
                    *entry = serde_json::json!({});
                }
                if let Some(obj) = entry.as_object_mut() {
                    obj.insert("secret".to_string(), jval);
                }
            }
            "plugins.mcp-server.secret" => {
                let entry = self
                    .plugins
                    .entry("mcp-server".to_string())
                    .or_insert_with(|| serde_json::json!({}));
                if !entry.is_object() {
                    *entry = serde_json::json!({});
                }
                if let Some(obj) = entry.as_object_mut() {
                    obj.insert("secret".to_string(), jval);
                }
            }
            "plugins.scrobbler.scrobblers.lastfm.secret"
            | "plugins.scrobbler.scrobblers.lastfm.sessionKey"
            | "plugins.scrobbler.scrobblers.lastfm.token" => {
                if let Some(field) = key.rsplit('.').next() {
                    let sc = self
                        .plugins
                        .entry("scrobbler".to_string())
                        .or_insert_with(|| serde_json::json!({}));
                    if !sc.is_object() {
                        *sc = serde_json::json!({});
                    }
                    if let Some(sc_obj) = sc.as_object_mut() {
                        let sgs = sc_obj
                            .entry("scrobblers".to_string())
                            .or_insert_with(|| serde_json::json!({}));
                        if !sgs.is_object() {
                            *sgs = serde_json::json!({});
                        }
                        if let Some(sgs_obj) = sgs.as_object_mut() {
                            let lfm = sgs_obj
                                .entry("lastfm".to_string())
                                .or_insert_with(|| serde_json::json!({}));
                            if !lfm.is_object() {
                                *lfm = serde_json::json!({});
                            }
                            if let Some(lfm_obj) = lfm.as_object_mut() {
                                lfm_obj.insert(field.to_string(), jval);
                            }
                        }
                    }
                }
            }
            "plugins.scrobbler.scrobblers.listenbrainz.token" => {
                let sc = self
                    .plugins
                    .entry("scrobbler".to_string())
                    .or_insert_with(|| serde_json::json!({}));
                if !sc.is_object() {
                    *sc = serde_json::json!({});
                }
                if let Some(sc_obj) = sc.as_object_mut() {
                    let sgs = sc_obj
                        .entry("scrobblers".to_string())
                        .or_insert_with(|| serde_json::json!({}));
                    if !sgs.is_object() {
                        *sgs = serde_json::json!({});
                    }
                    if let Some(sgs_obj) = sgs.as_object_mut() {
                        let lb = sgs_obj
                            .entry("listenbrainz".to_string())
                            .or_insert_with(|| serde_json::json!({}));
                        if !lb.is_object() {
                            *lb = serde_json::json!({});
                        }
                        if let Some(lb_obj) = lb.as_object_mut() {
                            lb_obj.insert("token".to_string(), jval);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Decrypts all `dpapi:` secret fields while recording any unreadable blobs so `save()` preserves them.
    /// Also reports whether any plaintext secrets exist on disk that should be migrated to DPAPI immediately.
    pub fn unprotect_secrets_preserving(&mut self) -> (HashMap<String, String>, bool) {
        const SECRET_FIELDS: &[&str] = &[
            "options.proxy",
            "plugins.auth-proxy-adapter.proxy",
            "plugins.api-server.secret",
            "plugins.mcp-server.secret",
            "plugins.scrobbler.scrobblers.lastfm.secret",
            "plugins.scrobbler.scrobblers.lastfm.sessionKey",
            "plugins.scrobbler.scrobblers.lastfm.token",
            "plugins.scrobbler.scrobblers.listenbrainz.token",
        ];
        let mut preserved = HashMap::new();
        let mut needs_migration = false;

        for &key in SECRET_FIELDS {
            let Some(raw) = self.get_secret_field(key) else {
                continue;
            };
            if raw.is_empty() {
                continue;
            }
            let is_proxy = key.ends_with(".proxy");
            if raw.starts_with("dpapi:") {
                match crate::security::try_unprotect_secret_at_rest(&raw) {
                    Ok(plain) => self.set_secret_field(key, plain),
                    Err(reason) => {
                        warn!(
                            "Could not decrypt '{}' ({}); preserving raw dpapi: blob on disk",
                            key, reason
                        );
                        preserved.insert(key.to_string(), raw);
                        self.set_secret_field(key, String::new());
                    }
                }
            } else if is_proxy {
                let (_, had_auth) = crate::security::redact_proxy_url(&raw);
                if had_auth {
                    needs_migration = true;
                }
            } else {
                needs_migration = true;
            }
        }
        (preserved, needs_migration)
    }

    /// Returns a clone with backend secrets redacted for injection into `window.__PEAR_BOOTSTRAP__`.
    pub fn sanitized_for_frontend(&self) -> Self {
        let mut copy = self.clone();
        let (clean_proxy, had_proxy_auth) = crate::security::redact_proxy_url(&copy.options.proxy);
        if had_proxy_auth {
            copy.options.proxy = clean_proxy;
            copy.plugins
                .entry("auth-proxy-adapter".to_string())
                .or_insert_with(|| serde_json::json!({}));
            if let Some(obj) = copy.plugins.get_mut("auth-proxy-adapter").and_then(|v| v.as_object_mut()) {
                obj.insert("hasGlobalProxyAuth".to_string(), serde_json::Value::Bool(true));
            }
        }
        if let Some(proxy_obj) = copy
            .plugins
            .get_mut("auth-proxy-adapter")
            .and_then(|v| v.as_object_mut())
            && let Some(raw) = proxy_obj.get("proxy").and_then(|v| v.as_str()).map(str::to_string)
        {
            let (clean, had_auth) = crate::security::redact_proxy_url(&raw);
            if had_auth {
                proxy_obj.insert("proxy".to_string(), serde_json::Value::String(clean));
                proxy_obj.insert("hasProxyAuth".to_string(), serde_json::Value::Bool(true));
            }
        }
        if let Some(api_obj) = copy.plugins.get_mut("api-server").and_then(|v| v.as_object_mut()) {
            let has_secret = api_obj
                .get("secret")
                .and_then(|v| v.as_str())
                .is_some_and(|s| !s.trim().is_empty());
            api_obj.insert("hasSecret".to_string(), serde_json::Value::Bool(has_secret));
            api_obj.remove("secret");
        }
        if let Some(mcp_obj) = copy.plugins.get_mut("mcp-server").and_then(|v| v.as_object_mut()) {
            let has_secret = mcp_obj
                .get("secret")
                .and_then(|v| v.as_str())
                .is_some_and(|s| !s.trim().is_empty());
            mcp_obj.insert("hasSecret".to_string(), serde_json::Value::Bool(has_secret));
            mcp_obj.remove("secret");
        }
        if let Some(scrob_obj) = copy.plugins.get_mut("scrobbler").and_then(|v| v.as_object_mut())
            && let Some(scrobblers) = scrob_obj.get_mut("scrobblers").and_then(|v| v.as_object_mut())
        {
            if let Some(lfm) = scrobblers.get_mut("lastfm").and_then(|v| v.as_object_mut()) {
                for (field, flag) in [
                    ("secret", "hasSecret"),
                    ("sessionKey", "hasSessionKey"),
                    ("token", "hasToken"),
                ] {
                    if let Some(val) = lfm.get(field).and_then(|v| v.as_str()) {
                        let non_empty = !val.trim().is_empty();
                        lfm.insert(flag.to_string(), serde_json::Value::Bool(non_empty));
                        lfm.insert(field.to_string(), serde_json::Value::String(String::new()));
                    }
                }
            }
            if let Some(lb) = scrobblers.get_mut("listenbrainz").and_then(|v| v.as_object_mut())
                && let Some(val) = lb.get("token").and_then(|v| v.as_str())
            {
                let non_empty = !val.trim().is_empty();
                lb.insert("hasToken".to_string(), serde_json::Value::Bool(non_empty));
                lb.insert("token".to_string(), serde_json::Value::String(String::new()));
            }
        }
        copy
    }
}

pub fn normalize_ytm_url(raw: &str) -> String {
    let trimmed = raw.trim();
    const SCHEME: &str = "youtubemusic://";
    if trimmed.get(..SCHEME.len()).is_some_and(|s| s.eq_ignore_ascii_case(SCHEME)) {
        let path = trimmed[SCHEME.len()..].trim_start_matches('/');
        if path.is_empty() {
            return DEFAULT_YTM_URL.to_string();
        }
        let lower = path.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            return path.to_string();
        }
        return format!("{DEFAULT_YTM_URL}/{path}");
    }
    trimmed.to_string()
}

fn json_get_path<'a>(root: &'a serde_json::Value, path: &[String]) -> Option<&'a serde_json::Value> {
    let mut cur = root;
    for key in path {
        cur = cur.as_object()?.get(key)?;
    }
    Some(cur)
}

fn json_set_path(root: &mut serde_json::Value, path: &[String], value: serde_json::Value) {
    if path.is_empty() {
        *root = value;
        return;
    }
    let mut cur = root;
    for key in &path[..path.len() - 1] {
        if !cur.is_object() {
            *cur = serde_json::json!({});
        }
        let Some(map) = cur.as_object_mut() else {
            return;
        };
        cur = map
            .entry(key.clone())
            .or_insert_with(|| serde_json::json!({}));
    }
    if !cur.is_object() {
        *cur = serde_json::json!({});
    }
    if let Some(map) = cur.as_object_mut() {
        map.insert(path[path.len() - 1].clone(), value);
    }
}

fn salvage_plugin_config<T: DeserializeOwned>(root: &mut serde_json::Value, patch: &serde_json::Value) {
    salvage_plugin_config_at::<T>(root, &mut Vec::new(), patch);
}

fn salvage_plugin_config_at<T: DeserializeOwned>(
    root: &mut serde_json::Value,
    path: &mut Vec<String>,
    patch: &serde_json::Value,
) {
    if let Some(obj) = patch.as_object() {
        let mut trial = root.clone();
        if path.is_empty() {
            merge_json(&mut trial, patch);
        } else if let Some(existing) = json_get_path(&trial, path).cloned() {
            let mut merged = existing;
            merge_json(&mut merged, patch);
            json_set_path(&mut trial, path, merged);
        } else {
            json_set_path(&mut trial, path, patch.clone());
        }
        if serde_json::from_value::<T>(trial.clone()).is_ok() {
            *root = trial;
            return;
        }
        for (k, v) in obj {
            if v.is_null() {
                continue;
            }
            path.push(k.clone());
            salvage_plugin_config_at::<T>(root, path, v);
            path.pop();
        }
        return;
    }
    let mut trial = root.clone();
    json_set_path(&mut trial, path, patch.clone());
    if serde_json::from_value::<T>(trial.clone()).is_ok() {
        *root = trial;
    }
}

pub fn merge_json(target: &mut serde_json::Value, patch: &serde_json::Value) {
    match (target, patch) {
        (serde_json::Value::Object(target_map), serde_json::Value::Object(patch_map)) => {
            for (k, v) in patch_map {
                if v.is_null() {
                    target_map.remove(k);
                    continue;
                }
                match target_map.get_mut(k) {
                    Some(existing) if existing.is_object() && v.is_object() => {
                        merge_json(existing, v);
                    }
                    _ => {
                        target_map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (target_slot, patch_val) => {
            *target_slot = patch_val.clone();
        }
    }
}

#[derive(Debug, Clone)]
pub struct ThemeCss {
    pub path: String,
    pub css: String,
}

/// Thread-safe persistent config store backed by atomic JSON writes.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    config_dir: PathBuf,
    config_path: PathBuf,
    inner: Arc<RwLock<AppConfig>>,
    version: Arc<AtomicU64>,
    save_lock: Arc<Mutex<()>>,
    read_only_fallback: Arc<std::sync::atomic::AtomicBool>,
    preserved_dpapi_blobs: Arc<Mutex<HashMap<String, String>>>,
}

impl ConfigStore {
    pub fn project_dirs_config_dir() -> PathBuf {
        ProjectDirs::from("com.github.yaprivetik", "RipePear", "RipePear")
            .map(|d| d.config_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".ripepear"))
    }

    pub fn default_config_dir() -> PathBuf {
        for var in ["RIPEPEAR_CONFIG_DIR", "PEAR_CONFIG_DIR"] {
            if let Some(env_os) = std::env::var_os(var) {
                let env_str = env_os.to_string_lossy();
                let trimmed = env_str.trim();
                let unquoted = trimmed
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .map(str::trim)
                    .unwrap_or(trimmed);
                if !unquoted.is_empty() {
                    return PathBuf::from(unquoted);
                }
            }
        }
        Self::project_dirs_config_dir()
    }

    pub fn legacy_pear_config_dir() -> Option<PathBuf> {
        ProjectDirs::from("com.github.pear-devs", "pear-devs", "pear-desktop-rs")
            .map(|d| d.config_dir().to_path_buf())
    }

    fn copy_dir_best_effort(src: &Path, dst: &Path) {
        let Ok(entries) = fs::read_dir(src) else {
            return;
        };
        let _ = fs::create_dir_all(dst);
        for entry in entries.flatten() {
            let src_path = entry.path();
            let dst_path = dst.join(entry.file_name());
            if let Ok(meta) = entry.metadata() {
                if meta.is_dir() {
                    Self::copy_dir_best_effort(&src_path, &dst_path);
                } else if meta.is_file() && !dst_path.exists() {
                    let _ = fs::copy(&src_path, &dst_path);
                }
            }
        }
    }

    /// Performs a one-time best-effort copy from legacy `pear-desktop-rs` config storage.
    pub fn migrate_legacy_config_dir(legacy_dir: &Path, target_dir: &Path) {
        if legacy_dir == target_dir {
            return;
        }
        let target_cfg = target_dir.join("config.json");
        let legacy_cfg = legacy_dir.join("config.json");
        if target_cfg.exists() || !legacy_cfg.exists() {
            return;
        }
        if fs::create_dir_all(target_dir).is_err() {
            return;
        }
        let _ = fs::copy(&legacy_cfg, &target_cfg);
        let legacy_history = legacy_dir.join("history.json");
        let target_history = target_dir.join("history.json");
        if legacy_history.exists() && !target_history.exists() {
            let _ = fs::copy(&legacy_history, &target_history);
        }
        let legacy_wv = legacy_dir.join("webview");
        let target_wv = target_dir.join("webview");
        if legacy_wv.is_dir() && !target_wv.exists() {
            Self::copy_dir_best_effort(&legacy_wv, &target_wv);
        }
    }

    pub fn load_default() -> Self {
        let target = Self::default_config_dir();
        let has_override = std::env::var_os("RIPEPEAR_CONFIG_DIR").is_some_and(|v| !v.is_empty())
            || std::env::var_os("PEAR_CONFIG_DIR").is_some_and(|v| !v.is_empty());
        if !has_override
            && let Some(legacy) = Self::legacy_pear_config_dir()
        {
            Self::migrate_legacy_config_dir(&legacy, &target);
        }
        Self::load_from_dir(target)
    }

    pub fn load_from_dir(dir: impl AsRef<Path>) -> Self {
        let config_dir = dir.as_ref().to_path_buf();
        if let Err(e) = fs::create_dir_all(&config_dir) {
            warn!("Failed to create config directory {:?}: {}", config_dir, e);
        }
        let config_path = config_dir.join("config.json");
        let mut read_only_fallback = false;
        let mut is_missing = false;
        let mut last_read_err = None;
        let mut raw_opt = None;
        for attempt in 0..3 {
            match fs::read_to_string(&config_path) {
                Ok(raw) => {
                    raw_opt = Some(raw);
                    last_read_err = None;
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    is_missing = true;
                    last_read_err = None;
                    break;
                }
                Err(e) => {
                    last_read_err = Some(e);
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(25));
                    }
                }
            }
        }
        let mut parsed = match raw_opt {
            Some(raw) => {
                let clean = raw.trim_start_matches('\u{FEFF}');
                match serde_json::from_str::<AppConfig>(clean) {
                    Ok(cfg) => cfg,
                    Err(e) => {
                        warn!("Corrupt config.json at {:?}, using defaults: {}", config_path, e);
                        let corrupt_path = config_dir.join("config.json.corrupt");
                        if corrupt_path.exists() {
                            let ts = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_secs())
                                .unwrap_or(0);
                            let mut rotated = config_dir.join(format!(
                                "config.json.corrupt.{ts}.{}",
                                std::process::id()
                            ));
                            let mut seq = 1u32;
                            while rotated.exists() {
                                rotated = config_dir.join(format!(
                                    "config.json.corrupt.{ts}.{}.{seq}",
                                    std::process::id()
                                ));
                                seq += 1;
                            }
                            let _ = fs::rename(&corrupt_path, &rotated);
                        }
                        if let Err(backup_err) = fs::rename(&config_path, &corrupt_path)
                            .or_else(|_| fs::copy(&config_path, &corrupt_path).map(|_| ()))
                        {
                            warn!(
                                "Failed to back up corrupt config.json ({}); enabling read-only fallback",
                                backup_err
                            );
                            read_only_fallback = true;
                        }
                        AppConfig::default()
                    }
                }
            }
            None if is_missing => AppConfig::default(),
            None => {
                if let Some(e) = last_read_err {
                    warn!(
                        "Failed to read config.json at {:?} ({}); using in-memory defaults without overwriting",
                        config_path, e
                    );
                }
                read_only_fallback = true;
                AppConfig::default()
            }
        };
        let (preserved_blobs, needs_secret_migration) = parsed.unprotect_secrets_preserving();
        parsed.ensure_default_plugins();
        let store = Self {
            config_dir,
            config_path,
            inner: Arc::new(RwLock::new(parsed)),
            version: Arc::new(AtomicU64::new(0)),
            save_lock: Arc::new(Mutex::new(())),
            read_only_fallback: Arc::new(std::sync::atomic::AtomicBool::new(read_only_fallback)),
            preserved_dpapi_blobs: Arc::new(Mutex::new(preserved_blobs)),
        };
        if (is_missing && !store.config_path.exists())
            || (needs_secret_migration && !read_only_fallback)
        {
            let _ = store.save();
        }
        store
    }

    pub fn clear_preserved_dpapi_blob(&self, field_key: &str) {
        self.preserved_dpapi_blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(field_key);
    }

    pub fn has_preserved_dpapi_blob(&self, field_key: &str) -> bool {
        self.preserved_dpapi_blobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(field_key)
    }

    pub fn load_default_readonly() -> Self {
        Self::load_readonly_from_dir(&Self::default_config_dir())
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn webview_data_dir(&self) -> PathBuf {
        self.config_dir.join("webview")
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub fn read_with<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&AppConfig) -> R,
    {
        let guard = self.inner.read().unwrap_or_else(|e| {
            warn!("config RwLock poisoned on read; recovering inner state");
            e.into_inner()
        });
        f(&guard)
    }

    pub fn is_plugin_enabled(&self, plugin_id: &str) -> bool {
        self.read_with(|c| c.is_plugin_enabled(plugin_id))
    }

    pub fn plugin_config<T>(&self, plugin_id: &str) -> T
    where
        T: Default + Serialize + DeserializeOwned,
    {
        self.read_with(|c| c.plugin_config(plugin_id))
    }

    pub fn get(&self) -> AppConfig {
        self.read_with(Clone::clone)
    }

    /// Loads config strictly read-only without creating directories or writing defaults on NotFound.
    pub fn load_readonly_from_dir(dir: &Path) -> Self {
        let config_dir = dir.to_path_buf();
        let config_path = config_dir.join("config.json");
        let mut parsed = fs::read_to_string(&config_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<AppConfig>(raw.trim_start_matches('\u{FEFF}')).ok())
            .unwrap_or_default();
        let (preserved_blobs, _) = parsed.unprotect_secrets_preserving();
        Self {
            config_dir,
            config_path,
            inner: Arc::new(RwLock::new(parsed)),
            save_lock: Arc::new(Mutex::new(())),
            version: Arc::new(AtomicU64::new(0)),
            read_only_fallback: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            preserved_dpapi_blobs: Arc::new(Mutex::new(preserved_blobs)),
        }
    }

    pub fn update<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&mut AppConfig) -> R,
    {
        self.update_if(|cfg| (true, f(cfg)))
    }

    /// Runs `f` under the write lock and only bumps version / saves `config.json` when the returned flag is `true`.
    pub fn update_if<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&mut AppConfig) -> (bool, R),
    {
        let (dirty, result) = {
            let mut guard = self.inner.write().unwrap_or_else(|e| {
                warn!("config RwLock poisoned on write; recovering inner state");
                e.into_inner()
            });
            let (dirty, out) = f(&mut guard);
            if dirty {
                self.version.fetch_add(1, Ordering::Release);
            }
            (dirty, out)
        };
        if dirty && let Err(e) = self.save() {
            warn!("Failed to persist config.json: {}", e);
        }
        result
    }

    pub fn save(&self) -> std::io::Result<()> {
        if self.read_only_fallback.load(Ordering::Acquire) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "config.json unreadable at startup; refusing to overwrite with defaults",
            ));
        }
        let _save_guard = self.save_lock.lock().unwrap_or_else(|e| {
            warn!("config save Mutex poisoned; recovering inner guard");
            e.into_inner()
        });
        let mut snapshot = self.get();
        snapshot
            .transform_secret_fields(crate::security::try_protect_secret_at_rest, true)
            .map_err(|e| std::io::Error::other(format!("refusing to persist plaintext secrets: {e}")))?;
        {
            let mut preserved = self
                .preserved_dpapi_blobs
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut resolved_keys = Vec::new();
            for (field_key, blob) in preserved.iter() {
                match snapshot.get_secret_field(field_key) {
                    Some(cur) if !cur.is_empty() => resolved_keys.push(field_key.clone()),
                    _ => snapshot.set_secret_field(field_key, blob.clone()),
                }
            }
            for k in resolved_keys {
                preserved.remove(&k);
            }
        }
        let json = serde_json::to_string_pretty(&snapshot)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        crate::security::write_bytes_atomic(&self.config_path, json.as_bytes(), "config.json")
            .inspect(|()| {
                debug!("Saved config to {:?}", self.config_path);
            })
    }

    /// Reads valid `.css` theme files referenced in `options.themes` (regular files <= 2 MiB).
    pub fn load_theme_css(&self) -> Vec<ThemeCss> {
        const MAX_THEME_BYTES: u64 = 2 * 1024 * 1024;
        let cfg = self.get();
        let mut out = Vec::new();
        for theme_path in cfg.options.themes {
            if let Some(builtin_id) = theme_path.strip_prefix("builtin:") {
                if let Some(bt) = crate::themes::find_builtin(builtin_id) {
                    out.push(ThemeCss {
                        path: theme_path,
                        css: bt.css.to_string(),
                    });
                } else {
                    warn!("Rejected unknown builtin theme: {}", theme_path);
                }
                continue;
            }
            if crate::security::is_unc_or_traversal_path(&theme_path) {
                warn!("Rejected unsafe theme path: {}", theme_path);
                continue;
            }
            let path = Path::new(&theme_path);
            let is_css = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("css"));
            if !is_css {
                warn!("Rejected non-CSS theme path: {}", theme_path);
                continue;
            }
            match fs::metadata(path) {
                Ok(meta) if meta.is_file() && meta.len() <= MAX_THEME_BYTES => {}
                Ok(meta) => {
                    warn!(
                        "Rejected theme CSS {} (is_file={}, bytes={})",
                        theme_path,
                        meta.is_file(),
                        meta.len()
                    );
                    continue;
                }
                Err(e) => {
                    warn!("Failed to stat theme CSS {}: {}", theme_path, e);
                    continue;
                }
            }
            match fs::read_to_string(path) {
                Ok(css) => out.push(ThemeCss {
                    path: theme_path,
                    css: css.trim_start_matches('\u{FEFF}').to_string(),
                }),
                Err(e) => warn!("Failed to read theme CSS {}: {}", theme_path, e),
            }
        }
        out
    }

    /// Applies a single allowlisted option key/value update from the UI.
    pub fn set_option_value(&self, key: &str, value: &serde_json::Value) -> bool {
        const ALLOWED_UI_OPTION_KEYS: &[&str] = &[
            "alwaysOnTop",
            "appVisible",
            "autoUpdates",
            "tray",
            "trayClickPlayPause",
            "startAtLogin",
            "resumeOnStart",
            "removeUpgradeButton",
            "swapLikeButtonsOrder",
            "hideMenu",
            "language",
            "likeButtons",
            "startingPage",
            "proxy",
            "overrideUserAgent",
            "customWindowTitle",
            "disableHardwareAcceleration",
        ];
        if !ALLOWED_UI_OPTION_KEYS.contains(&key) {
            warn!("Rejected non-allowlisted option update key: {}", key);
            return false;
        }
        self.update_if(|cfg| {
            let Ok(mut opts_val) = serde_json::to_value(&cfg.options) else {
                return (false, false);
            };
            let Some(obj) = opts_val.as_object_mut() else {
                return (false, false);
            };
            obj.insert(key.to_string(), value.clone());
            match serde_json::from_value::<AppOptions>(opts_val) {
                Ok(updated) => {
                    cfg.options = updated;
                    (true, true)
                }
                Err(e) => {
                    warn!("Invalid app option {}={}: {}", key, value, e);
                    (false, false)
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn default_config_matches_pear_desktop_schema() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.window_size.width, 1100);
        assert_eq!(cfg.window_size.height, 550);
        assert_eq!(cfg.url, "https://music.youtube.com");
        assert!(cfg.options.resume_on_start);
        assert!(cfg.options.app_visible);
        assert!(!cfg.options.tray);
    }

    #[test]
    fn atomic_save_and_reload_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        store.update(|c| {
            c.options.always_on_top = true;
            c.options.like_buttons = "force".to_string();
            c.set_plugin_enabled("discord", true);
            c.merge_plugin_patch("api-server", &serde_json::json!({ "enabled": true, "port": 26539 }));
        });

        let reloaded = ConfigStore::load_from_dir(tmp.path()).get();
        assert!(reloaded.options.always_on_top);
        assert_eq!(reloaded.options.like_buttons, "force");
        assert!(reloaded.is_plugin_enabled("discord"));
        assert!(reloaded.is_plugin_enabled("api-server"));
        assert_eq!(reloaded.plugins["api-server"]["port"], 26539);
    }

    #[test]
    fn default_enabled_plugins_seeded_and_user_disable_preserved() {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        let cfg = store.get();
        assert!(cfg.is_plugin_enabled("do-not-track"));
        assert!(cfg.is_plugin_enabled("in-app-menu"));
        assert!(cfg.is_plugin_enabled("navigation"));
        assert!(cfg.is_plugin_enabled("shortcuts"));
        assert!(cfg.is_plugin_enabled("taskbar-mediacontrol"));

        store.update(|c| c.set_plugin_enabled("do-not-track", false));
        let reloaded = ConfigStore::load_from_dir(tmp.path()).get();
        assert!(!reloaded.is_plugin_enabled("do-not-track"));
    }

    #[test]
    fn handles_utf8_bom_in_config_json() {
        let tmp = TempDir::new().unwrap();
        let with_bom = "\u{FEFF}{\"url\":\"https://music.youtube.com/explore\",\"options\":{\"alwaysOnTop\":true}}";
        fs::write(tmp.path().join("config.json"), with_bom).unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        assert_eq!(store.get().url, "https://music.youtube.com/explore");
        assert!(store.get().options.always_on_top);
    }

    #[test]
    fn corrupt_config_falls_back_gracefully() {
        let tmp = TempDir::new().unwrap();
        fs::write(tmp.path().join("config.json"), "{not valid json!!!").unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        assert_eq!(store.get().url, DEFAULT_YTM_URL);
    }

    #[test]
    fn startup_url_resolution_priority() {
        let mut cfg = AppConfig {
            url: "https://music.youtube.com/watch?v=abc".to_string(),
            ..Default::default()
        };
        assert_eq!(cfg.effective_startup_url(None), "https://music.youtube.com/watch?v=abc");

        cfg.options.starting_page = "library".to_string();
        assert_eq!(cfg.effective_startup_url(None), "https://music.youtube.com/library");

        assert_eq!(
            cfg.effective_startup_url(Some("youtubemusic://watch?v=xyz")),
            "https://music.youtube.com/watch?v=xyz"
        );

        cfg.options.starting_page = "https://evil.example/phish".to_string();
        assert_eq!(cfg.effective_startup_url(None), "https://music.youtube.com/watch?v=abc");

        cfg.options.starting_page = "HTTPS://music.youtube.com/library".to_string();
        assert_eq!(
            cfg.effective_startup_url(None),
            "https://music.youtube.com/library"
        );
    }

    #[test]
    fn plugin_config_keeps_enabled_when_one_field_has_wrong_type() {
        let mut cfg = AppConfig::default();
        cfg.plugins.insert(
            "api-server".to_string(),
            serde_json::json!({ "enabled": true, "port": "26538" }),
        );
        let api: crate::plugins::api_server::ApiServerConfig = cfg.plugin_config("api-server");
        assert!(api.enabled);
        assert!(cfg.is_plugin_enabled("api-server"));
    }

    #[test]
    fn plugin_config_salvages_nested_scrobbler_fields() {
        let mut cfg = AppConfig::default();
        cfg.plugins.insert(
            "scrobbler".to_string(),
            serde_json::json!({
                "enabled": true,
                "scrobblers": {
                    "lastfm": { "enabled": "yes" },
                    "listenbrainz": { "enabled": true, "token": "lb-token" }
                }
            }),
        );
        let scrob: crate::plugins::scrobbler::ScrobblerConfig = cfg.plugin_config("scrobbler");
        assert!(scrob.enabled);
        assert!(scrob.scrobblers.listenbrainz.enabled);
        assert_eq!(
            scrob.scrobblers.listenbrainz.token.as_deref(),
            Some("lb-token")
        );
    }

    #[test]
    fn project_dirs_config_dir_is_independent_of_empty_check() {
        let dirs = ConfigStore::project_dirs_config_dir();
        assert!(!dirs.as_os_str().is_empty());
    }

    #[test]
    fn set_option_value_rejects_themes_and_unknown_keys() {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        assert!(!store.set_option_value("themes", &serde_json::json!(["C:\\Windows\\win.ini"])));
        assert!(!store.set_option_value("unknownKey", &serde_json::json!(true)));
        assert!(store.get().options.themes.is_empty());
        assert!(store.set_option_value("alwaysOnTop", &serde_json::json!(true)));
        assert!(store.get().options.always_on_top);
    }

    #[test]
    fn load_theme_css_rejects_non_css_and_oversized_files() {
        let tmp = TempDir::new().unwrap();
        let non_css = tmp.path().join("id_rsa");
        let big_css = tmp.path().join("big.css");
        let ok_css = tmp.path().join("ok.css");
        fs::write(&non_css, "SECRET KEY").unwrap();
        fs::write(&big_css, vec![b'a'; 2 * 1024 * 1024 + 16]).unwrap();
        fs::write(&ok_css, "body { color: red; }").unwrap();

        let store = ConfigStore::load_from_dir(tmp.path());
        store.update(|c| {
            c.options.themes = vec![
                non_css.to_string_lossy().into_owned(),
                big_css.to_string_lossy().into_owned(),
                ok_css.to_string_lossy().into_owned(),
            ];
        });
        let loaded = store.load_theme_css();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].css, "body { color: red; }");
    }

    #[test]
    fn builtin_theme_persists_across_reload_without_defaulting_to_daylight() {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        store.update(|c| {
            c.options.themes = vec!["builtin:vinyl-amber".to_string()];
        });
        let reloaded = ConfigStore::load_from_dir(tmp.path());
        assert_eq!(
            reloaded.get().options.themes,
            vec!["builtin:vinyl-amber".to_string()]
        );
        let loaded = reloaded.load_theme_css();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].path, "builtin:vinyl-amber");
        assert!(loaded[0].css.contains("Warm Vinyl"));
        assert!(!loaded[0].css.contains("Daylight Paper"));
    }

    #[test]
    fn concurrent_updates_preserve_valid_config_json() {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let st = store.clone();
                std::thread::spawn(move || {
                    for j in 0..10 {
                        st.update(|c| {
                            c.window_size.width = 900 + i * 10 + j;
                        });
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let raw = fs::read_to_string(store.config_path()).unwrap();
        let parsed: AppConfig = serde_json::from_str(&raw).unwrap();
        assert!(parsed.window_size.width >= 900);
    }

    #[test]
    fn sanitized_for_frontend_strips_backend_secrets() {
        let mut cfg = AppConfig::default();
        cfg.merge_plugin_patch("api-server", &serde_json::json!({ "enabled": true, "secret": "super-secret" }));
        cfg.merge_plugin_patch("mcp-server", &serde_json::json!({ "enabled": true, "secret": "super-mcp-secret" }));
        cfg.merge_plugin_patch("scrobbler", &serde_json::json!({
            "scrobblers": {
                "lastfm": { "secret": "lfm-secret", "sessionKey": "lfm-sk", "token": "lfm-tok" },
                "listenbrainz": { "token": "lb-secret-tok" }
            }
        }));
        let san = cfg.sanitized_for_frontend();
        assert!(san.plugins["api-server"].get("secret").is_none());
        assert!(san.plugins["mcp-server"].get("secret").is_none());
        assert_eq!(san.plugins["mcp-server"]["hasSecret"], true);
        assert_eq!(san.plugins["scrobbler"]["scrobblers"]["lastfm"]["secret"], "");
        assert_eq!(san.plugins["scrobbler"]["scrobblers"]["lastfm"]["hasSecret"], true);
        assert_eq!(san.plugins["scrobbler"]["scrobblers"]["lastfm"]["sessionKey"], "");
        assert_eq!(san.plugins["scrobbler"]["scrobblers"]["listenbrainz"]["token"], "");
        assert_eq!(san.plugins["scrobbler"]["scrobblers"]["listenbrainz"]["hasToken"], true);
    }

    #[test]
    fn migrates_legacy_config_and_history_when_target_empty() {
        let legacy = TempDir::new().unwrap();
        let target = TempDir::new().unwrap();
        fs::write(legacy.path().join("config.json"), r#"{"url":"https://music.youtube.com/library"}"#).unwrap();
        fs::write(legacy.path().join("history.json"), r#"[{"title":"A"}]"#).unwrap();
        let wv_sub = legacy.path().join("webview").join("Default");
        fs::create_dir_all(&wv_sub).unwrap();
        fs::write(wv_sub.join("Cookies"), b"cookie-bytes").unwrap();

        ConfigStore::migrate_legacy_config_dir(legacy.path(), target.path());

        assert!(target.path().join("config.json").exists());
        assert!(target.path().join("history.json").exists());
        assert_eq!(
            fs::read(target.path().join("webview").join("Default").join("Cookies")).unwrap(),
            b"cookie-bytes"
        );
        let cfg_raw = fs::read_to_string(target.path().join("config.json")).unwrap();
        assert!(cfg_raw.contains("/library"));

        // Existing target config must never be overwritten
        fs::write(target.path().join("config.json"), r#"{"url":"https://music.youtube.com/explore"}"#).unwrap();
        ConfigStore::migrate_legacy_config_dir(legacy.path(), target.path());
        let kept = fs::read_to_string(target.path().join("config.json")).unwrap();
        assert!(kept.contains("/explore"));
    }

    #[test]
    fn read_with_and_version_track_updates_without_full_clone() {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        let v0 = store.version();
        assert!(!store.is_plugin_enabled("local-history"));

        store.update(|c| {
            c.merge_plugin_patch("local-history", &serde_json::json!({ "enabled": true, "maxEntries": 500 }));
        });
        assert!(store.version() > v0);
        assert!(store.is_plugin_enabled("local-history"));
        let hist: crate::plugins::local_history::LocalHistoryConfig =
            store.plugin_config("local-history");
        assert!(hist.enabled);
        assert_eq!(hist.max_entries, 500);
        let url_len = store.read_with(|c| c.url.len());
        assert_eq!(url_len, store.get().url.len());
    }

    #[test]
    fn dpapi_encrypts_secrets_on_disk_and_roundtrips() {
        let tmp = TempDir::new().unwrap();
        let store = ConfigStore::load_from_dir(tmp.path());
        store.update(|c| {
            c.options.proxy = "http://user:pw123@127.0.0.1:8080".into();
            c.merge_plugin_patch("api-server", &serde_json::json!({ "secret": "api-secret-xyz" }));
            c.merge_plugin_patch("mcp-server", &serde_json::json!({ "secret": "mcp-secret-abc" }));
            c.merge_plugin_patch(
                "scrobbler",
                &serde_json::json!({
                    "scrobblers": {
                        "lastfm": { "secret": "lfm-sec-1", "sessionKey": "lfm-sk-2" },
                        "listenbrainz": { "token": "lb-tok-3" }
                    }
                }),
            );
        });

        let raw = fs::read_to_string(store.config_path()).unwrap();
        #[cfg(windows)]
        {
            for leak in ["pw123", "api-secret-xyz", "mcp-secret-abc", "lfm-sec-1", "lfm-sk-2", "lb-tok-3"] {
                assert!(!raw.contains(leak), "plaintext secret '{leak}' leaked to config.json on disk");
            }
            assert!(raw.contains("dpapi:"));
        }

        let reloaded = ConfigStore::load_from_dir(tmp.path()).get();
        assert_eq!(reloaded.options.proxy, "http://user:pw123@127.0.0.1:8080");
        assert_eq!(reloaded.plugins["api-server"]["secret"], "api-secret-xyz");
        assert_eq!(reloaded.plugins["mcp-server"]["secret"], "mcp-secret-abc");
        assert_eq!(reloaded.plugins["scrobbler"]["scrobblers"]["lastfm"]["secret"], "lfm-sec-1");
        assert_eq!(reloaded.plugins["scrobbler"]["scrobblers"]["lastfm"]["sessionKey"], "lfm-sk-2");
        assert_eq!(reloaded.plugins["scrobbler"]["scrobblers"]["listenbrainz"]["token"], "lb-tok-3");
    }
}
