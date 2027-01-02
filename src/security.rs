use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tracing::debug;
use url::Url;

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

pub fn hex_decode(hex: &str) -> Option<Vec<u8>> {
    let clean = hex.trim();
    if !clean.len().is_multiple_of(2) {
        return None;
    }
    let bytes = clean.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for &[b_hi, b_lo] in bytes.as_chunks::<2>().0 {
        let hi = (b_hi as char).to_digit(16)?;
        let lo = (b_lo as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

const DPAPI_PREFIX: &str = "dpapi:";

/// Encrypts a secret string at rest using Windows DPAPI (`CryptProtectData`, current user scope).
/// Already-protected or empty strings are returned unchanged.
/// On protect failure the original plaintext is **not** returned; callers must refuse the save.
pub fn try_protect_secret_at_rest(plain: &str) -> Result<String, &'static str> {
    if plain.is_empty() || plain.starts_with(DPAPI_PREFIX) {
        return Ok(plain.to_string());
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::LocalFree;
        use windows::Win32::Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
        };
        let input_bytes = plain.as_bytes();
        let Ok(cb_data) = u32::try_from(input_bytes.len()) else {
            return Err("secret too large for DPAPI");
        };
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: cb_data,
            pbData: input_bytes.as_ptr() as *mut u8,
        };
        let mut data_out = CRYPT_INTEGER_BLOB::default();
        let ok = unsafe {
            CryptProtectData(
                &data_in,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut data_out,
            )
            .is_ok()
        };
        if !ok || data_out.pbData.is_null() {
            return Err("DPAPI CryptProtectData failed");
        }
        let protected = unsafe {
            std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize).to_vec()
        };
        unsafe {
            let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(
                data_out.pbData as *mut std::ffi::c_void,
            )));
        }
        Ok(format!("{DPAPI_PREFIX}{}", hex_encode(&protected)))
    }
    #[cfg(not(windows))]
    {
        Ok(plain.to_string())
    }
}

/// Encrypts a secret for tests and non-save call sites.
/// Prefer [`try_protect_secret_at_rest`] on persistence paths.
pub fn protect_secret_at_rest(plain: &str) -> String {
    try_protect_secret_at_rest(plain).unwrap_or_else(|_| String::new())
}

/// Decrypts a `dpapi:`-prefixed secret string via Windows DPAPI (`CryptUnprotectData`).
/// Plaintext legacy values pass through untouched as `Ok`.
/// Unreadable `dpapi:` blobs return `Err(reason)` so callers can preserve the raw blob on disk.
pub fn try_unprotect_secret_at_rest(stored: &str) -> Result<String, &'static str> {
    let Some(hex_part) = stored.strip_prefix(DPAPI_PREFIX) else {
        return Ok(stored.to_string());
    };
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::LocalFree;
        use windows::Win32::Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
        };
        let Some(mut cipher) = hex_decode(hex_part) else {
            return Err("invalid dpapi hex");
        };
        let Ok(cb_data) = u32::try_from(cipher.len()) else {
            return Err("dpapi blob too large");
        };
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: cb_data,
            pbData: cipher.as_mut_ptr(),
        };
        let mut data_out = CRYPT_INTEGER_BLOB::default();
        let ok = unsafe {
            CryptUnprotectData(
                &data_in,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut data_out,
            )
            .is_ok()
        };
        if !ok || data_out.pbData.is_null() {
            return Err("CryptUnprotectData failed");
        }
        let plain = unsafe {
            std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize).to_vec()
        };
        unsafe {
            let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(
                data_out.pbData as *mut std::ffi::c_void,
            )));
        }
        String::from_utf8(plain).map_err(|_| "dpapi plaintext is not valid UTF-8")
    }
    #[cfg(not(windows))]
    {
        let _ = hex_part;
        Err("dpapi unavailable on non-Windows platform")
    }
}

/// Decrypts a `dpapi:`-prefixed secret string via Windows DPAPI (`CryptUnprotectData`).
/// Plaintext legacy values pass through untouched.
pub fn unprotect_secret_at_rest(stored: &str) -> String {
    match try_unprotect_secret_at_rest(stored) {
        Ok(val) => val,
        Err(reason) => {
            tracing::warn!("Failed to decrypt DPAPI secret: {}", reason);
            String::new()
        }
    }
}

fn fill_os_random(buf: &mut [u8]) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Security::Cryptography::{
            BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
        };
        let status = unsafe {
            BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG)
        };
        status.is_ok()
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(buf))
            .is_ok()
    }
}

