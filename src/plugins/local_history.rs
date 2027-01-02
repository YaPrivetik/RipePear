use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::song_info::SongInfo;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct LocalHistoryConfig {
    pub enabled: bool,
    pub max_entries: usize,
    pub min_play_secs: u64,
}

impl Default for LocalHistoryConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_entries: 2000,
            min_play_secs: 20,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    pub duration: f64,
    pub played_at_unix: u64,
    pub url: String,
}

impl HistoryEntry {
    pub fn from_song(song: &SongInfo) -> Self {
        let played_at_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let url = song
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("https://music.youtube.com/watch?v={}", song.video_id.trim()));
        Self {
            video_id: song.video_id.clone(),
            title: song.title.clone(),
            artist: song.artist.clone(),
            album: song.album.clone(),
            duration: if song.song_duration.is_finite() {
                song.song_duration
            } else {
                0.0
            },
            played_at_unix,
            url,
        }
    }
}

#[derive(Debug, Default)]
pub struct HistoryTracker {
    current_key: Option<(String, String, String)>,
    recorded: bool,
    accumulated_secs: f64,
    last_position: Option<f64>,
}

impl HistoryTracker {
    pub fn on_track_changed(&mut self, song: &SongInfo) {
        let key = (
            song.video_id.clone(),
            song.title.clone(),
            song.artist.clone(),
        );
        if self.current_key.as_ref() != Some(&key) {
            self.current_key = Some(key);
            self.recorded = false;
            self.accumulated_secs = 0.0;
            self.last_position = None;
        }
    }

    pub fn on_position(&mut self, position: f64, song: &SongInfo, cfg: &LocalHistoryConfig) -> bool {
        if !position.is_finite() {
            return false;
        }
        if !cfg.enabled || !song.is_valid() {
            self.last_position = Some(position);
            return false;
        }
        if let Some(prev) = self.last_position
            && self.recorded
            && prev > 25.0
            && position < 3.0
        {
            self.recorded = false;
            self.accumulated_secs = 0.0;
        }
        if self.recorded {
            self.last_position = Some(position);
            return false;
        }
        if let Some(prev) = self.last_position {
            let delta = position - prev;
            if delta > 0.0 && delta <= 5.0 {
                self.accumulated_secs += delta;
            }
        }
        self.last_position = Some(position);

        let threshold = (cfg.min_play_secs.clamp(5, 120)) as f64;
        if self.accumulated_secs >= threshold {
            self.recorded = true;
            true
        } else {
            false
        }
    }
}

#[derive(Debug)]
pub struct HistoryStore {
    path: PathBuf,
    entries: VecDeque<HistoryEntry>,
    read_only_fallback: bool,
}

