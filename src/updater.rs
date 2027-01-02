use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

pub const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/YaPrivetik/RipePear/releases/latest";
pub const ALLOWED_DOWNLOAD_PREFIX: &str =
    "https://github.com/YaPrivetik/RipePear/releases/download/";
/// Pinned Ed25519 public key (raw 32-byte hex) for verifying release `.sig` files.
pub const RELEASE_ED25519_PUBKEY_HEX: &str =
    "b92a7cb23423d15ce2fb4e79910a8de8a38875fd479d0c5bceef9943954471c5";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub download_url: String,
    pub html_url: String,
    #[serde(default)]
    pub expected_sha256: Option<String>,
    #[serde(default)]
    pub expected_sig_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

const ALLOWED_REDIRECT_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(latest_tag: &str, current_version: &str) -> bool {
    let latest_core = latest_tag.trim().trim_start_matches(['v', 'V']);
    let latest_no_build = latest_core.split('+').next().unwrap_or(latest_core);
    if latest_no_build.contains('-') {
        return false;
    }
    match (parse_semver(latest_tag), parse_semver(current_version)) {
        (Some(latest), Some(cur)) => latest > cur,
        _ => false,
    }
}

pub fn is_allowed_release_download(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('\\')
        || trimmed.contains("%2e")
        || trimmed.contains("%2E")
        || trimmed.contains("%2f")
        || trimmed.contains("%2F")
        || trimmed.contains("%5c")
        || trimmed.contains("%5C")
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("github.com")
        || parsed.port().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return false;
    }
    let path = parsed.path();
    let Some(rest) = path.strip_prefix("/YaPrivetik/RipePear/releases/download/") else {
        return false;
    };
    let mut segs = rest.split('/').filter(|s| !s.is_empty());
    let (Some(tag), Some(file)) = (segs.next(), segs.next()) else {
        return false;
    };
    segs.next().is_none() && tag != "." && file != "."
}

fn parse_sha256_hex(raw: &str) -> Option<String> {
    let clean = raw
        .trim()
        .strip_prefix("sha256:")
        .or_else(|| raw.trim().strip_prefix("SHA256:"))
        .unwrap_or_else(|| raw.trim());
    if clean.len() == 64 && clean.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(clean.to_ascii_lowercase())
    } else {
        None
    }
}

fn parse_sha256sums(text: &str, asset_name: &str) -> Option<String> {
    let target = asset_name.trim().to_ascii_lowercase();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(hash), Some(name)) = (parts.next(), parts.next()) else {
            continue;
        };
        let normalized_name = name
            .trim_start_matches('*')
            .trim_start_matches("./")
            .to_ascii_lowercase();
        if normalized_name == target
            && let Some(valid) = parse_sha256_hex(hash)
        {
            return Some(valid);
        }
    }
    None
}

pub fn build_updater_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("Too many update redirects");
        }
        let u = attempt.url();
        let host_ok = u
            .host_str()
            .is_some_and(|h| ALLOWED_REDIRECT_HOSTS.iter().any(|allowed| h.eq_ignore_ascii_case(allowed)));
        if u.scheme() == "https" && host_ok && u.username().is_empty() && u.password().is_none() {
            attempt.follow()
        } else {
            attempt.error("Blocked redirect to untrusted update host")
        }
    })
}