/// Generates `byte_len` cryptographically secure random bytes as lowercase hex.
pub fn generate_random_hex(byte_len: usize) -> String {
    let mut buf = vec![0u8; byte_len];
    if fill_os_random(&mut buf) {
        return hex_encode(&buf);
    }
    // Fallback only if OS RNG unexpectedly fails; avoids panicking under panic=abort.
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};

    let mut out = Vec::with_capacity(byte_len);
    let mut counter = 0u64;
    while out.len() < byte_len {
        let mut hasher = Sha256::new();
        hasher.update(RandomState::new().build_hasher().finish().to_le_bytes());
        hasher.update(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
                .to_le_bytes(),
        );
        hasher.update(std::process::id().to_le_bytes());
        hasher.update(counter.to_le_bytes());
        out.extend_from_slice(&hasher.finalize());
        counter = counter.wrapping_add(1);
    }
    out.truncate(byte_len);
    hex_encode(&out)
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn is_loopback_host(host: &str) -> bool {
    let trimmed = host.trim().to_ascii_lowercase();
    let unbracketed = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(&trimmed);
    unbracketed == "127.0.0.1" || unbracketed == "localhost" || unbracketed == "::1"
}

/// Formats a host + port for `TcpListener::bind`, wrapping raw IPv6 literals in brackets.
pub fn format_bind_addr(host: &str, port: u16) -> String {
    let raw = host.trim();
    let clean = raw
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw);
    if clean.is_empty() {
        format!("127.0.0.1:{port}")
    } else if clean.contains(':') {
        format!("[{clean}]:{port}")
    } else {
        format!("{clean}:{port}")
    }
}

/// Formats a configured bind host into a connectable URL host component.
pub fn format_connect_url_host(host: &str) -> String {
    let raw = host.trim();
    let clean = raw
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw);
    if clean.is_empty() || clean == "0.0.0.0" {
        "127.0.0.1".to_string()
    } else if clean == "::" || clean == "::1" {
        "[::1]".to_string()
    } else if clean.contains(':') {
        format!("[{clean}]")
    } else {
        clean.to_string()
    }
}

pub fn is_valid_video_id(raw: &str) -> bool {
    let s = raw.trim();
    (6..=32).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn is_valid_playlist_id(raw: &str) -> bool {
    let s = raw.trim();
    (2..=128).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Atomically writes `bytes` to `path` via write_all + sync_all + retried rename.
/// Never removes `path` prior to rename succeeding, avoiding Windows AV deletion loss.
pub fn write_bytes_atomic(path: &Path, bytes: &[u8], tmp_prefix: &str) -> std::io::Result<()> {
    static SAVE_SEQ: AtomicU64 = AtomicU64::new(0);

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!("{tmp_prefix}.{}.{seq}.tmp", std::process::id());
    let tmp_path = path.with_file_name(tmp_name);
    {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }

    let mut last_err = None;
    for attempt in 0..5 {
        match fs::rename(&tmp_path, path) {
            Ok(()) => {
                debug!("Atomically wrote {:?}", path);
                return Ok(());
            }
            Err(e)
                if attempt < 4
                    && (e.kind() == std::io::ErrorKind::PermissionDenied
                        || e.raw_os_error() == Some(32)
                        || e.raw_os_error() == Some(5)) =>
            {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                last_err = Some(e);
                break;
            }
        }
    }
    let _ = fs::remove_file(&tmp_path);
    Err(last_err.unwrap_or_else(|| std::io::Error::other("atomic rename failed")))
}

fn has_ntfs_ads_colon(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let start = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        2
    } else {
        0
    };
    raw[start..].contains(':')
}

/// Returns true only for safe local directory paths (no UNC, traversal, leading `-`, ADS, or drive-relative).
pub fn is_safe_local_dir_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.starts_with('-') {
        return false;
    }
    if trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        return false;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        // Reject drive-relative paths such as `C:foo` or `C:`.
        if bytes.len() < 3 || (bytes[2] != b'\\' && bytes[2] != b'/') {
            return false;
        }
    }
    if has_ntfs_ads_colon(trimmed) {
        return false;
    }
    let path = PathBuf::from(trimmed);
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return false;
        }
    }
    true
}

pub fn is_unc_or_traversal_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return true;
    }
    if trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        return true;
    }
    if has_ntfs_ads_colon(trimmed) {
        return true;
    }
    Path::new(trimmed)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
}

