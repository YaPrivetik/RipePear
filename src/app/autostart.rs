use std::path::{Path, PathBuf};

use tracing::warn;

fn normalize_autostart_config_dir(dir: &Path) -> Option<PathBuf> {
    if dir.as_os_str().is_empty() {
        return None;
    }
    let abs = std::fs::canonicalize(dir).unwrap_or_else(|_| {
        if dir.is_absolute() {
            dir.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(dir))
                .unwrap_or_else(|_| dir.to_path_buf())
        }
    });
    let raw = abs.to_string_lossy();
    let stripped = strip_verbatim_windows_prefix(raw.as_ref());
    let trimmed = stripped.trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        return None;
    }
    Some(PathBuf::from(trimmed))
}

fn strip_verbatim_windows_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

#[cfg(windows)]
const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
#[cfg(windows)]
const VALUE_NAME: &str = "RipePear";
#[cfg(windows)]
const LEGACY_VALUE_NAME: &str = "PearDesktopRs";

pub fn set_start_at_login(enabled: bool, config_dir: Option<&Path>) {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
            RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
        };
        use windows::core::PCWSTR;

        let subkey_w: Vec<u16> = OsStr::new(RUN_SUBKEY).encode_wide().chain(Some(0)).collect();
        let val_name_w: Vec<u16> = OsStr::new(VALUE_NAME).encode_wide().chain(Some(0)).collect();
        let legacy_name_w: Vec<u16> = OsStr::new(LEGACY_VALUE_NAME)
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut hkey = HKEY::default();

        let status = unsafe {
            if enabled {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(subkey_w.as_ptr()),
                    Some(0),
                    None,
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut hkey,
                    None,
                )
            } else {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(subkey_w.as_ptr()),
                    Some(0),
                    KEY_SET_VALUE,
                    &mut hkey,
                )
            }
        };
        if status.is_err() {
            if enabled {
                warn!("Failed to open/create HKCU Run registry key: {:?}", status);
            }
            return;
        }

        if enabled {
            match std::env::current_exe() {
                Ok(exe) => {
                    let wide_raw: Vec<u16> = exe.as_os_str().encode_wide().collect();
                    let verbatim_unc: [u16; 8] = [
                        b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16,
                        b'U' as u16, b'N' as u16, b'C' as u16, b'\\' as u16,
                    ];
                    let verbatim_prefix: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
                    let normalized: Vec<u16>;
                    let exe_slice = if wide_raw.starts_with(&verbatim_unc) {
                        let mut v = Vec::with_capacity(wide_raw.len().saturating_sub(6));
                        v.push(b'\\' as u16);
                        v.push(b'\\' as u16);
                        v.extend_from_slice(&wide_raw[8..]);
                        normalized = v;
                        &normalized[..]
                    } else if wide_raw.starts_with(&verbatim_prefix) {
                        &wide_raw[4..]
                    } else {
                        &wide_raw[..]
                    };
                    let mut cmd_w = Vec::with_capacity(exe_slice.len() + 32);
                    cmd_w.push(b'"' as u16);
                    cmd_w.extend_from_slice(exe_slice);
                    cmd_w.push(b'"' as u16);
                    if let Some(dir) = config_dir.and_then(normalize_autostart_config_dir) {
                        cmd_w.extend(" --config-dir \"".encode_utf16());
                        cmd_w.extend(dir.as_os_str().encode_wide());
                        cmd_w.push(b'"' as u16);
                    }
                    cmd_w.push(0);

                    let Some(byte_len) = cmd_w.len().checked_mul(2) else {
                        warn!("Autostart path length overflow");
                        unsafe {
                            let _ = RegCloseKey(hkey);
                        }
                        return;
                    };
                    let bytes = unsafe {
                        std::slice::from_raw_parts(cmd_w.as_ptr() as *const u8, byte_len)
                    };
                    let res = unsafe {
                        RegSetValueExW(
                            hkey,
                            PCWSTR(val_name_w.as_ptr()),
                            Some(0),
                            REG_SZ,
                            Some(bytes),
                        )
                    };
                    if res.is_err() {
                        warn!("Failed to set autostart registry value: {:?}", res);
                    } else {
                        let _ = unsafe { RegDeleteValueW(hkey, PCWSTR(legacy_name_w.as_ptr())) };
                    }
                }
                Err(e) => warn!("Failed to resolve current_exe for autostart: {}", e),
            }
        } else {
            let _ = unsafe { RegDeleteValueW(hkey, PCWSTR(val_name_w.as_ptr())) };
            let _ = unsafe { RegDeleteValueW(hkey, PCWSTR(legacy_name_w.as_ptr())) };
        }

        unsafe {
            let _ = RegCloseKey(hkey);
        }
    }

    #[cfg(not(windows))]
    {
        let _ = enabled;
        let _ = config_dir;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbatim_unc_prefix_rewrites_to_unc_share() {
        assert_eq!(
            strip_verbatim_windows_prefix(r"\\?\UNC\server\share\RipePear"),
            r"\\server\share\RipePear"
        );
        assert_eq!(
            strip_verbatim_windows_prefix(r"\\?\C:\Users\me\RipePear"),
            r"C:\Users\me\RipePear"
        );
        assert_eq!(
            strip_verbatim_windows_prefix(r"C:\Users\me\RipePear"),
            r"C:\Users\me\RipePear"
        );
    }
}
