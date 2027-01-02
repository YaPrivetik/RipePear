use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::{Semaphore, watch};
use tracing::{info, warn};

static DOWNLOAD_SEM: OnceLock<Semaphore> = OnceLock::new();

fn download_semaphore() -> &'static Semaphore {
    DOWNLOAD_SEM.get_or_init(|| Semaphore::new(2))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DownloaderConfig {
    pub enabled: bool,
    pub download_folder: String,
    pub format: String,
    pub audio_quality: String,
    pub template: String,
}

impl Default for DownloaderConfig {
    fn default() -> Self {
        let default_dir = directories::UserDirs::new()
            .and_then(|u| u.audio_dir().or_else(|| u.download_dir()).map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("downloads"));
        Self {
            enabled: false,
            download_folder: default_dir.to_string_lossy().into_owned(),
            format: "mp3".to_string(),
            audio_quality: "0".to_string(),
            template: "{artist} - {title}".to_string(),
        }
    }
}

pub fn is_valid_video_id(id: &str) -> bool {
    crate::security::is_valid_video_id(id)
}

fn yt_dlp_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["yt-dlp.exe", "yt-dlp"]
    } else {
        &["yt-dlp"]
    }
}

fn find_yt_dlp_in_dir(dir: &Path) -> Option<PathBuf> {
    for name in yt_dlp_names() {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn resolve_yt_dlp_binary() -> Result<PathBuf, String> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && let Some(found) = find_yt_dlp_in_dir(dir)
    {
        return Ok(found);
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if dir.as_os_str().is_empty() || !dir.is_absolute() {
                continue;
            }
            if let Some(found) = find_yt_dlp_in_dir(&dir) {
                return Ok(found);
            }
        }
    }
    Err("yt-dlp not found on PATH. Install yt-dlp and ffmpeg (e.g. winget install yt-dlp.yt-dlp Gyan.FFmpeg).".to_string())
}

#[cfg(windows)]
fn taskkill_exe() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join("taskkill.exe")
}

async fn kill_download_tree(child: &mut tokio::process::Child) {
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        let mut killer = tokio::process::Command::new(taskkill_exe());
        killer
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(0x0800_0000)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let _ = tokio::time::timeout(Duration::from_secs(5), killer.status()).await;
    }
    let _ = child.kill().await;
}

fn trim_and_guard_stem(raw: &str) -> String {
    let trimmed = raw.trim_matches(|c: char| c.is_whitespace() || c == '.');
    let no_dash = trimmed.trim_start_matches(['-', ' ', '.']);
    let final_stem = no_dash.trim_end_matches(|c: char| c.is_whitespace() || c == '.');
    if final_stem.is_empty() {
        return "track".to_string();
    }
    let stem = final_stem.split('.').next().unwrap_or("").trim_end();
    let upper = stem.to_ascii_uppercase();
    let is_windows_reserved = matches!(
        upper.as_str(),
        "CON"
            | "CONIN$"
            | "CONOUT$"
            | "CLOCK$"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_windows_reserved {
        format!("_{final_stem}")
    } else {
        final_stem.to_string()
    }
}

/// Replaces filesystem-unsafe characters in track filenames.
pub fn sanitize_filename(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '%')
            || ch.is_control()
        {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let truncated: String = out.chars().take(180).collect();
    trim_and_guard_stem(&truncated)
}

pub fn render_filename(template: &str, artist: &str, title: &str) -> String {
    let raw = template
        .replace("{artist}", if artist.trim().is_empty() { "Unknown Artist" } else { artist.trim() })
        .replace("{title}", if title.trim().is_empty() { "Unknown Title" } else { title.trim() });
    sanitize_filename(&raw)
}

pub fn parse_yt_dlp_progress(line: &str) -> Option<f32> {
    let trimmed = line.trim();
    if !trimmed.contains("[download]") {
        return None;
    }
    let pct_idx = trimmed.find('%')?;
    let prefix = trimmed[..pct_idx].trim_end();
    let num_str = prefix.split_whitespace().last()?;
    let val = num_str.parse::<f32>().ok()?;
    if val.is_finite() {
        Some(val.clamp(0.0, 100.0))
    } else {
        None
    }
}

#[cfg(windows)]
struct JobObjectGuard(usize);

#[cfg(windows)]
impl JobObjectGuard {
    fn attach_child(child: &tokio::process::Child) -> Option<Self> {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        let raw_pid_handle = child.raw_handle()?;
        unsafe {
            let job = CreateJobObjectW(None, None).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set_ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .is_ok();
            let proc_handle = windows::Win32::Foundation::HANDLE(raw_pid_handle);
            if !set_ok || AssignProcessToJobObject(job, proc_handle).is_err() {
                let _ = CloseHandle(job);
                return None;
            }
            Some(Self(job.0 as usize))
        }
    }
}

#[cfg(windows)]
impl Drop for JobObjectGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(
                windows::Win32::Foundation::HANDLE(self.0 as *mut std::ffi::c_void),
            );
        }
    }
}