async fn read_bounded_response(mut resp: reqwest::Response, max_bytes: usize, label: &str) -> Result<Vec<u8>, String> {
    if !resp.status().is_success() {
        return Err(format!("{label} HTTP {}", resp.status()));
    }
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err(format!("{label} exceeded {max_bytes} bytes limit"));
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("{label} read failed: {e}"))?
    {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("{label} exceeded {max_bytes} bytes limit"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub async fn check_latest_release(
    http: &reqwest::Client,
    current_version: &str,
) -> Result<Option<UpdateInfo>, String> {
    let resp = http
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| format!("Update check failed: {e}"))?;

    let body = read_bounded_response(resp, 512 * 1024, "GitHub release metadata").await?;

    let rel: GitHubRelease =
        serde_json::from_slice(&body).map_err(|e| format!("Release JSON decode failed: {e}"))?;
    if rel.draft || rel.prerelease {
        return Ok(None);
    }
    if !is_newer_version(&rel.tag_name, current_version) {
        return Ok(None);
    }

    let sums_asset = rel
        .assets
        .iter()
        .find(|a| {
            a.name.eq_ignore_ascii_case("SHA256SUMS")
                || a.name.eq_ignore_ascii_case("SHA256SUMS.txt")
        })
        .filter(|a| is_allowed_release_download(&a.browser_download_url));

    let exe_asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("ripepear.exe"))
        .or_else(|| {
            rel.assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
        })
        .filter(|a| is_allowed_release_download(&a.browser_download_url));

    let Some(asset) = exe_asset else {
        return Ok(None);
    };

    let mut expected_sha256 = asset.digest.as_deref().and_then(parse_sha256_hex);
    if expected_sha256.is_none()
        && let Some(sums) = sums_asset
        && let Ok(sums_resp) = http
            .get(&sums.browser_download_url)
            .timeout(Duration::from_secs(8))
            .send()
            .await
        && let Ok(sums_bytes) = read_bounded_response(sums_resp, 64 * 1024, "SHA256SUMS").await
    {
        let text = String::from_utf8_lossy(&sums_bytes);
        expected_sha256 = parse_sha256sums(&text, &asset.name);
    }

    let sig_name = format!("{}.sig", asset.name);
    let expected_sig_url = rel
        .assets
        .iter()
        .find(|a| {
            a.name.eq_ignore_ascii_case(&sig_name)
                || a.name.eq_ignore_ascii_case("ripepear.exe.sig")
        })
        .filter(|a| is_allowed_release_download(&a.browser_download_url))
        .map(|a| a.browser_download_url.clone());

    let version = rel
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();

    let html_url = if rel
        .html_url
        .starts_with("https://github.com/YaPrivetik/RipePear/releases/")
    {
        rel.html_url
    } else {
        format!(
            "https://github.com/YaPrivetik/RipePear/releases/tag/{}",
            rel.tag_name
        )
    };

    if expected_sha256.is_none() || expected_sig_url.is_none() {
        warn!("Latest release is missing SHA-256 digest or Ed25519 signature; ignoring update");
        return Ok(None);
    }

    Ok(Some(UpdateInfo {
        version,
        tag: rel.tag_name,
        download_url: asset.browser_download_url.clone(),
        html_url,
        expected_sha256,
        expected_sig_url,
    }))
}

pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let expected = parse_sha256_hex(expected_hex)
        .ok_or_else(|| "Invalid expected SHA-256 digest format".to_string())?;
    let actual = crate::security::hex_encode(&Sha256::digest(bytes));
    if crate::security::constant_time_eq(&actual, &expected) {
        Ok(())
    } else {
        Err("Update SHA-256 checksum mismatch".to_string())
    }
}

pub fn verify_ed25519_signature(
    bytes: &[u8],
    sig_bytes: &[u8],
    pubkey_hex: &str,
) -> Result<(), String> {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};

    let pk_vec = crate::security::hex_decode(pubkey_hex)
        .ok_or_else(|| "Invalid Ed25519 public key hex".to_string())?;
    let pk_arr: [u8; 32] = pk_vec
        .try_into()
        .map_err(|_| "Ed25519 public key must be 32 bytes".to_string())?;
    let verifying_key = VerifyingKey::from_bytes(&pk_arr)
        .map_err(|e| format!("Invalid Ed25519 public key: {e}"))?;

    let raw_sig: Vec<u8> = if sig_bytes.len() == 64 {
        sig_bytes.to_vec()
    } else {
        let s = std::str::from_utf8(sig_bytes)
            .map_err(|_| "Ed25519 signature must be 64 raw bytes or hex".to_string())?;
        crate::security::hex_decode(s)
            .ok_or_else(|| "Invalid Ed25519 signature hex".to_string())?
    };
    let sig_arr: [u8; 64] = raw_sig
        .try_into()
        .map_err(|_| "Ed25519 signature must be 64 bytes".to_string())?;
    let signature = Signature::from_bytes(&sig_arr);
    verifying_key
        .verify(bytes, &signature)
        .map_err(|_| "Update Ed25519 signature verification failed".to_string())
}