/// Strips inline `username[:password]@` credentials from a proxy URL.
pub fn redact_proxy_url(raw: &str) -> (String, bool) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (String::new(), false);
    }
    let has_scheme = trimmed.contains("://");
    let candidate = if has_scheme {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let Ok(mut parsed) = Url::parse(&candidate) else {
        // Best-effort redaction for malformed strings containing `@`.
        if let Some((_, rhs)) = trimmed.rsplit_once('@') {
            let prefix = trimmed.split_once("://").map(|(s, _)| format!("{s}://")).unwrap_or_default();
            return (format!("{prefix}{rhs}"), true);
        }
        return (trimmed.to_string(), false);
    };
    let had_auth = !parsed.username().is_empty() || parsed.password().is_some();
    if had_auth {
        let _ = parsed.set_username("");
        let _ = parsed.set_password(None);
    }
    let mut out = parsed.to_string();
    if !has_scheme && let Some(stripped) = out.strip_prefix("http://") {
        out = stripped.to_string();
    }
    if !trimmed.ends_with('/') && out.ends_with('/') {
        out.pop();
    }
    (out, had_auth)
}

/// Validates that an external API URL uses HTTPS on default port 443 and matches an exact allowed host.
pub fn is_allowed_external_api_url(raw: &str, allowed_hosts: &[&str]) -> bool {
    let Ok(parsed) = Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    if !matches!(parsed.port(), None | Some(443)) {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    allowed_hosts
        .iter()
        .any(|h| lower == h.to_ascii_lowercase())
}

pub fn is_loopback_http_url(raw: &str) -> bool {
    let Ok(parsed) = Url::parse(raw.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    parsed.host_str().is_some_and(is_loopback_host)
}

/// Validates HTTP `Host` header against loopback names when bound to loopback.
pub fn is_valid_loopback_host_header(raw: &str) -> bool {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let parse_port = |port: &str| -> bool {
        !port.is_empty()
            && port.chars().all(|c| c.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|p| p > 0)
    };
    let host_only = if let Some(rest) = trimmed.strip_prefix('[') {
        let Some((ipv6, after)) = rest.split_once(']') else {
            return false;
        };
        if !after.is_empty() {
            let Some(port) = after.strip_prefix(':') else {
                return false;
            };
            if !parse_port(port) {
                return false;
            }
        }
        ipv6
    } else if let Some((h, port)) = trimmed.split_once(':') {
        if port.contains(':') || !parse_port(port) {
            return false;
        }
        h
    } else {
        trimmed.as_str()
    };
    host_only == "127.0.0.1" || host_only == "localhost" || host_only == "::1"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_hex_is_unique_and_exact_length() {
        let a = generate_random_hex(32);
        let b = generate_random_hex(32);
        assert_eq!(a.len(), 64);
        assert_eq!(b.len(), 64);
        assert_ne!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn redact_proxy_strips_credentials() {
        let (clean, had) = redact_proxy_url("http://user:s3cr3t@proxy.local:8080");
        assert!(had);
        assert!(!clean.contains("s3cr3t"));
        assert!(!clean.contains("user"));
        assert_eq!(clean, "http://proxy.local:8080");

        let (plain, had_plain) = redact_proxy_url("socks5://127.0.0.1:1080");
        assert!(!had_plain);
        assert_eq!(plain, "socks5://127.0.0.1:1080");
    }

    #[test]
    fn safe_local_dir_path_rejects_unc_traversal_and_flags() {
        assert!(is_safe_local_dir_path(r"C:\Users\Test\Music"));
        assert!(is_safe_local_dir_path("downloads"));
        assert!(!is_safe_local_dir_path(r"\\attacker\share"));
        assert!(!is_safe_local_dir_path("//attacker/share"));
        assert!(!is_safe_local_dir_path("--exec=calc"));
        assert!(!is_safe_local_dir_path(r"C:\Music\..\Windows"));
        assert!(!is_safe_local_dir_path("C:relative"));
        assert!(!is_safe_local_dir_path(""));
    }

    #[test]
    fn loopback_host_header_validation() {
        assert!(is_valid_loopback_host_header("127.0.0.1:26538"));
        assert!(is_valid_loopback_host_header("localhost:26539"));
        assert!(is_valid_loopback_host_header("[::1]:26539"));
        assert!(!is_valid_loopback_host_header("evil.attacker:26538"));
        assert!(!is_valid_loopback_host_header("127.0.0.1.evil.com:26538"));
        assert!(!is_valid_loopback_host_header(""));
    }

    #[test]
    fn dpapi_roundtrip_and_plaintext_passthrough() {
        let legacy = "plaintext-legacy-secret";
        assert_eq!(unprotect_secret_at_rest(legacy), legacy);

        let secret = "ripepear-dpapi-test-token-42";
        let protected = protect_secret_at_rest(secret);
        #[cfg(windows)]
        {
            assert!(protected.starts_with(DPAPI_PREFIX));
            assert!(!protected.contains(secret));
            assert_eq!(protect_secret_at_rest(&protected), protected);
        }
        assert_eq!(unprotect_secret_at_rest(&protected), secret);
    }
}
