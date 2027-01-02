use std::collections::HashMap;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::warn;

pub const DEFAULT_LRCLIB_API: &str = "https://lrclib.net";
pub const DEFAULT_NETEASE_API: &str = "https://music.163.com";
pub const DEFAULT_LYRICS_OVH_API: &str = "https://api.lyrics.ovh";
pub const ALLOWED_LYRICS_HOSTS: &[&str] = &["lrclib.net"];

pub fn is_allowed_api_url(url: &str) -> bool {
    crate::security::is_allowed_external_api_url(url, ALLOWED_LYRICS_HOSTS)
}

pub fn normalize_source(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "lrclib" => "lrclib",
        "netease" => "netease",
        "lyrics_ovh" | "lyricsovh" | "lyrics.ovh" => "lyrics_ovh",
        "ytmusic" | "ytm" | "youtube" => "ytmusic",
        _ => "auto",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncedLyricsConfig {
    pub enabled: bool,
    pub show_lyrics_even_if_inexact: bool,
    pub show_time_codes: bool,
    #[serde(rename = "apiURL")]
    pub api_url: String,
    pub source: String,
    pub auto_open_panel: bool,
    pub docked: bool,
    pub timing_offset: f64,
}

impl Default for SyncedLyricsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            show_lyrics_even_if_inexact: true,
            show_time_codes: false,
            api_url: DEFAULT_LRCLIB_API.to_string(),
            source: "auto".to_string(),
            auto_open_panel: false,
            docked: false,
            timing_offset: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub time_secs: f64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct LyricsResult {
    pub video_id: String,
    pub synced: bool,
    pub lines: Vec<LyricLine>,
    #[serde(default)]
    pub plain_lyrics: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibRecord {
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

#[derive(Debug, Deserialize)]
struct NeteaseSearchResp {
    result: Option<NeteaseSearchResult>,
}

#[derive(Debug, Deserialize)]
struct NeteaseSearchResult {
    songs: Option<Vec<NeteaseSong>>,
}

#[derive(Debug, Deserialize)]
struct NeteaseSong {
    id: u64,
}

#[derive(Debug, Deserialize)]
struct NeteaseLyricResp {
    lrc: Option<NeteaseLyricInner>,
}

#[derive(Debug, Deserialize)]
struct NeteaseLyricInner {
    lyric: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LyricsOvhResp {
    lyrics: Option<String>,
}

/// Parses an LRC document supporting `[mm:ss.xx]`, `[mm:ss.xxx]`, multi-timestamps, and `[offset:ms]`.
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut offset_ms: f64 = 0.0;
    let mut entries: Vec<LyricLine> = Vec::new();

    for raw_line in lrc.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(inner) = line.strip_prefix("[offset:").and_then(|s| s.strip_suffix(']'))
            && let Ok(ms) = inner.trim().parse::<f64>()
            && ms.is_finite()
        {
            offset_ms = ms;
            continue;
        }

        let mut rest = line;
        let mut timestamps = Vec::new();
        while let Some(after_open) = rest.strip_prefix('[') {
            let Some(close_idx) = after_open.find(']') else {
                break;
            };
            let tag = &after_open[..close_idx];
            if let Some(secs) = parse_lrc_timestamp(tag) {
                timestamps.push(secs);
                rest = &after_open[close_idx + 1..];
            } else if timestamps.is_empty() {
                rest = &after_open[close_idx + 1..];
                if rest.trim().is_empty() {
                    break;
                }
            } else {
                break;
            }
        }

        let text = rest.trim().to_string();
        for ts in timestamps {
            let adjusted = (ts + offset_ms / 1000.0).max(0.0);
            entries.push(LyricLine {
                time_secs: adjusted,
                text: text.clone(),
            });
        }
    }

    entries.sort_by(|a, b| a.time_secs.total_cmp(&b.time_secs));
    entries
}

fn parse_lrc_timestamp(tag: &str) -> Option<f64> {
    let (min_str, sec_str) = tag.trim().split_once(':')?;
    let mins: f64 = min_str.parse().ok()?;
    let secs: f64 = sec_str.parse().ok()?;
    if mins.is_finite() && secs.is_finite() && mins >= 0.0 && secs >= 0.0 {
        Some(mins * 60.0 + secs)
    } else {
        None
    }
}

fn encode_path_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        let is_unreserved = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'~');
        if is_unreserved {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

#[derive(Clone)]
pub struct LyricsClient {
    http: reqwest::Client,
    cache: Arc<RwLock<HashMap<String, LyricsResult>>>,
    netease_base: String,
    lyrics_ovh_base: String,
}

/// Strips common YouTube video suffixes like `(Official Video)` or `[4K]` for cleaner lyrics search.
pub fn clean_track_title(raw: &str) -> String {
    const TAGS: &[&str] = &[
        "(official music video)",
        "[official music video]",
        "(official video)",
        "[official video]",
        "(official audio)",
        "[official audio]",
        "(lyric video)",
        "[lyric video]",
        "(lyrics)",
        "[lyrics]",
        "(audio)",
        "[audio]",
        "(visualizer)",
        "[visualizer]",
        "(hd)",
        "[hd]",
        "(4k)",
        "[4k]",
    ];
    let mut s = raw.trim().to_string();
    loop {
        let lower = s.to_ascii_lowercase();
        let mut stripped = false;
        for tag in TAGS {
            if lower.ends_with(tag) {
                let new_len = s.len().saturating_sub(tag.len());
                s = s[..new_len].trim_end().to_string();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    s
}

fn has_lyrics(res: &LyricsResult) -> bool {
    (res.synced && !res.lines.is_empty())
        || res
            .plain_lyrics
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
}

fn has_synced_lyrics(res: &LyricsResult) -> bool {
    res.synced && !res.lines.is_empty()
}

fn has_acceptable_lyrics(res: &LyricsResult, allow_plain: bool) -> bool {
    has_synced_lyrics(res)
        || (allow_plain
            && res
                .plain_lyrics
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty()))
}

impl LyricsClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self::with_provider_bases(http, DEFAULT_NETEASE_API, DEFAULT_LYRICS_OVH_API)
    }

    pub fn with_provider_bases(
        http: reqwest::Client,
        netease_base: impl Into<String>,
        lyrics_ovh_base: impl Into<String>,
    ) -> Self {
        Self {
            http,
            cache: Arc::new(RwLock::new(HashMap::new())),
            netease_base: netease_base.into().trim_end_matches('/').to_string(),
            lyrics_ovh_base: lyrics_ovh_base.into().trim_end_matches('/').to_string(),
        }
    }

    pub async fn fetch_lyrics(
        &self,
        video_id: &str,
        title: &str,
        artist: &str,
        album: Option<&str>,
        duration: f64,
        cfg: &SyncedLyricsConfig,
    ) -> Result<LyricsResult, String> {
        let source_norm = normalize_source(&cfg.source);

        if source_norm == "ytmusic" {
            return Ok(LyricsResult {
                video_id: video_id.to_string(),
                synced: false,
                lines: Vec::new(),
                plain_lyrics: None,
                source: Some("ytmusic".to_string()),
            });
        }

        let key = format!(
            "{}|{}|{}|{}|{}|{}|{}",
            source_norm,
            cfg.api_url,
            artist,
            title,
            album.unwrap_or(""),
            duration.round() as i64,
            cfg.show_lyrics_even_if_inexact
        );
        if let Some(cached) = self.cache.read().await.get(&key) {
            let mut copy = cached.clone();
            copy.video_id = video_id.to_string();
            return Ok(copy);
        }

        let result = match source_norm {
            "lrclib" => self
                .fetch_from_lrclib(video_id, title, artist, album, duration, cfg)
                .await?,
            "netease" => self.fetch_from_netease(video_id, title, artist).await?,
            "lyrics_ovh" => self.fetch_from_lyrics_ovh(video_id, title, artist).await?,
            _ => {
                // Auto mode prefers synced lyrics: LRCLIB -> NetEase -> Lyrics.ovh.
                // Plain text is kept only as a last resort when later sources miss.
                let mut plain_fallback: Option<LyricsResult> = None;
                match self
                    .fetch_from_lrclib(video_id, title, artist, album, duration, cfg)
                    .await
                {
                    Ok(res) if has_synced_lyrics(&res) => res,
                    Ok(res) => {
                        if cfg.show_lyrics_even_if_inexact
                            && has_acceptable_lyrics(&res, true)
                        {
                            plain_fallback = Some(res);
                        }
                        match self.fetch_from_netease(video_id, title, artist).await {
                            Ok(res) if has_synced_lyrics(&res) => res,
                            Ok(res) => {
                                if plain_fallback.is_none()
                                    && cfg.show_lyrics_even_if_inexact
                                    && has_acceptable_lyrics(&res, true)
                                {
                                    plain_fallback = Some(res);
                                }
                                if cfg.show_lyrics_even_if_inexact {
                                    match self.fetch_from_lyrics_ovh(video_id, title, artist).await {
                                        Ok(res) if has_lyrics(&res) => res,
                                        Ok(_) => plain_fallback.unwrap_or(LyricsResult {
                                            video_id: video_id.to_string(),
                                            synced: false,
                                            lines: Vec::new(),
                                            plain_lyrics: None,
                                            source: None,
                                        }),
                                        Err(e) => {
                                            warn!("Lyrics.ovh fallback failed: {}", e);
                                            plain_fallback.unwrap_or(LyricsResult {
                                                video_id: video_id.to_string(),
                                                synced: false,
                                                lines: Vec::new(),
                                                plain_lyrics: None,
                                                source: None,
                                            })
                                        }
                                    }
                                } else {
                                    plain_fallback.unwrap_or(LyricsResult {
                                        video_id: video_id.to_string(),
                                        synced: false,
                                        lines: Vec::new(),
                                        plain_lyrics: None,
                                        source: None,
                                    })
                                }
                            }
                            Err(e) => {
                                if cfg.show_lyrics_even_if_inexact {
                                    match self.fetch_from_lyrics_ovh(video_id, title, artist).await {
                                        Ok(res) if has_lyrics(&res) => res,
                                        Ok(_) => plain_fallback.unwrap_or(LyricsResult {
                                            video_id: video_id.to_string(),
                                            synced: false,
                                            lines: Vec::new(),
                                            plain_lyrics: None,
                                            source: None,
                                        }),
                                        Err(_) => {
                                            if let Some(plain) = plain_fallback {
                                                plain
                                            } else {
                                                return Err(e);
                                            }
                                        }
                                    }
                                } else if let Some(plain) = plain_fallback {
                                    plain
                                } else {
                                    return Err(e);
                                }
                            }
                        }
                    }
                    Err(_) => {
                        match self.fetch_from_netease(video_id, title, artist).await {
                            Ok(res) if has_synced_lyrics(&res) => res,
                            Ok(res) => {
                                if cfg.show_lyrics_even_if_inexact
                                    && has_acceptable_lyrics(&res, true)
                                {
                                    plain_fallback = Some(res);
                                }
                                if cfg.show_lyrics_even_if_inexact {
                                    match self.fetch_from_lyrics_ovh(video_id, title, artist).await {
                                        Ok(res) if has_lyrics(&res) => res,
                                        Ok(_) => plain_fallback.unwrap_or(LyricsResult {
                                            video_id: video_id.to_string(),
                                            synced: false,
                                            lines: Vec::new(),
                                            plain_lyrics: None,
                                            source: None,
                                        }),
                                        Err(e) => {
                                            warn!("Lyrics.ovh fallback failed: {}", e);
                                            plain_fallback.unwrap_or(LyricsResult {
                                                video_id: video_id.to_string(),
                                                synced: false,
                                                lines: Vec::new(),
                                                plain_lyrics: None,
                                                source: None,
                                            })
                                        }
                                    }
                                } else {
                                    plain_fallback.unwrap_or(LyricsResult {
                                        video_id: video_id.to_string(),
                                        synced: false,
                                        lines: Vec::new(),
                                        plain_lyrics: None,
                                        source: None,
                                    })
                                }
                            }
                            Err(e) => {
                                if cfg.show_lyrics_even_if_inexact {
                                    match self.fetch_from_lyrics_ovh(video_id, title, artist).await {
                                        Ok(res) if has_lyrics(&res) => res,
                                        Ok(empty) => empty,
                                        Err(_) => return Err(e),
                                    }
                                } else {
                                    return Err(e);
                                }
                            }
                        }
                    }
                }
            }
        };

        let result = if !cfg.show_lyrics_even_if_inexact && result.lines.is_empty() {
            LyricsResult {
                video_id: result.video_id,
                synced: false,
                lines: Vec::new(),
                plain_lyrics: None,
                source: None,
            }
        } else {
            result
        };

        // Cache only successful lyric payloads. Empty misses stay uncached so a later
        // lookup can pick up newly published lyrics.
        if has_lyrics(&result) {
            let mut guard = self.cache.write().await;
            if guard.len() >= 128 {
                guard.clear();
            }
            guard.insert(key, result.clone());
        }
        Ok(result)
    }

    async fn fetch_from_lrclib(
        &self,
        video_id: &str,
        title: &str,
        artist: &str,
        album: Option<&str>,
        duration: f64,
        cfg: &SyncedLyricsConfig,
    ) -> Result<LyricsResult, String> {
        let base = cfg.api_url.trim_end_matches('/');
        let mut params = vec![
            ("track_name", title.to_string()),
            ("artist_name", artist.to_string()),
        ];
        if let Some(a) = album
            && !a.trim().is_empty()
        {
            params.push(("album_name", a.trim().to_string()));
        }
        if duration.is_finite() && duration > 0.0 {
            params.push((
                "duration",
                (duration.min(u64::MAX as f64).round() as u64).to_string(),
            ));
        }

        if !is_allowed_api_url(base) && !crate::security::is_loopback_http_url(base) {
            return Err(format!("Blocked disallowed LRCLIB API URL: {base}"));
        }
        let resp = self
            .http
            .get(format!("{base}/api/get"))
            .query(&params)
            .send()
            .await
            .map_err(|e| format!("LRCLIB request failed: {e}"))?;

        let record: Option<LrcLibRecord> = if resp.status().is_success() {
            match read_bounded_json::<LrcLibRecord>(resp, 2 * 1024 * 1024).await {
                Ok(rec) => Some(rec),
                Err(e) => {
                    warn!("LRCLIB JSON decode failed: {}", e);
                    return Err(e);
                }
            }
        } else if resp.status() == reqwest::StatusCode::NOT_FOUND {
            if cfg.show_lyrics_even_if_inexact {
                let cleaned = clean_track_title(title);
                let search_title = if cleaned.is_empty() {
                    title
                } else {
                    cleaned.as_str()
                };
                let search_resp = self
                    .http
                    .get(format!("{base}/api/search"))
                    .query(&[("track_name", search_title), ("artist_name", artist)])
                    .send()
                    .await
                    .map_err(|e| format!("LRCLIB search failed: {e}"))?;
                if search_resp.status().is_success() {
                    match read_bounded_json::<Vec<LrcLibRecord>>(search_resp, 2 * 1024 * 1024).await
                    {
                        Ok(mut list) => list.drain(..).next(),
                        Err(e) => {
                            warn!("LRCLIB search JSON decode failed: {}", e);
                            return Err(e);
                        }
                    }
                } else if search_resp.status() == reqwest::StatusCode::NOT_FOUND {
                    None
                } else {
                    return Err(format!("LRCLIB search HTTP {}", search_resp.status()));
                }
            } else {
                None
            }
        } else {
            return Err(format!("LRCLIB HTTP {}", resp.status()));
        };

        Ok(match record {
            Some(rec) => {
                if let Some(synced) = rec.synced_lyrics.filter(|s| !s.trim().is_empty()) {
                    LyricsResult {
                        video_id: video_id.to_string(),
                        synced: true,
                        lines: parse_lrc(&synced),
                        plain_lyrics: rec.plain_lyrics,
                        source: Some("LRCLIB".into()),
                    }
                } else {
                    LyricsResult {
                        video_id: video_id.to_string(),
                        synced: false,
                        lines: Vec::new(),
                        plain_lyrics: rec.plain_lyrics,
                        source: Some("LRCLIB".into()),
                    }
                }
            }
            None => LyricsResult {
                video_id: video_id.to_string(),
                synced: false,
                lines: Vec::new(),
                plain_lyrics: None,
                source: None,
            },
        })
    }

    async fn fetch_from_netease(
        &self,
        video_id: &str,
        title: &str,
        artist: &str,
    ) -> Result<LyricsResult, String> {
        let cleaned = clean_track_title(title);
        let q_title = if cleaned.is_empty() {
            title
        } else {
            cleaned.as_str()
        };
        let query = format!("{artist} {q_title}").trim().to_string();
        if query.is_empty() {
            return Ok(LyricsResult {
                video_id: video_id.to_string(),
                ..Default::default()
            });
        }

        let search_resp = self
            .http
            .get(format!("{}/api/search/get/web", self.netease_base))
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .header("Referer", format!("{}/", self.netease_base))
            .query(&[
                ("csrf_token", ""),
                ("type", "1"),
                ("offset", "0"),
                ("total", "true"),
                ("limit", "5"),
                ("s", query.as_str()),
            ])
            .send()
            .await
            .map_err(|e| format!("NetEase search failed: {e}"))?;

        if !search_resp.status().is_success() {
            return Err(format!("NetEase search HTTP {}", search_resp.status()));
        }

        let search_json: NeteaseSearchResp =
            read_bounded_json(search_resp, 2 * 1024 * 1024).await?;
        let Some(song_id) = search_json
            .result
            .and_then(|r| r.songs)
            .and_then(|list| list.into_iter().next())
            .map(|s| s.id)
        else {
            return Ok(LyricsResult {
                video_id: video_id.to_string(),
                ..Default::default()
            });
        };

        let lyr_resp = self
            .http
            .get(format!("{}/api/song/lyric", self.netease_base))
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .header("Referer", format!("{}/", self.netease_base))
            .query(&[
                ("id", song_id.to_string()),
                ("lv", "1".to_string()),
                ("kv", "1".to_string()),
                ("tv", "-1".to_string()),
            ])
            .send()
            .await
            .map_err(|e| format!("NetEase lyric request failed: {e}"))?;

        if !lyr_resp.status().is_success() {
            return Err(format!("NetEase lyric HTTP {}", lyr_resp.status()));
        }

        let lyr_json: NeteaseLyricResp = read_bounded_json(lyr_resp, 2 * 1024 * 1024).await?;
        let raw_lyric = lyr_json
            .lrc
            .and_then(|l| l.lyric)
            .filter(|s| !s.trim().is_empty());

        let Some(text) = raw_lyric else {
            return Ok(LyricsResult {
                video_id: video_id.to_string(),
                ..Default::default()
            });
        };

        let lines = parse_lrc(&text);
        if !lines.is_empty() {
            let plain = lines
                .iter()
                .map(|l| l.text.as_str())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            Ok(LyricsResult {
                video_id: video_id.to_string(),
                synced: true,
                lines,
                plain_lyrics: if plain.is_empty() { None } else { Some(plain) },
                source: Some("NetEase".into()),
            })
        } else {
            Ok(LyricsResult {
                video_id: video_id.to_string(),
                synced: false,
                lines: Vec::new(),
                plain_lyrics: Some(text),
                source: Some("NetEase".into()),
            })
        }
    }

    async fn fetch_from_lyrics_ovh(
        &self,
        video_id: &str,
        title: &str,
        artist: &str,
    ) -> Result<LyricsResult, String> {
        let cleaned = clean_track_title(title);
        let q_title = if cleaned.is_empty() {
            title
        } else {
            cleaned.as_str()
        };
        if artist.trim().is_empty() || q_title.trim().is_empty() {
            return Ok(LyricsResult {
                video_id: video_id.to_string(),
                ..Default::default()
            });
        }
        let url = format!(
            "{}/v1/{}/{}",
            self.lyrics_ovh_base,
            encode_path_segment(artist.trim()),
            encode_path_segment(q_title.trim()),
        );
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("Lyrics.ovh request failed: {e}"))?;

        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(LyricsResult {
                video_id: video_id.to_string(),
                ..Default::default()
            });
        }
        if !resp.status().is_success() {
            return Err(format!("Lyrics.ovh HTTP {}", resp.status()));
        }

        let payload: LyricsOvhResp = read_bounded_json(resp, 2 * 1024 * 1024).await?;
        let plain = payload.lyrics.filter(|s| !s.trim().is_empty());
        Ok(LyricsResult {
            video_id: video_id.to_string(),
            synced: false,
            lines: Vec::new(),
            plain_lyrics: plain.clone(),
            source: plain.map(|_| "Lyrics.ovh".into()),
        })
    }
}