fn url_release_tag(raw: &str) -> Option<&str> {
    let idx = raw.find("/releases/download/")?;
    let rest = &raw[idx + "/releases/download/".len()..];
    rest.split('/').next().filter(|s| !s.is_empty())
}

pub async fn download_and_stage_update_verified(
    http: &reqwest::Client,
    info: &UpdateInfo,
) -> Result<PathBuf, String> {
    let current_ver = env!("CARGO_PKG_VERSION");
    if !is_newer_version(&info.tag, current_ver) || !is_newer_version(&info.version, current_ver) {
        return Err(format!(
            "Refusing downgrade or non-newer update version: {} (current {current_ver})",
            info.tag
        ));
    }
    if parse_semver(&info.tag) != parse_semver(&info.version) {
        return Err(format!(
            "Update tag '{}' does not match version '{}'",
            info.tag, info.version
        ));
    }
    let tag_core = info.tag.trim().trim_start_matches(['v', 'V']);
    let ver_core = info.version.trim().trim_start_matches(['v', 'V']);
    let tag_no_build = tag_core.split('+').next().unwrap_or(tag_core);
    let ver_no_build = ver_core.split('+').next().unwrap_or(ver_core);
    if tag_no_build.contains('-') || ver_no_build.contains('-') {
        return Err("Refusing prerelease update payload".to_string());
    }
    if !is_allowed_release_download(&info.download_url) {
        return Err("Blocked untrusted update download URL".to_string());
    }
    let expected_sha = info
        .expected_sha256
        .as_deref()
        .ok_or_else(|| "Refusing to install update without SHA-256 digest".to_string())?;
    let sig_url = info
        .expected_sig_url
        .as_deref()
        .ok_or_else(|| "Refusing to install update without Ed25519 signature".to_string())?;
    if !is_allowed_release_download(sig_url) {
        return Err("Blocked untrusted update signature URL".to_string());
    }
    let expected_tag = info.tag.trim();
    if url_release_tag(&info.download_url) != Some(expected_tag)
        || url_release_tag(sig_url) != Some(expected_tag)
    {
        return Err("Update URL release tag does not match announced tag".to_string());
    }

    let current_exe =
        std::env::current_exe().map_err(|e| format!("Cannot locate current executable: {e}"))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "Missing executable parent directory".to_string())?;

    let sig_resp = http
        .get(sig_url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("Update signature download failed: {e}"))?;
    let sig_host_ok = sig_resp
        .url()
        .scheme()
        .eq_ignore_ascii_case("https")
        && sig_resp.url().host_str().is_some_and(|h| {
            ALLOWED_REDIRECT_HOSTS
                .iter()
                .any(|allowed| h.eq_ignore_ascii_case(allowed))
        });
    if !sig_host_ok {
        return Err("Blocked signature redirect to untrusted host".to_string());
    }
    let sig_bytes = read_bounded_response(sig_resp, 1024, "Update signature").await?;

    let resp = http
        .get(&info.download_url)
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .map_err(|e| format!("Update download failed: {e}"))?;
    let final_host_ok = resp
        .url()
        .scheme()
        .eq_ignore_ascii_case("https")
        && resp.url().host_str().is_some_and(|h| {
            ALLOWED_REDIRECT_HOSTS
                .iter()
                .any(|allowed| h.eq_ignore_ascii_case(allowed))
        });
    if !final_host_ok {
        return Err("Blocked update redirect to untrusted host".to_string());
    }

    let bytes = read_bounded_response(resp, 64 * 1024 * 1024, "Update binary").await?;
    if bytes.len() < 512 * 1024 || !bytes.starts_with(b"MZ") {
        return Err("Downloaded file is not a valid Windows executable".to_string());
    }
    verify_sha256(&bytes, expected_sha)?;
    verify_ed25519_signature(&bytes, &sig_bytes, RELEASE_ED25519_PUBKEY_HEX)?;

    let rand_tag = crate::security::generate_random_hex(4);
    let new_path = exe_dir.join(format!("ripepear.new.{}.{rand_tag}.exe", std::process::id()));
    let old_path = old_backup_path(&current_exe);
    let current_clone = current_exe.clone();
    let new_clone = new_path.clone();

    tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
        use std::io::Write;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&new_clone)
            .map_err(|e| format!("Failed to create staging update file: {e}"))?;
        if let Err(e) = f.write_all(&bytes).and_then(|()| f.sync_all()) {
            drop(f);
            let _ = fs::remove_file(&new_clone);
            return Err(format!("Failed to write update file: {e}"));
        }
        drop(f);
        if old_path.exists() {
            let _ = fs::remove_file(&old_path);
        }
        fs::rename(&current_clone, &old_path).map_err(|e| {
            let _ = fs::remove_file(&new_clone);
            format!("Failed to stage running executable: {e}")
        })?;
        if let Err(e) = fs::rename(&new_clone, &current_clone) {
            let _ = fs::rename(&old_path, &current_clone);
            let _ = fs::remove_file(&new_clone);
            return Err(format!("Failed to activate new executable: {e}"));
        }
        info!("Staged verified self-update at {:?}", current_clone);
        Ok(current_clone)
    })
    .await
    .map_err(|e| format!("Update task panicked: {e}"))?
}