impl HistoryStore {
    pub fn load(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref().to_path_buf();
        let mut raw_opt = None;
        let mut read_only_fallback = false;
        for attempt in 0..3 {
            match fs::read_to_string(&path) {
                Ok(raw) => {
                    raw_opt = Some(raw);
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(e) => {
                    if attempt == 2 {
                        warn!(
                            "Failed to read history.json at {:?} (entering read-only fallback to avoid overwriting history): {}",
                            path, e
                        );
                        read_only_fallback = true;
                    } else {
                        std::thread::sleep(std::time::Duration::from_millis(25));
                    }
                }
            }
        }
        let entries = match raw_opt {
            Some(raw) => {
                let clean = raw.trim_start_matches('\u{FEFF}');
                match serde_json::from_str::<VecDeque<HistoryEntry>>(clean) {
                    Ok(list) => list,
                    Err(e) => {
                        warn!("Corrupt history.json at {:?}, backing up & resetting: {}", path, e);
                        let corrupt = path.with_file_name("history.json.corrupt");
                        if !corrupt.exists() {
                            let _ = fs::rename(&path, &corrupt)
                                .or_else(|_| fs::copy(&path, &corrupt).map(|_| ()));
                        }
                        VecDeque::new()
                    }
                }
            }
            None => VecDeque::new(),
        };
        let mut entries = entries;
        const HARD_CAP: usize = 10_000;
        while entries.len() > HARD_CAP {
            entries.pop_back();
        }
        Self {
            path,
            entries,
            read_only_fallback,
        }
    }

    pub fn record(&mut self, entry: HistoryEntry, max_entries: usize) {
        self.record_in_memory(entry, max_entries);
        self.save_atomic();
    }

    pub fn record_in_memory(&mut self, entry: HistoryEntry, max_entries: usize) {
        let cap = max_entries.clamp(50, 10_000);
        self.entries.push_front(entry);
        while self.entries.len() > cap {
            self.entries.pop_back();
        }
    }

    pub fn query(&self, filter: Option<&str>, limit: usize) -> (Vec<HistoryEntry>, usize) {
        let total = self.entries.len();
        let q = filter.unwrap_or("").trim().to_lowercase();
        let max_items = limit.clamp(1, 500);
        let filtered: Vec<HistoryEntry> = self
            .entries
            .iter()
            .filter(|e| {
                if q.is_empty() {
                    return true;
                }
                e.title.to_lowercase().contains(&q)
                    || e.artist.to_lowercase().contains(&q)
                    || e.album
                        .as_deref()
                        .is_some_and(|a| a.to_lowercase().contains(&q))
            })
            .take(max_items)
            .cloned()
            .collect();
        (filtered, total)
    }

    pub fn clear(&mut self) {
        self.clear_in_memory();
        self.save_atomic();
    }

    pub fn clear_in_memory(&mut self) {
        self.entries.clear();
    }

    pub fn persistence_snapshot(&self) -> Option<(PathBuf, Vec<HistoryEntry>)> {
        if self.read_only_fallback {
            return None;
        }
        Some((self.path.clone(), self.entries.iter().cloned().collect()))
    }

    pub fn save_entries_atomic(path: &Path, entries: &[HistoryEntry]) -> std::io::Result<()> {
        let json = serde_json::to_vec(entries)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        crate::security::write_bytes_atomic(path, &json, "history")
    }

    pub fn export_json(&self) -> String {
        serde_json::to_string_pretty(&self.entries).unwrap_or_else(|_| "[]".to_string())
    }

    pub fn export_csv(&self) -> String {
        fn csv_cell(raw: &str) -> String {
            let trimmed = raw.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}');
            let starts_formula = raw.starts_with(['=', '+', '-', '@', '\t', '\r', '\n'])
                || trimmed.starts_with(['=', '+', '-', '@']);
            let mut sanitized = if starts_formula {
                format!("'{raw}")
            } else {
                raw.to_string()
            };
            // Neutralize embedded newlines followed by spreadsheet formula triggers.
            if sanitized.contains('\n') || sanitized.contains('\r') {
                let mut rebuilt = String::with_capacity(sanitized.len() + 4);
                let mut at_line_start = false;
                for ch in sanitized.chars() {
                    if at_line_start && matches!(ch, '=' | '+' | '-' | '@' | '\t') {
                        rebuilt.push('\'');
                        at_line_start = false;
                    } else if ch != ' ' {
                        at_line_start = false;
                    }
                    if ch == '\n' || ch == '\r' {
                        at_line_start = true;
                    }
                    rebuilt.push(ch);
                }
                sanitized = rebuilt;
            }
            let needs_quote = sanitized.contains([',', '"', '\n', '\r']);
            if !needs_quote {
                return sanitized;
            }
            let escaped = sanitized.replace('"', "\"\"");
            format!("\"{escaped}\"")
        }

        let mut out = String::from("played_at_unix,title,artist,album,duration_secs,video_id,url\n");
        for e in &self.entries {
            let row = format!(
                "{},{},{},{},{:.0},{},{}\n",
                e.played_at_unix,
                csv_cell(&e.title),
                csv_cell(&e.artist),
                csv_cell(e.album.as_deref().unwrap_or("")),
                e.duration,
                csv_cell(&e.video_id),
                csv_cell(&e.url),
            );
            out.push_str(&row);
        }
        out
    }

