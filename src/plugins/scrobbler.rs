use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

use crate::song_info::{MediaType, SongInfo};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct LastFmConfig {
    pub enabled: bool,
    pub token: Option<String>,
    pub session_key: Option<String>,
    pub api_root: String,
    pub api_key: String,
    pub secret: String,
}

impl Default for LastFmConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            token: None,
            session_key: None,
            api_root: "https://ws.audioscrobbler.com/2.0/".to_string(),
            api_key: std::env::var("LASTFM_API_KEY").unwrap_or_default(),
            secret: std::env::var("LASTFM_API_SECRET").unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ListenBrainzConfig {
    pub enabled: bool,
    pub token: Option<String>,
    pub api_root: String,
}

impl Default for ListenBrainzConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            token: None,
            api_root: "https://api.listenbrainz.org/1/submit-listens".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ScrobblersGroup {
    pub lastfm: LastFmConfig,
    pub listenbrainz: ListenBrainzConfig,
}

pub const ALLOWED_LASTFM_HOSTS: &[&str] = &["ws.audioscrobbler.com", "libre.fm", "turtle.libre.fm"];
pub const ALLOWED_LISTENBRAINZ_HOSTS: &[&str] = &["api.listenbrainz.org"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ScrobblerConfig {
    pub enabled: bool,
    pub scrobble_other_media: bool,
    pub scrobble_percentage: u8,
    pub scrobblers: ScrobblersGroup,
}

impl Default for ScrobblerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            scrobble_other_media: false,
            scrobble_percentage: 50,
            scrobblers: ScrobblersGroup::default(),
        }
    }
}

/// Computes Last.fm `api_sig`: MD5(sorted_k1v1k2v2... + secret).
pub fn lastfm_api_sig(params: &BTreeMap<String, String>, secret: &str) -> String {
    let mut raw = String::new();
    for (k, v) in params {
        if k == "format" || k == "callback" {
            continue;
        }
        raw.push_str(k);
        raw.push_str(v);
    }
    raw.push_str(secret);
    format!("{:x}", md5::compute(raw.as_bytes()))
}

pub fn should_scrobble_media(song: &SongInfo, cfg: &ScrobblerConfig) -> bool {
    if !song.is_valid()
        || song.title.trim().is_empty()
        || song.artist.trim().is_empty()
        || !song.song_duration.is_finite()
        || song.song_duration < 30.0
    {
        return false;
    }
    if cfg.scrobble_other_media {
        return true;
    }
    matches!(
        song.media_type,
        MediaType::Audio | MediaType::OriginalMusicVideo
    )
}

pub fn scrobble_threshold_seconds(song_duration: f64, percentage: u8) -> f64 {
    let pct = (percentage.clamp(10, 100) as f64) / 100.0;
    (song_duration * pct).min(240.0)
}

const MAX_SCROBBLE_ATTEMPTS: u8 = 5;

fn scrobble_retry_delay(attempts: u8) -> Duration {
    let shift = u32::from(attempts.min(4));
    Duration::from_secs((2u64 << shift).min(30))
}

fn nonempty_secret(value: &Option<String>) -> bool {
    value.as_ref().is_some_and(|s| !s.trim().is_empty())
}

pub fn lastfm_ready(cfg: &ScrobblerConfig) -> bool {
    cfg.scrobblers.lastfm.enabled && nonempty_secret(&cfg.scrobblers.lastfm.session_key)
}

pub fn listenbrainz_ready(cfg: &ScrobblerConfig) -> bool {
    cfg.scrobblers.listenbrainz.enabled && nonempty_secret(&cfg.scrobblers.listenbrainz.token)
}

pub fn has_scrobble_target(cfg: &ScrobblerConfig) -> bool {
    lastfm_ready(cfg) || listenbrainz_ready(cfg)
}

#[derive(Debug, Clone, Default)]
pub struct ScrobbleSendReport {
    pub lastfm: Option<(bool, String)>,
    pub listenbrainz: Option<(bool, String)>,
}

impl ScrobbleSendReport {
    pub fn attempted(&self) -> bool {
        self.lastfm.is_some() || self.listenbrainz.is_some()
    }