async fn read_bounded_json<T: DeserializeOwned>(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<T, String> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err("Lyrics response exceeded size limit".to_string());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Lyrics read failed: {e}"))?
    {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return Err("Lyrics response exceeded size limit".to_string());
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|e| format!("Lyrics JSON decode failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_disable_auto_open_and_use_auto_source() {
        let cfg = SyncedLyricsConfig::default();
        assert!(!cfg.auto_open_panel);
        assert_eq!(cfg.source, "auto");
        assert!(!cfg.docked);
        assert_eq!(cfg.timing_offset, 0.0);
    }

    #[test]
    fn parses_multi_timestamp_and_offset_lrc() {
        let lrc = "\
[ar:Tester]
[offset:500]
[00:10.00]First line
[00:12.50][00:25.00]Chorus line
[00:15.125]Third";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 4);
        assert!((lines[0].time_secs - 10.5).abs() < 1e-6);
        assert_eq!(lines[0].text, "First line");
        assert!((lines[1].time_secs - 13.0).abs() < 1e-6);
        assert_eq!(lines[1].text, "Chorus line");
        assert!((lines[2].time_secs - 15.625).abs() < 1e-6);
        assert!((lines[3].time_secs - 25.5).abs() < 1e-6);
    }

    #[test]
    fn clean_track_title_strips_youtube_video_suffixes() {
        assert_eq!(
            clean_track_title("Midnight City (Official Video) [4K]"),
            "Midnight City"
        );
        assert_eq!(
            clean_track_title("Song Name (Lyric Video)"),
            "Song Name"
        );
        assert_eq!(
            clean_track_title("Normal Song (Live at Wembley)"),
            "Normal Song (Live at Wembley)"
        );
    }

    #[tokio::test]
    async fn ytmusic_source_returns_immediately_without_network() {
        let client = LyricsClient::with_provider_bases(
            reqwest::Client::new(),
            "http://127.0.0.1:1",
            "http://127.0.0.1:1",
        );
        let cfg = SyncedLyricsConfig {
            enabled: true,
            source: "ytmusic".into(),
            api_url: "http://127.0.0.1:1".into(),
            ..Default::default()
        };
        let res = client
            .fetch_lyrics("vid42", "Song", "Artist", None, 180.0, &cfg)
            .await
            .unwrap();
        assert_eq!(res.source.as_deref(), Some("ytmusic"));
        assert!(!res.synced);
        assert!(res.lines.is_empty());
    }
}