    pub fn export_m3u(&self) -> String {
        let mut out = String::from("#EXTM3U\n");
        for e in &self.entries {
            let clean_url = e.url.replace(['\r', '\n'], "");
            let safe_url = match url::Url::parse(clean_url.trim()) {
                Ok(parsed) if matches!(parsed.scheme(), "http" | "https") => clean_url,
                _ => {
                    if crate::security::is_valid_video_id(&e.video_id) {
                        format!("https://music.youtube.com/watch?v={}", e.video_id.trim())
                    } else {
                        continue;
                    }
                }
            };
            let dur = if e.duration.is_finite() && e.duration > 0.0 {
                e.duration.round() as i64
            } else {
                -1
            };
            let title = e.title.replace(['\r', '\n'], " ");
            let artist = e.artist.replace(['\r', '\n'], " ");
            out.push_str(&format!("#EXTINF:{dur},{artist} - {title}\n{safe_url}\n"));
        }
        out
    }

    fn save_atomic(&self) {
        if self.read_only_fallback {
            return;
        }
        let Ok(json) = serde_json::to_vec(&self.entries) else {
            return;
        };
        if let Err(e) = crate::security::write_bytes_atomic(&self.path, &json, "history") {
            warn!("Failed to save history {:?}: {}", self.path, e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn sample_entry(id: &str, title: &str, artist: &str) -> HistoryEntry {
        HistoryEntry {
            video_id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: Some("LP, \"1\"".into()),
            duration: 185.0,
            played_at_unix: 1_700_000_000,
            url: format!("https://music.youtube.com/watch?v={id}"),
        }
    }

    #[test]
    fn store_fifo_cap_query_and_exports() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("history.json");
        let mut store = HistoryStore::load(&path);
        for i in 0..55 {
            store.record(
                sample_entry(&format!("v{i}"), &format!("Track {i}"), "Artist"),
                50,
            );
        }
        let (all, total) = store.query(None, 100);
        assert_eq!(total, 50);
        assert_eq!(all[0].video_id, "v54");

        let (filtered, _) = store.query(Some("Track 54"), 10);
        assert_eq!(filtered.len(), 1);

        let csv = store.export_csv();
        assert!(csv.contains("\"LP, \"\"1\"\"\""));
        let m3u = store.export_m3u();
        assert!(m3u.starts_with("#EXTM3U\n"));
        assert!(m3u.contains("#EXTINF:185,Artist - Track 54"));

        let reloaded = HistoryStore::load(&path);
        assert_eq!(reloaded.query(None, 10).1, 50);
    }

    #[test]
    fn corrupt_history_file_recovers_empty() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("history.json");
        fs::write(&path, "{broken json").unwrap();
        let store = HistoryStore::load(&path);
        assert_eq!(store.query(None, 10).1, 0);
    }

    #[test]
    fn in_memory_record_and_atomic_save_roundtrip_compact_json() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("history.json");
        let mut store = HistoryStore::load(&path);
        store.record_in_memory(sample_entry("v1", "One", "Artist"), 100);
        store.record_in_memory(sample_entry("v2", "Two", "Artist"), 100);
        assert!(!path.exists(), "in-memory record must not perform disk I/O");

        let (snap_path, snap_entries) = store.persistence_snapshot().unwrap();
        HistoryStore::save_entries_atomic(&snap_path, &snap_entries).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains('\n'), "persisted history.json must be compact JSON");
        assert_eq!(HistoryStore::load(&path).query(None, 10).1, 2);

        store.clear_in_memory();
        let (snap_path, snap_entries) = store.persistence_snapshot().unwrap();
        HistoryStore::save_entries_atomic(&snap_path, &snap_entries).unwrap();
        assert_eq!(HistoryStore::load(&path).query(None, 10).1, 0);
    }
}