    pub fn all_ok(&self) -> bool {
        self.attempted()
            && self.lastfm.as_ref().is_none_or(|(ok, _)| *ok)
            && self.listenbrainz.as_ref().is_none_or(|(ok, _)| *ok)
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some((_, msg)) = &self.lastfm {
            parts.push(msg.as_str());
        }
        if let Some((_, msg)) = &self.listenbrainz {
            parts.push(msg.as_str());
        }
        parts.join(" | ")
    }
}

/// Tracks scrobble progress so each track is scrobbled at most once per play.
#[derive(Debug, Default)]
pub struct ScrobbleTracker {
    current_key: Option<(String, String, String)>,
    now_playing_sent: bool,
    scrobbled: bool,
    now_playing_in_flight: bool,
    scrobble_in_flight: bool,
    lastfm_scrobbled: bool,
    listenbrainz_scrobbled: bool,
    now_playing_attempts: u8,
    scrobble_attempts: u8,
    now_playing_retry_at: Option<Instant>,
    scrobble_retry_at: Option<Instant>,
    play_gen: u64,
    accumulated_play_secs: f64,
    last_position: Option<f64>,
}

impl ScrobbleTracker {
    pub fn on_track_changed(&mut self, video_id: &str) {
        self.on_track_changed_with_meta(video_id, "", "");
    }

    pub fn on_track_changed_with_meta(&mut self, video_id: &str, title: &str, artist: &str) {
        let key = (video_id.to_string(), title.to_string(), artist.to_string());
        if self.current_key.as_ref() != Some(&key) {
            self.current_key = Some(key);
            self.reset_play_cycle();
        }
    }

    pub fn play_generation(&self) -> u64 {
        self.play_gen
    }

    fn reset_play_cycle(&mut self) {
        self.play_gen = self.play_gen.wrapping_add(1);
        self.now_playing_sent = false;
        self.scrobbled = false;
        self.now_playing_in_flight = false;
        self.scrobble_in_flight = false;
        self.lastfm_scrobbled = false;
        self.listenbrainz_scrobbled = false;
        self.now_playing_attempts = 0;
        self.scrobble_attempts = 0;
        self.now_playing_retry_at = None;
        self.scrobble_retry_at = None;
        self.accumulated_play_secs = 0.0;
        self.last_position = None;
    }

    fn retry_ready(at: Option<Instant>) -> bool {
        at.is_none_or(|deadline| Instant::now() >= deadline)
    }

    pub fn lastfm_scrobble_done(&self) -> bool {
        self.lastfm_scrobbled
    }

    pub fn listenbrainz_scrobble_done(&self) -> bool {
        self.listenbrainz_scrobbled
    }

    pub fn mark_now_playing_needed(&mut self) -> bool {
        if self.now_playing_sent
            || self.now_playing_in_flight
            || self.now_playing_attempts >= MAX_SCROBBLE_ATTEMPTS
            || !Self::retry_ready(self.now_playing_retry_at)
        {
            false
        } else {
            self.now_playing_in_flight = true;
            true
        }
    }

    pub fn confirm_now_playing(&mut self, generation: u64, ok: bool) {
        if generation != self.play_gen {
            return;
        }
        self.now_playing_in_flight = false;
        if ok {
            self.now_playing_sent = true;
            self.now_playing_retry_at = None;
            return;
        }
        self.now_playing_attempts = self.now_playing_attempts.saturating_add(1);
        if self.now_playing_attempts >= MAX_SCROBBLE_ATTEMPTS {
            self.now_playing_sent = true;
            self.now_playing_retry_at = None;
            return;
        }
        self.now_playing_retry_at =
            Some(Instant::now() + scrobble_retry_delay(self.now_playing_attempts));
    }

    pub fn confirm_scrobble(&mut self, generation: u64, ok: bool) {
        self.confirm_scrobble_report(generation, Some(ok), None);
    }

