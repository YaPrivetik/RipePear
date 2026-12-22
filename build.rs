use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/pear-icon.ico");
    println!("cargo:rerun-if-changed=assets/app.rc");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let rc_path = manifest_dir.join("assets").join("app.rc");
    let ico_path = manifest_dir.join("assets").join("pear-icon.ico");
    if !rc_path.is_file() || !ico_path.is_file() {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap_or_default());
    let res_path = out_dir.join("pear_icon.res");

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        if let Some(rc_exe) = find_rc_exe() {
            let status = Command::new(&rc_exe)
                .arg("/nologo")
                .arg("/fo")
                .arg(&res_path)
                .arg(&rc_path)
                .status();
            if matches!(status, Ok(s) if s.success()) && res_path.is_file() {
                println!("cargo:rustc-link-arg-bins={}", res_path.display());
            } else {
                println!("cargo:warning=rc.exe failed to compile assets/app.rc");
            }
        } else {
            println!("cargo:warning=rc.exe not found; executable icon resource skipped");
        }
    }
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(status) = Command::new("rc.exe").arg("/?").output()
        && (status.status.success() || !status.stdout.is_empty() || !status.stderr.is_empty())
    {
        return Some(PathBuf::from("rc.exe"));
    }

    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default().as_str() {
        "x86" => "x86",
        "aarch64" => "arm64",
        _ => "x64",
    };

    let kits_roots = [
        env::var_os("ProgramFiles(x86)").map(PathBuf::from),
        env::var_os("ProgramFiles").map(PathBuf::from),
    ];

    let mut candidates: Vec<PathBuf> = Vec::new();
    for root in kits_roots.into_iter().flatten() {
        let bin_dir = root.join("Windows Kits").join("10").join("bin");
        if let Ok(entries) = std::fs::read_dir(&bin_dir) {
            for entry in entries.flatten() {
                let path = entry.path().join(arch).join("rc.exe");
                if path.is_file() {
                    candidates.push(path);
                }
            }
        }
        let direct = bin_dir.join(arch).join("rc.exe");
        if direct.is_file() {
            candidates.push(direct);
        }
    }
    candidates.sort_by_key(|a| version_key(a));
    candidates.pop()
}

fn version_key(path: &Path) -> Vec<u64> {
    path.parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(|s| s.split('.').filter_map(|p| p.parse::<u64>().ok()).collect())
        .unwrap_or_default()
}
