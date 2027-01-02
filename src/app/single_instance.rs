use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tracing::{debug, warn};

pub struct SingleInstanceGuard {
    port_file: PathBuf,
    stop: Arc<AtomicBool>,
    listen_addr: Option<SocketAddr>,
    listener_thread: Option<JoinHandle<()>>,
    #[cfg(windows)]
    _mutex_handle: Option<windows::Win32::Foundation::HANDLE>,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(addr) = self.listen_addr {
            let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(100));
        }
        if let Some(handle) = self.listener_thread.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.port_file);
        #[cfg(windows)]
        if let Some(h) = self._mutex_handle {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
        }
    }
}

pub enum InstanceAcquisition {
    Primary(SingleInstanceGuard),
    SecondaryForwarded,
    SecondaryForwardFailed,
    AlreadyRunning,
    Failed,
}

impl SingleInstanceGuard {
    pub fn is_listening(&self) -> bool {
        self.listen_addr.is_some()
    }
}

fn normalize_path_for_hash(config_dir: &Path) -> String {
    let abs = fs::canonicalize(config_dir).unwrap_or_else(|_| {
        if config_dir.is_absolute() {
            config_dir.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(config_dir))
                .unwrap_or_else(|_| config_dir.to_path_buf())
        }
    });
    let s = abs.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    #[cfg(windows)]
    {
        stripped
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    }
    #[cfg(not(windows))]
    {
        stripped.trim_end_matches('/').to_string()
    }
}

fn config_hash(config_dir: &Path) -> String {
    let normalized = normalize_path_for_hash(config_dir);
    let digest = Sha256::digest(normalized.as_bytes());
    let mut s = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn generate_instance_token() -> String {
    crate::security::generate_random_hex(16)
}

fn write_port_file_atomic(port_file: &Path, port: u16, pid: u32, token: &str, role: &str) {
    let content = format!("{port}\n{pid}\n{token}\n{role}");
    if let Err(e) = crate::security::write_bytes_atomic(port_file, content.as_bytes(), "instance") {
        warn!("Failed to write single-instance port file {:?}: {}", port_file, e);
    }
}

fn instance_role(port_file: &Path) -> Option<String> {
    let raw = fs::read_to_string(port_file).ok()?;
    raw.lines().nth(3).map(|s| s.trim().to_ascii_lowercase())
}

fn instance_is_api_only(port_file: &Path) -> bool {
    instance_role(port_file).as_deref() == Some("api-only")
}

fn existing_instance_blocks_without_forward(port_file: &Path, gui_launch: bool) -> Option<InstanceAcquisition> {
    if instance_is_api_only(port_file) {
        return Some(InstanceAcquisition::AlreadyRunning);
    }
    if !gui_launch {
        return Some(InstanceAcquisition::AlreadyRunning);
    }
    None
}

fn wait_for_instance_role(port_file: &Path) {
    for _ in 0..10 {
        if instance_role(port_file).is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn secondary_against_existing(port_file: &Path, forward_url: Option<&str>, gui_launch: bool) -> InstanceAcquisition {
    wait_for_instance_role(port_file);
    if let Some(blocked) = existing_instance_blocks_without_forward(port_file, gui_launch) {
        return blocked;
    }
    if try_forward_to_existing(port_file, forward_url) {
        InstanceAcquisition::SecondaryForwarded
    } else {
        warn!("Existing instance mutex held, but forwarding failed or timed out");
        InstanceAcquisition::SecondaryForwardFailed
    }
}

/// Acquires the profile mutex for a headless `--api-only` process without waking a GUI.
pub fn acquire_api_only(config_dir: &Path) -> InstanceAcquisition {
    acquire_instance(config_dir, None, None::<fn(Option<String>)>, "api-only", false)
}

/// Acquires single-instance lock for `config_dir` or forwards `forward_url` to the running instance.
pub fn acquire_or_forward<F>(
    config_dir: &Path,
    forward_url: Option<&str>,
    on_incoming: F,
) -> InstanceAcquisition
where
    F: Fn(Option<String>) + Send + 'static,
{
    acquire_instance(config_dir, forward_url, Some(on_incoming), "gui", true)
}

fn acquire_instance<F>(
    config_dir: &Path,
    forward_url: Option<&str>,
    on_incoming: Option<F>,
    role: &str,
    gui_launch: bool,
) -> InstanceAcquisition
where
    F: Fn(Option<String>) + Send + 'static,
{
    let port_file = config_dir.join("instance.port");

    #[cfg(windows)]
    let mutex_handle = {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError};
        use windows::Win32::System::Threading::CreateMutexW;
        use windows::core::PCWSTR;

        let name = format!("Local\\RipePear_{}", config_hash(config_dir));
        let wide: Vec<u16> = OsStr::new(&name).encode_wide().chain(Some(0)).collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) };
        match handle {
            Ok(h) => {
                let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
                if already {
                    unsafe {
                        let _ = windows::Win32::Foundation::CloseHandle(h);
                    }
                    return secondary_against_existing(&port_file, forward_url, gui_launch);
                }
                Some(h)
            }
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                return secondary_against_existing(&port_file, forward_url, gui_launch);
            }
            Err(e) => {
                warn!("CreateMutexW failed: {}", e);
                return InstanceAcquisition::Failed;
            }
        }
    };

    #[cfg(not(windows))]
    if port_file.exists() {
        wait_for_instance_role(&port_file);
        if let Some(blocked) = existing_instance_blocks_without_forward(&port_file, gui_launch) {
            return blocked;
        }
        if gui_launch && try_forward_to_existing(&port_file, forward_url) {
            return InstanceAcquisition::SecondaryForwarded;
        }
        if !gui_launch {
            return InstanceAcquisition::AlreadyRunning;
        }
    }

    let stop = Arc::new(AtomicBool::new(false));
    let mut listen_addr = None;
    let mut listener_thread = None;

    let token = generate_instance_token();
    // Publish the role before the wake listener is ready so a concurrent GUI/--api-only
    // launch cannot treat a missing role as a same-mode instance and forward FOCUS.
    write_port_file_atomic(&port_file, 0, std::process::id(), &token, role);

    if let Ok(listener) = TcpListener::bind("127.0.0.1:0")
        && let Ok(addr) = listener.local_addr()
    {
        write_port_file_atomic(&port_file, addr.port(), std::process::id(), &token, role);
        listen_addr = Some(addr);
        let stop_flag = Arc::clone(&stop);
        let expected_token = token;
        let _ = listener.set_nonblocking(true);
        let wake_handler = on_incoming;
        listener_thread = Some(std::thread::spawn(move || {
            while !stop_flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut s, _)) => {
                        if stop_flag.load(Ordering::SeqCst) {
                            break;
                        }
                        let _ = s.set_nonblocking(false);
                        let _ = s.set_read_timeout(Some(Duration::from_millis(250)));
                        let deadline = std::time::Instant::now() + Duration::from_secs(1);
                        const MAX_WAKE_BYTES: usize = 16 * 1024;
                        let mut buf = Vec::new();
                        let mut chunk = [0u8; 2048];
                        let mut failed = false;
                        loop {
                            if std::time::Instant::now() >= deadline {
                                warn!("Timed out reading single-instance wake payload");
                                failed = true;
                                break;
                            }
                            match s.read(&mut chunk) {
                                Ok(0) => break,
                                Ok(n) => {
                                    if buf.len().saturating_add(n) > MAX_WAKE_BYTES {
                                        warn!("Rejected oversized single-instance wake payload (>16 KiB)");
                                        failed = true;
                                        break;
                                    }
                                    buf.extend_from_slice(&chunk[..n]);
                                }
                                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                                Err(_) => {
                                    failed = true;
                                    break;
                                }
                            }
                        }
                        if failed {
                            continue;
                        }
                        let Ok(text) = String::from_utf8(buf) else {
                            warn!("Ignored non-UTF-8 single-instance wake payload");
                            continue;
                        };
                        let trimmed = text.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let Some((tok, rest)) = trimmed.split_once('\n') else {
                            warn!("Rejected single-instance wake without auth token");
                            continue;
                        };
                        if !crate::security::constant_time_eq(tok.trim(), &expected_token) {
                            warn!("Rejected single-instance wake with invalid token");
                            continue;
                        }
                        let payload = rest.trim();
                        let url_opt = if payload.is_empty() || payload == "FOCUS" {
                            None
                        } else {
                            Some(payload.to_string())
                        };
                        if let Some(handler) = wake_handler.as_ref() {
                            handler(url_opt);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    Err(e) => {
                        debug!("Single-instance listener accept error: {}", e);
                        break;
                    }
                }
            }
        }));
    } else {
        debug!("Failed to bind single-instance loopback listener");
    }

    InstanceAcquisition::Primary(SingleInstanceGuard {
        port_file,
        stop,
        listen_addr,
        listener_thread,
        #[cfg(windows)]
        _mutex_handle: mutex_handle,
    })
}