    pub fn confirm_scrobble_report(
        &mut self,
        generation: u64,
        lastfm_ok: Option<bool>,
        listenbrainz_ok: Option<bool>,
    ) {
        if generation != self.play_gen {
            return;
        }
        self.scrobble_in_flight = false;
        if lastfm_ok == Some(true) {
            self.lastfm_scrobbled = true;
        }
        if listenbrainz_ok == Some(true) {
            self.listenbrainz_scrobbled = true;
        }
        let lastfm_done = lastfm_ok.is_none() || self.lastfm_scrobbled;
        let listenbrainz_done = listenbrainz_ok.is_none() || self.listenbrainz_scrobbled;
        if (lastfm_ok.is_none() && listenbrainz_ok.is_none()) || (lastfm_done && listenbrainz_done)
        {
            self.scrobbled = true;
            self.scrobble_retry_at = None;
            return;
        }
        self.scrobble_attempts = self.scrobble_attempts.saturating_add(1);
        if self.scrobble_attempts >= MAX_SCROBBLE_ATTEMPTS {
            self.scrobbled = true;
            self.scrobble_retry_at = None;
            return;
        }
        self.scrobble_retry_at = Some(Instant::now() + scrobble_retry_delay(self.scrobble_attempts));
    }

    /// Advances play accumulation; returns true once when scrobble threshold is reached.
    pub fn on_position(&mut self, position: f64, song: &SongInfo, cfg: &ScrobblerConfig) -> bool {
        if !position.is_finite() {
            return false;
        }
        if let Some(prev) = self.last_position
            && (self.scrobbled || self.scrobble_in_flight || self.accumulated_play_secs > 0.0)
            && prev > 30.0
            && position < 3.0
        {
            // RepeatMode::One loops the same track without emitting VideoChanged.
            self.reset_play_cycle();
        }

        if self.scrobbled
            || self.scrobble_in_flight
            || self.scrobble_attempts >= MAX_SCROBBLE_ATTEMPTS
            || !Self::retry_ready(self.scrobble_retry_at)
            || !should_scrobble_media(song, cfg)
        {
            self.last_position = Some(position);
            return false;
        }
        if let Some(prev) = self.last_position {
            let delta = position - prev;
            if delta > 0.0 && delta <= 5.0 {
                self.accumulated_play_secs += delta;
            }
        }
        self.last_position = Some(position);

        let threshold = scrobble_threshold_seconds(song.song_duration, cfg.scrobble_percentage);
        if self.accumulated_play_secs >= threshold {
            self.scrobble_in_flight = true;
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    fn clear_retry_backoff(&mut self) {
        self.now_playing_retry_at = None;
        self.scrobble_retry_at = None;
    }
}

pub fn build_listenbrainz_payload(
    listen_type: &str,
    song: &SongInfo,
    timestamp_unix: Option<u64>,
) -> serde_json::Value {
    let mut track_meta = serde_json::Map::new();
    track_meta.insert("artist_name".into(), serde_json::json!(song.artist));
    track_meta.insert("track_name".into(), serde_json::json!(song.title));
    if let Some(album) = &song.album
        && !album.is_empty()
    {
        track_meta.insert("release_name".into(), serde_json::json!(album));
    }
    if song.song_duration > 0.0 {
        track_meta.insert(
            "additional_info".into(),
            serde_json::json!({
                "duration_ms": (song.song_duration * 1000.0) as u64,
                "media_player": "RipePear",
                "origin_url": song.url,
            }),
        );
    }

    let mut entry = serde_json::Map::new();
    if let Some(ts) = timestamp_unix {
        entry.insert("listened_at".into(), serde_json::json!(ts));
    }
    entry.insert("track_metadata".into(), serde_json::Value::Object(track_meta));

    serde_json::json!({
        "listen_type": listen_type,
        "payload": [serde_json::Value::Object(entry)],
    })
}

pub struct ScrobblerClient {
    http: reqwest::Client,
}

impl ScrobblerClient {
    pub fn new(http: reqwest::Client) -> Self {
        // Ensure scrobbler requests never follow redirects (which could forward API credentials/signatures).
        let _ = http;
        let strict_http = reqwest::Client::builder()
            .user_agent(concat!("ripepear/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(12))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { http: strict_http }
    }

    pub fn with_proxy(proxy_raw: Option<&str>) -> Self {
        Self {
            http: crate::plugins::proxy::build_http_client(proxy_raw),
        }
    }

    /// Constructs a client from an already-configured `Policy::none()` `reqwest::Client` (preserving proxy settings).
    pub fn from_strict_client(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub async fn send_now_playing(&self, song: &SongInfo, cfg: &ScrobblerConfig) -> bool {
        if !should_scrobble_media(song, cfg) {
            return false;
        }
        let mut attempted = false;
        let mut any_ok = false;
        if lastfm_ready(cfg)
            && let Some(sk) = &cfg.scrobblers.lastfm.session_key
        {
            attempted = true;
            let (ok, _) = self
                .lastfm_call("track.updateNowPlaying", song, &cfg.scrobblers.lastfm, sk, None)
                .await;
            any_ok |= ok;
        }
        if listenbrainz_ready(cfg)
            && let Some(token) = &cfg.scrobblers.listenbrainz.token
        {
            attempted = true;
            let (ok, _) = self
                .listenbrainz_submit(
                    "playing_now",
                    song,
                    &cfg.scrobblers.listenbrainz.api_root,
                    token,
                    None,
                )
                .await;
            any_ok |= ok;
        }
        attempted && any_ok
    }

    pub async fn send_scrobble(&self, song: &SongInfo, cfg: &ScrobblerConfig) -> Option<(bool, String)> {
        let report = self.send_scrobble_report(song, cfg, false, false).await;
        if !report.attempted() {
            None
        } else {
            Some((report.all_ok(), report.summary()))
        }
    }

    pub async fn send_scrobble_report(
        &self,
        song: &SongInfo,
        cfg: &ScrobblerConfig,
        skip_lastfm: bool,
        skip_listenbrainz: bool,
    ) -> ScrobbleSendReport {
        let mut report = ScrobbleSendReport::default();
        if !should_scrobble_media(song, cfg) {
            return report;
        }
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        if !skip_lastfm
            && lastfm_ready(cfg)
            && let Some(sk) = &cfg.scrobblers.lastfm.session_key
        {
            report.lastfm = Some(
                self.lastfm_call("track.scrobble", song, &cfg.scrobblers.lastfm, sk, Some(ts))
                    .await,
            );
        }
        if !skip_listenbrainz
            && listenbrainz_ready(cfg)
            && let Some(token) = &cfg.scrobblers.listenbrainz.token
        {
            report.listenbrainz = Some(
                self.listenbrainz_submit(
                    "single",
                    song,
                    &cfg.scrobblers.listenbrainz.api_root,
                    token,
                    Some(ts),
                )
                .await,
            );
        }
        report
    }

    pub fn lastfm_auth_url(api_key: &str, token: &str) -> String {
        Self::lastfm_auth_url_for_root(api_key, token, "https://ws.audioscrobbler.com/2.0/")
    }

    pub fn lastfm_auth_url_for_root(api_key: &str, token: &str, api_root: &str) -> String {
        let base = url::Url::parse(api_root.trim())
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
            .filter(|h| matches!(h.as_str(), "libre.fm" | "turtle.libre.fm"))
            .map(|_| "https://libre.fm/api/auth/")
            .unwrap_or("https://www.last.fm/api/auth/");
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("api_key", api_key.trim())
            .append_pair("token", token.trim())
            .finish();
        format!("{base}?{query}")
    }

    pub async fn fetch_lastfm_auth_token(&self, lfm: &LastFmConfig) -> Result<String, String> {
        if lfm.api_key.trim().is_empty() || lfm.secret.trim().is_empty() {
            return Err("Last.fm API Key and API Secret are required".to_string());
        }
        let mut params = BTreeMap::new();
        params.insert("api_key".into(), lfm.api_key.trim().to_string());
        params.insert("method".into(), "auth.getToken".to_string());
        let sig = lastfm_api_sig(&params, lfm.secret.trim());
        params.insert("api_sig".into(), sig);
        params.insert("format".into(), "json".into());

        let val = self.lastfm_signed_request(&lfm.api_root, &params).await?;
        val.get("token")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Last.fm response missing token".to_string())
    }

    pub async fn exchange_lastfm_session(
        &self,
        lfm: &LastFmConfig,
        token: &str,
    ) -> Result<String, String> {
        if lfm.api_key.trim().is_empty() || lfm.secret.trim().is_empty() {
            return Err("Last.fm API Key and API Secret are required".to_string());
        }
        if token.trim().is_empty() {
            return Err("Missing Last.fm auth token".to_string());
        }
        let mut params = BTreeMap::new();
        params.insert("api_key".into(), lfm.api_key.trim().to_string());
        params.insert("method".into(), "auth.getSession".to_string());
        params.insert("token".into(), token.trim().to_string());
        let sig = lastfm_api_sig(&params, lfm.secret.trim());
        params.insert("api_sig".into(), sig);
        params.insert("format".into(), "json".into());

        let val = self.lastfm_signed_request(&lfm.api_root, &params).await?;
        val.get("session")
            .and_then(|s| s.get("key"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Last.fm authorization not completed yet".to_string())
    }

    async fn lastfm_signed_request(
        &self,
        api_root: &str,
        params: &BTreeMap<String, String>,
    ) -> Result<serde_json::Value, String> {
        if !crate::security::is_allowed_external_api_url(api_root, ALLOWED_LASTFM_HOSTS)
            && !crate::security::is_loopback_http_url(api_root)
        {
            return Err(format!("Blocked disallowed Last.fm API URL: {api_root}"));
        }
        let mut resp = self
            .http
            .post(api_root)
            .form(params)
            .send()
            .await
            .map_err(|e| format!("Last.fm request failed: {e}"))?;
        let status = resp.status();
        let mut body = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("Last.fm read failed: {e}"))?
        {
            if body.len().saturating_add(chunk.len()) > 64 * 1024 {
                return Err("Last.fm response exceeded 64 KiB".to_string());
            }
            body.extend_from_slice(&chunk);
        }
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&body) {
            if let Some(err_code) = val.get("error") {
                let msg = val
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown error");
                return Err(format!("Last.fm error {err_code}: {msg}"));
            }
            if status.is_success() {
                return Ok(val);
            }
        }
        Err(format!("Last.fm HTTP {status}"))
    }

    async fn lastfm_call(
        &self,
        method: &str,
        song: &SongInfo,
        lfm: &LastFmConfig,
        session_key: &str,
        timestamp: Option<u64>,
    ) -> (bool, String) {
        let api_key = lfm.api_key.trim();
        let secret = lfm.secret.trim();
        let sk = session_key.trim();
        if api_key.is_empty() || secret.is_empty() || sk.is_empty() {
            debug!("Skipping Last.fm {}: missing api_key, secret, or session_key", method);
            return (false, "Last.fm: missing credentials".to_string());
        }
        if !crate::security::is_allowed_external_api_url(&lfm.api_root, ALLOWED_LASTFM_HOSTS)
            && !crate::security::is_loopback_http_url(&lfm.api_root)
        {
            return (false, format!("Blocked disallowed Last.fm API URL: {}", lfm.api_root));
        }
        let mut params = BTreeMap::new();
        params.insert("api_key".into(), api_key.to_string());
        params.insert("artist".into(), song.artist.clone());
        params.insert("method".into(), method.to_string());
        params.insert("sk".into(), sk.to_string());
        params.insert("track".into(), song.title.clone());
        if let Some(album) = &song.album
            && !album.is_empty()
        {
            params.insert("album".into(), album.clone());
        }
        if song.song_duration > 0.0 {
            params.insert("duration".into(), (song.song_duration as u64).to_string());
        }
        if let Some(ts) = timestamp {
            params.insert("timestamp".into(), ts.to_string());
        }
        let sig = lastfm_api_sig(&params, secret);
        params.insert("api_sig".into(), sig);
        params.insert("format".into(), "json".into());

        for attempt in 0..2 {
            match self.http.post(&lfm.api_root).form(&params).send().await {
                Ok(resp) if resp.status().is_redirection() => {
                    warn!(
                        "Last.fm {} returned redirect {}, refusing to follow",
                        method,
                        resp.status()
                    );
                    return (false, format!("Last.fm blocked redirect HTTP {}", resp.status()));
                }
                Ok(mut resp) if resp.status().is_success() => {
                    let mut body = Vec::new();
                    let mut read_failed = false;
                    loop {
                        match resp.chunk().await {
                            Ok(Some(chunk)) => {
                                if body.len().saturating_add(chunk.len()) > 64 * 1024 {
                                    break;
                                }
                                body.extend_from_slice(&chunk);
                            }
                            Ok(None) => break,
                            Err(e) => {
                                warn!("Last.fm {} body read failed: {}", method, e);
                                read_failed = true;
                                break;
                            }
                        }
                    }
                    if read_failed {
                        return (false, "Last.fm incomplete response body".to_string());
                    }
                    let val: serde_json::Value = match serde_json::from_slice(&body) {
                        Ok(v) => v,
                        Err(e) => {
                            warn!("Last.fm {} invalid JSON response: {}", method, e);
                            return (false, "Last.fm invalid JSON response".to_string());
                        }
                    };
                    if let Some(err_code) = val.get("error") {
                        let msg = val
                            .get("message")
                            .and_then(|v| v.as_str())
                            .unwrap_or("unknown");
                        warn!(
                            "Last.fm {} API error {} ({}) for {}",
                            method, err_code, msg, song.title
                        );
                        return (false, format!("Last.fm error {err_code}: {msg}"));
                    }
                    debug!("Last.fm {} succeeded for {}", method, song.title);
                    return (true, format!("Last.fm: {}", song.title));
                }
                Ok(resp) if resp.status().is_server_error() && attempt == 0 => {
                    warn!(
                        "Last.fm {} returned {}, retrying once",
                        method,
                        resp.status()
                    );
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                Ok(resp) => {
                    warn!("Last.fm {} returned {}", method, resp.status());
                    return (false, format!("Last.fm HTTP {}", resp.status()));
                }
                Err(e) if attempt == 0 => {
                    warn!("Last.fm {} failed ({}), retrying once", method, e);
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                Err(e) => {
                    warn!("Last.fm {} failed: {}", method, e);
                    return (false, format!("Last.fm network error: {e}"));
                }
            }
        }
        (false, "Last.fm request failed".to_string())
    }

    async fn listenbrainz_submit(
        &self,
        listen_type: &str,
        song: &SongInfo,
        api_root: &str,
        token: &str,
        timestamp: Option<u64>,
    ) -> (bool, String) {
        if !crate::security::is_allowed_external_api_url(api_root, ALLOWED_LISTENBRAINZ_HOSTS)
            && !crate::security::is_loopback_http_url(api_root)
        {
            return (false, format!("Blocked disallowed ListenBrainz API URL: {api_root}"));
        }
        let body = build_listenbrainz_payload(listen_type, song, timestamp);
        match self
            .http
            .post(api_root)
            .header("Authorization", format!("Token {token}"))
            .json(&body)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                debug!("ListenBrainz {} succeeded for {}", listen_type, song.title);
                (true, format!("ListenBrainz: {}", song.title))
            }
            Ok(resp) => {
                warn!("ListenBrainz {} returned {}", listen_type, resp.status());
                (false, format!("ListenBrainz HTTP {}", resp.status()))
            }
            Err(e) => {
                warn!("ListenBrainz {} failed: {}", listen_type, e);
                (false, format!("ListenBrainz network error: {e}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lastfm_signature_excludes_format_and_sorts_keys() {
        let mut params = BTreeMap::new();
        params.insert("method".into(), "track.scrobble".into());
        params.insert("api_key".into(), "abc".into());
        params.insert("track".into(), "Song".into());
        params.insert("format".into(), "json".into());
        let sig = lastfm_api_sig(&params, "sec");
        let expected = format!("{:x}", md5::compute("api_keyabcmethodtrack.scrobbletrackSongsec"));
        assert_eq!(sig, expected);
    }

    #[test]
    fn tracker_scrobbles_once_at_threshold() {
        let cfg = ScrobblerConfig {
            enabled: true,
            scrobble_percentage: 50,
            ..Default::default()
        };
        let song = SongInfo {
            title: "Track".into(),
            artist: "Artist".into(),
            video_id: "v1".into(),
            song_duration: 100.0,
            media_type: MediaType::Audio,
            ..Default::default()
        };
        let mut tracker = ScrobbleTracker::default();
        tracker.on_track_changed("v1");
        assert!(tracker.mark_now_playing_needed());
        assert!(!tracker.mark_now_playing_needed());
        let play_gen = tracker.play_generation();
        tracker.confirm_now_playing(play_gen, false);
        assert!(!tracker.mark_now_playing_needed());
        tracker.clear_retry_backoff();
        assert!(tracker.mark_now_playing_needed());
        tracker.confirm_now_playing(play_gen, true);
        assert!(!tracker.mark_now_playing_needed());

        let mut triggered = 0;
        for t in (0..=60).step_by(2) {
            if tracker.on_position(t as f64, &song, &cfg) {
                triggered += 1;
            }
        }
        assert_eq!(triggered, 1);
    }

    #[test]
    fn tracker_resets_and_rescrobbles_on_repeat_one_loop() {
        let cfg = ScrobblerConfig {
            enabled: true,
            scrobble_percentage: 50,
            ..Default::default()
        };
        let song = SongInfo {
            title: "Loop Track".into(),
            artist: "Artist".into(),
            video_id: "v_loop".into(),
            song_duration: 100.0,
            media_type: MediaType::Audio,
            ..Default::default()
        };
        let mut tracker = ScrobbleTracker::default();
        tracker.on_track_changed("v_loop");

        for t in (0..=98).step_by(2) {
            if tracker.on_position(t as f64, &song, &cfg) {
                let play_gen = tracker.play_generation();
                tracker.confirm_scrobble(play_gen, true);
            }
        }
        // Loop back to 0.5s after 98s (RepeatMode::One)
        let mut second_play_scrobbled = false;
        for t in (0..=60).step_by(2) {
            if tracker.on_position(t as f64 + 0.5, &song, &cfg) {
                second_play_scrobbled = true;
            }
        }
        assert!(second_play_scrobbled);
    }

    #[test]
    fn stale_confirm_after_track_change_is_ignored() {
        let mut tracker = ScrobbleTracker::default();
        tracker.on_track_changed_with_meta("v1", "One", "A");
        assert!(tracker.mark_now_playing_needed());
        let stale = tracker.play_generation();
        tracker.on_track_changed_with_meta("v2", "Two", "B");
        tracker.confirm_now_playing(stale, true);
        tracker.confirm_scrobble(stale, true);
        assert!(tracker.mark_now_playing_needed());
    }

    #[test]
    fn failed_scrobble_does_not_immediately_retrigger() {
        let cfg = ScrobblerConfig {
            enabled: true,
            scrobble_percentage: 50,
            ..Default::default()
        };
        let song = SongInfo {
            title: "Track".into(),
            artist: "Artist".into(),
            video_id: "v_fail".into(),
            song_duration: 100.0,
            media_type: MediaType::Audio,
            ..Default::default()
        };
        let mut tracker = ScrobbleTracker::default();
        tracker.on_track_changed("v_fail");
        let mut triggered = 0;
        for t in (0..=60).step_by(2) {
            if tracker.on_position(t as f64, &song, &cfg) {
                triggered += 1;
                let play_gen = tracker.play_generation();
                tracker.confirm_scrobble(play_gen, false);
            }
        }
        assert_eq!(triggered, 1);
        tracker.clear_retry_backoff();
        assert!(tracker.on_position(62.0, &song, &cfg));
    }

    #[test]
    fn partial_provider_success_does_not_resend_completed_service() {
        let mut tracker = ScrobbleTracker::default();
        tracker.on_track_changed("v_partial");
        let play_gen = tracker.play_generation();
        tracker.confirm_scrobble_report(play_gen, Some(true), Some(false));
        assert!(tracker.lastfm_scrobble_done());
        assert!(!tracker.listenbrainz_scrobble_done());
        tracker.clear_retry_backoff();
        tracker.confirm_scrobble_report(play_gen, None, Some(true));
        assert!(tracker.listenbrainz_scrobble_done());
        let cfg = ScrobblerConfig {
            enabled: true,
            scrobble_percentage: 50,
            ..Default::default()
        };
        let song = SongInfo {
            title: "Track".into(),
            artist: "Artist".into(),
            video_id: "v_partial".into(),
            song_duration: 100.0,
            media_type: MediaType::Audio,
            ..Default::default()
        };
        assert!(!tracker.on_position(80.0, &song, &cfg));
    }

    #[test]
    fn unconfigured_scrobbler_has_no_target() {
        let cfg = ScrobblerConfig {
            enabled: true,
            ..Default::default()
        };
        assert!(!has_scrobble_target(&cfg));
    }

    #[test]
    fn lastfm_default_contains_no_hardcoded_credentials() {
        if std::env::var("LASTFM_API_KEY").is_err() && std::env::var("LASTFM_API_SECRET").is_err() {
            let def = LastFmConfig::default();
            assert!(def.api_key.is_empty());
            assert!(def.secret.is_empty());
        }
    }
}