fn old_backup_path(current_exe: &Path) -> PathBuf {
    let mut name = current_exe
        .file_name()
        .unwrap_or_default()
        .to_os_string();
    name.push(".old");
    current_exe.with_file_name(name)
}

pub fn cleanup_old_executable() {
    if let Ok(exe) = std::env::current_exe() {
        let old = old_backup_path(&exe);
        if old.exists() {
            match fs::remove_file(&old) {
                Ok(()) => debug!("Removed previous executable backup {:?}", old),
                Err(e) => warn!("Could not remove old executable {:?}: {}", old, e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_tags_and_prereleases() {
        assert!(is_newer_version("v0.3.1", "0.3.0"));
        assert!(is_newer_version("v1.0.0", "0.9.9"));
        assert!(!is_newer_version("v0.3.0", "0.3.0"));
        assert!(!is_newer_version("v0.2.9", "0.3.0"));
        assert!(!is_newer_version("0.3.1-rc.1", "0.3.0"));
        assert!(is_newer_version("v0.6.1+win-x64", "0.6.0"));
    }

    #[test]
    fn download_url_allowlist_blocks_untrusted_hosts() {
        assert!(is_allowed_release_download(
            "https://github.com/YaPrivetik/RipePear/releases/download/v0.4.0/ripepear.exe"
        ));
        assert!(!is_allowed_release_download("https://evil.example/ripepear.exe"));
        assert!(!is_allowed_release_download("http://github.com/YaPrivetik/RipePear/releases/download/v0.4.0/ripepear.exe"));
    }

    #[test]
    fn ed25519_verification_rejects_bad_and_accepts_valid_signature() {
        let mut bad_sig = [0u8; 64];
        bad_sig[0] = 1;
        assert!(verify_ed25519_signature(b"hello", &bad_sig, RELEASE_ED25519_PUBKEY_HEX).is_err());
        assert!(verify_ed25519_signature(b"hello", b"not-a-sig", RELEASE_ED25519_PUBKEY_HEX).is_err());
        assert!(verify_ed25519_signature(b"hello", &bad_sig, "deadbeef").is_err());
    }
}