pub async fn download_with_yt_dlp_progress<F>(
    video_id: &str,
    title: &str,
    artist: &str,
    cfg: &DownloaderConfig,
    cancel_rx: watch::Receiver<bool>,
    on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(f32, &str),
{
    download_with_yt_dlp_progress_proxied(video_id, title, artist, cfg, None, cancel_rx, on_progress)
        .await
}

pub async fn download_with_yt_dlp_progress_proxied<F>(
    video_id: &str,
    title: &str,
    artist: &str,
    cfg: &DownloaderConfig,
    proxy_raw: Option<&str>,
    mut cancel_rx: watch::Receiver<bool>,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(f32, &str),
{
    if !is_valid_video_id(video_id) {
        return Err("invalid videoId".to_string());
    }
    let _permit = download_semaphore()
        .acquire()
        .await
        .map_err(|_| "downloader shut down".to_string())?;

    if *cancel_rx.borrow() {
        return Err("Download cancelled".to_string());
    }

    let folder_str = if cfg.download_folder.trim().is_empty() {
        DownloaderConfig::default().download_folder
    } else {
        cfg.download_folder.trim().to_string()
    };
    if !crate::security::is_safe_local_dir_path(&folder_str) {
        return Err("Rejected unsafe download folder path".to_string());
    }
    let folder = PathBuf::from(&folder_str);
    let folder_for_create = folder.clone();
    tokio::task::spawn_blocking(move || std::fs::create_dir_all(&folder_for_create))
        .await
        .map_err(|e| format!("failed to join create_dir_all task: {e}"))?
        .map_err(|e| format!("failed to create folder: {e}"))?;

    let mut base_name = render_filename(&cfg.template, artist, title);
    let max_stem = 240usize
        .saturating_sub(folder.to_string_lossy().chars().count())
        .saturating_sub(16)
        .clamp(24, 180);
    if base_name.chars().count() > max_stem {
        let cut: String = base_name.chars().take(max_stem).collect();
        base_name = trim_and_guard_stem(&cut);
    }
    let output_file_tpl = format!("{base_name}.%(ext)s");
    let url = format!("https://music.youtube.com/watch?v={}", video_id.trim());

    let fmt = match cfg.format.as_str() {
        "opus" | "m4a" | "flac" | "mp3" | "wav" => cfg.format.as_str(),
        _ => "mp3",
    };
    let quality = match cfg.audio_quality.as_str() {
        "0" | "320K" | "192K" | "128K" => cfg.audio_quality.as_str(),
        _ => "0",
    };

    let yt_dlp = resolve_yt_dlp_binary()?;
    let mut cmd = tokio::process::Command::new(yt_dlp);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd.kill_on_drop(true);
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    cmd.arg("--ignore-config")
        .arg("--no-exec")
        .arg("--newline")
        .arg("--progress")
        .arg("--no-playlist")
        .arg("--extract-audio")
        .arg("--audio-format")
        .arg(fmt)
        .arg("--audio-quality")
        .arg(quality);
    if fmt != "wav" {
        cmd.arg("--embed-thumbnail");
    }
    if let Some(proxy_url) = proxy_raw.and_then(crate::plugins::proxy::normalize_proxy_url) {
        cmd.arg("--proxy").arg(proxy_url);
    }
    cmd.arg("--add-metadata")
        .arg("-P")
        .arg(folder.as_os_str())
        .arg("-o")
        .arg(&output_file_tpl)
        .arg("--")
        .arg(&url);

    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "yt-dlp not found on PATH. Install yt-dlp and ffmpeg (e.g. winget install yt-dlp.yt-dlp Gyan.FFmpeg).".to_string()
        } else {
            format!("yt-dlp failed to start: {e}")
        }
    })?;
    #[cfg(windows)]
    let _job_guard = JobObjectGuard::attach_child(&child);

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::with_capacity(8 * 1024);
        if let Some(mut pipe) = stderr_pipe {
            let mut chunk = [0u8; 4096];
            loop {
                match pipe.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if buf.len() < 64 * 1024 {
                            let take = (64 * 1024 - buf.len()).min(n);
                            buf.extend_from_slice(&chunk[..take]);
                        }
                    }
                }
            }
        }
        buf
    });

    on_progress(0.0, "starting");
    let mut last_pct: f32 = -5.0;
    let mut stdout_reader = stdout_pipe.map(BufReader::new);
    let mut line_buf: Vec<u8> = Vec::with_capacity(512);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
    let mut cancel_open = true;

    let status = loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {
                kill_download_tree(&mut child).await;
                #[cfg(windows)]
                drop(_job_guard);
                stderr_task.abort();
                let _ = child.wait().await;
                return Err("yt-dlp timed out after 10 minutes".to_string());
            }
            res = cancel_rx.changed(), if cancel_open => {
                match res {
                    Ok(()) if *cancel_rx.borrow() => {
                        kill_download_tree(&mut child).await;
                        #[cfg(windows)]
                        drop(_job_guard);
                        stderr_task.abort();
                        let _ = child.wait().await;
                        return Err("Download cancelled".to_string());
                    }
                    Ok(()) => {}
                    Err(_) => {
                        cancel_open = false;
                    }
                }
            }
            read_res = async {
                match &mut stdout_reader {
                    Some(reader) => {
                        line_buf.clear();
                        let mut take = reader.take(64 * 1024);
                        take.read_until(b'\n', &mut line_buf).await
                    }
                    None => std::future::pending().await,
                }
            } => {
                match read_res {
                    Ok(0) => {
                        stdout_reader = None;
                    }
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&line_buf);
                        if let Some(pct) = parse_yt_dlp_progress(&line) {
                            if (pct - last_pct).abs() >= 5.0 || pct >= 99.9 {
                                last_pct = pct;
                                on_progress(pct, "downloading");
                            }
                        } else if line.contains("[ExtractAudio]") || line.contains("[ffmpeg]") {
                            on_progress(99.0, "converting");
                        }
                    }
                    Err(_) => {
                        stdout_reader = None;
                    }
                }
            }
            wait_res = child.wait(), if stdout_reader.is_none() => {
                break wait_res.map_err(|e| format!("yt-dlp wait failed: {e}"))?;
            }
        }
    };

    if status.success() {
        stderr_task.abort();
        let final_path = folder.join(format!("{base_name}.{fmt}"));
        let check_path = final_path.clone();
        let ok_file = tokio::task::spawn_blocking(move || {
            std::fs::metadata(&check_path).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
        })
        .await
        .unwrap_or(false);
        if ok_file {
            info!("Downloaded track to {:?}", final_path);
            Ok(final_path)
        } else {
            warn!("yt-dlp exited 0 but expected output file is missing or empty: {:?}", final_path);
            Err("yt-dlp finished without creating expected output file".to_string())
        }
    } else {
        #[cfg(windows)]
        drop(_job_guard);
        let stderr_bytes = tokio::time::timeout(Duration::from_secs(3), stderr_task)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        warn!("yt-dlp failed: {}", stderr);
        Err(format!("yt-dlp exited with {}: {}", status, stderr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_sanitization_removes_illegal_windows_chars() {
        assert_eq!(
            render_filename("{artist} - {title}", "AC/DC", "Back: In *Black*?"),
            "AC_DC - Back_ In _Black__"
        );
    }

    #[test]
    fn filename_sanitization_blocks_percent_reserved_names_and_overlong() {
        assert_eq!(sanitize_filename("%(ext)s"), "_(ext)s");
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("aux.mp3"), "_aux.mp3");
        assert_eq!(sanitize_filename("...  ..."), "track");
        let long = "a".repeat(250);
        assert_eq!(sanitize_filename(&long).len(), 180);
    }

    #[test]
    fn video_id_validation_rejects_malicious_inputs() {
        assert!(is_valid_video_id("dQw4w9WgXcQ"));
        assert!(is_valid_video_id("MV_3Dpw-BRY"));
        assert!(!is_valid_video_id(""));
        assert!(!is_valid_video_id("   "));
        assert!(!is_valid_video_id("short"));
        assert!(!is_valid_video_id("--exec calc"));
        assert!(!is_valid_video_id("../secret"));
        assert!(!is_valid_video_id(&"a".repeat(33)));
    }

    #[test]
    fn parses_yt_dlp_progress_lines() {
        assert_eq!(parse_yt_dlp_progress("[download]  42.3% of   3.45MiB at  1.20MiB/s"), Some(42.3));
        assert_eq!(parse_yt_dlp_progress("[download] 100% of 4.00MiB"), Some(100.0));
        assert_eq!(parse_yt_dlp_progress("[ExtractAudio] Destination: track.mp3"), None);
    }
}