fn try_forward_to_existing(port_file: &Path, forward_url: Option<&str>) -> bool {
    for attempt in 0..10 {
        if let Ok(raw) = fs::read_to_string(port_file) {
            let mut lines = raw.lines();
            let port_opt = lines.next().and_then(|s| s.trim().parse::<u16>().ok());
            let pid_opt = lines.next().and_then(|s| s.trim().parse::<u32>().ok());
            let token_opt = lines.next().map(|s| s.trim().to_string());

            if let Some(port) = port_opt.filter(|p| *p != 0) {
                let Some(tok) = token_opt.filter(|t| !t.is_empty()) else {
                    warn!("Refusing to forward wake message: missing token in instance.port");
                    if attempt < 9 {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    continue;
                };
                #[cfg(windows)]
                if let Some(pid) = pid_opt {
                    use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
                    unsafe {
                        let _ = AllowSetForegroundWindow(pid);
                    }
                }
                #[cfg(not(windows))]
                let _ = pid_opt;

                let body = forward_url.unwrap_or("FOCUS");
                let payload = format!("{tok}\n{body}");
                const MAX_WAKE_BYTES: usize = 16 * 1024;
                if payload.len() > MAX_WAKE_BYTES {
                    warn!(
                        "Refusing to forward oversized single-instance wake payload ({} bytes > {MAX_WAKE_BYTES})",
                        payload.len()
                    );
                    return false;
                }
                let addr = SocketAddr::from(([127, 0, 0, 1], port));
                if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(300))
                {
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                    if stream.write_all(payload.as_bytes()).is_ok() {
                        return true;
                    }
                }
            }
        }
        if attempt < 9 {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    false
}
