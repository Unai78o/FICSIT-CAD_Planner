use eframe::egui;
use serde::Deserialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Unai78o/satisfactory-planner/releases/latest";

const STAGING_PREFIX: &str = ".update_staging_";

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub title: String,
    pub notes: String,
    pub release_url: String,
    pub download_url: Option<String>,
}

#[derive(Debug, Clone)]
pub enum UpdateCheckResult {
    UpToDate,
    UpdateAvailable(UpdateInfo),
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum UpdateInstallEvent {
    Stage(String),
    Restarting,
    Failed(String),
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    body: String,
    html_url: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

pub fn parse_release_json(json: &str, current_version: &str) -> UpdateCheckResult {
    let rel: GitHubRelease = match serde_json::from_str(json) {
        Ok(r) => r,
        Err(e) => return UpdateCheckResult::Failed(format!("Invalid release metadata: {e}")),
    };

    if !is_newer_version(current_version, &rel.tag_name) {
        return UpdateCheckResult::UpToDate;
    }

    let download_url = rel
        .assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with(".zip"))
        .or_else(|| rel.assets.first())
        .map(|a| a.browser_download_url.clone());

    let clean_ver = rel.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
    let title = if rel.name.trim().is_empty() {
        format!("Version {}", clean_ver)
    } else {
        rel.name
    };

    UpdateCheckResult::UpdateAvailable(UpdateInfo {
        version: clean_ver,
        title,
        notes: rel.body,
        release_url: rel.html_url,
        download_url,
    })
}

fn configure_hidden(cmd: &mut Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

fn fetch_latest_release() -> UpdateCheckResult {
    let curl_bin = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut cmd = Command::new(curl_bin);
    cmd.args([
        "-fsSL",
        "-m",
        "6",
        "-H",
        "Accept: application/vnd.github+json",
        "-H",
        "User-Agent: ficsit-cad-updater",
        LATEST_RELEASE_API,
    ]);
    configure_hidden(&mut cmd);

    let output = match cmd.output() {
        Ok(out) => out,
        Err(e) => return UpdateCheckResult::Failed(format!("Could not run curl: {e}")),
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        return UpdateCheckResult::Failed(if msg.is_empty() {
            format!("Update check failed (status {})", output.status)
        } else {
            msg.to_string()
        });
    }

    let body = String::from_utf8_lossy(&output.stdout);
    parse_release_json(&body, CURRENT_VERSION)
}

pub fn spawn_update_check(ctx: egui::Context) -> Receiver<UpdateCheckResult> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let res = fetch_latest_release();
        let _ = tx.send(res);
        ctx.request_repaint();
    });
    rx
}

fn old_backup_path(exe_path: &Path) -> PathBuf {
    let mut name = exe_path
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_else(|| "satisfactory-planner.exe".into());
    name.push(".old");
    exe_path.with_file_name(name)
}

/// Cleans up leftover `.old` executable backups and staging directories from a previous self-update.
pub fn cleanup_old_update_artifacts() {
    let Ok(current_exe) = std::env::current_exe() else {
        return;
    };
    let Some(exe_dir) = current_exe.parent().map(Path::to_path_buf) else {
        return;
    };
    let backup = old_backup_path(&current_exe);

    let has_backup = backup.exists();
    let stale_dirs: Vec<PathBuf> = fs::read_dir(&exe_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(STAGING_PREFIX))
        })
        .collect();

    if !has_backup && stale_dirs.is_empty() {
        return;
    }

    let _ = thread::Builder::new()
        .name("update-cleanup".to_string())
        .spawn(move || {
            for dir in stale_dirs {
                let _ = fs::remove_dir_all(dir);
            }
            if has_backup {
                // The previous process may still be shutting down for a few hundred milliseconds.
                for _ in 0..12 {
                    if fs::remove_file(&backup).is_ok() || !backup.exists() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(250));
                }
            }
        });
}

fn download_file(url: &str, dest: &Path) -> Result<(), String> {
    let curl_bin = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut cmd = Command::new(curl_bin);
    cmd.args([
        "-fsSL",
        "--max-time",
        "90",
        "-H",
        "User-Agent: ficsit-cad-updater",
        "-o",
    ])
    .arg(dest)
    .arg(url);
    configure_hidden(&mut cmd);

    let output = cmd
        .output()
        .map_err(|e| format!("Failed to run curl for download: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        return Err(if msg.is_empty() {
            format!("Download failed (exit status {})", output.status)
        } else {
            format!("Download failed: {msg}")
        });
    }
    Ok(())
}

fn extract_zip(zip_path: &Path, extract_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(extract_dir)
        .map_err(|e| format!("Could not create extract folder: {e}"))?;

    // Primary: Windows 10/11 built-in bsdtar (`tar.exe -xf archive.zip -C dir`)
    let tar_bin = if cfg!(windows) { "tar.exe" } else { "tar" };
    let mut tar_cmd = Command::new(tar_bin);
    tar_cmd.arg("-xf").arg(zip_path).arg("-C").arg(extract_dir);
    configure_hidden(&mut tar_cmd);

    if let Ok(out) = tar_cmd.output() {
        if out.status.success() {
            return Ok(());
        }
    }

    // Fallback on Windows: PowerShell Expand-Archive
    #[cfg(windows)]
    {
        let mut ps = Command::new("powershell.exe");
        let zip_esc = zip_path.to_string_lossy().replace('\'', "''");
        let dst_esc = extract_dir.to_string_lossy().replace('\'', "''");
        ps.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("Expand-Archive -LiteralPath '{zip_esc}' -DestinationPath '{dst_esc}' -Force"),
        ]);
        configure_hidden(&mut ps);
        let out = ps
            .output()
            .map_err(|e| format!("Could not extract update archive: {e}"))?;
        if out.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Failed to extract update ZIP: {}", stderr.trim()));
    }

    #[cfg(not(windows))]
    {
        let mut unzip = Command::new("unzip");
        unzip.arg("-o").arg(zip_path).arg("-d").arg(extract_dir);
        let out = unzip
            .output()
            .map_err(|e| format!("Could not extract update archive: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err("Failed to extract update ZIP".to_string())
        }
    }
}

fn find_extracted_exe(dir: &Path, expected_name: &str) -> Option<PathBuf> {
    find_extracted_file(dir, expected_name, 0).or_else(|| {
        if cfg!(windows) {
            find_first_exe(dir, 0)
        } else {
            None
        }
    })
}

fn find_extracted_file(dir: &Path, expected_name: &str, depth: usize) -> Option<PathBuf> {
    if depth > 2 {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.eq_ignore_ascii_case(expected_name) {
                    return Some(path);
                }
            }
        } else if path.is_dir() {
            subdirs.push(path);
        }
    }
    for sub in subdirs {
        if let Some(found) = find_extracted_file(&sub, expected_name, depth + 1) {
            return Some(found);
        }
    }
    None
}

fn find_first_exe(dir: &Path, depth: usize) -> Option<PathBuf> {
    if depth > 2 {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            return Some(path);
        } else if path.is_dir() {
            subdirs.push(path);
        }
    }
    for sub in subdirs {
        if let Some(found) = find_first_exe(&sub, depth + 1) {
            return Some(found);
        }
    }
    None
}

fn validate_binary(path: &Path) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|e| format!("Cannot read downloaded binary: {e}"))?;
    if meta.len() < 64 * 1024 {
        return Err(format!(
            "Downloaded binary is unexpectedly small ({} bytes)",
            meta.len()
        ));
    }
    let mut f = fs::File::open(path).map_err(|e| format!("Cannot open downloaded binary: {e}"))?;
    let mut magic = [0u8; 2];
    f.read_exact(&mut magic)
        .map_err(|e| format!("Cannot inspect binary header: {e}"))?;
    #[cfg(windows)]
    if &magic != b"MZ" {
        return Err("Downloaded file is not a valid Windows executable".to_string());
    }
    Ok(())
}

/// Atomically swaps `current_exe` with `new_exe`, keeping `current_exe.old` so Windows
/// allows replacing a running binary and rolling back on any failure.
fn replace_executable_atomically(current_exe: &Path, new_exe: &Path) -> Result<PathBuf, String> {
    let backup_exe = old_backup_path(current_exe);
    if backup_exe.exists() {
        fs::remove_file(&backup_exe)
            .map_err(|e| format!("Could not clear previous backup {}: {e}", backup_exe.display()))?;
    }

    fs::rename(current_exe, &backup_exe)
        .map_err(|e| format!("Could not move running executable aside: {e}"))?;

    let install_res = fs::rename(new_exe, current_exe).or_else(|_| {
        fs::copy(new_exe, current_exe).map(|_| ())
    });

    if let Err(e) = install_res {
        let _ = fs::rename(&backup_exe, current_exe);
        return Err(format!("Could not install new executable (rolled back): {e}"));
    }

    Ok(backup_exe)
}

fn perform_self_update(
    download_url: &str,
    version: &str,
    emit: impl Fn(UpdateInstallEvent),
) -> Result<(), String> {
    let current_exe =
        std::env::current_exe().map_err(|e| format!("Could not locate current executable: {e}"))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "Could not determine application folder".to_string())?;
    let exe_name = current_exe
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("satisfactory-planner.exe")
        .to_string();

    let staging_dir = exe_dir.join(format!("{STAGING_PREFIX}{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging_dir);
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("No write permission in app folder ({}): {e}", exe_dir.display()))?;

    let result = (|| -> Result<(), String> {
        let is_zip = download_url.to_ascii_lowercase().ends_with(".zip");
        let zip_path = staging_dir.join(if is_zip { "update.zip" } else { &exe_name });

        emit(UpdateInstallEvent::Stage(format!(
            "Downloading v{version}..."
        )));
        download_file(download_url, &zip_path)?;

        let (new_exe_path, extract_dir_opt) = if is_zip {
            emit(UpdateInstallEvent::Stage(
                "Extracting update package...".to_string(),
            ));
            let extract_dir = staging_dir.join("extracted");
            extract_zip(&zip_path, &extract_dir)?;
            let found = find_extracted_exe(&extract_dir, &exe_name).ok_or_else(|| {
                format!("Update ZIP did not contain {exe_name}")
            })?;
            (found, Some(extract_dir))
        } else {
            (zip_path, None)
        };

        validate_binary(&new_exe_path)?;

        emit(UpdateInstallEvent::Stage(
            "Installing update & restarting...".to_string(),
        ));
        let backup_exe = replace_executable_atomically(&current_exe, &new_exe_path)?;

        // Update README.md alongside the exe if included (best-effort).
        if let Some(extract_dir) = &extract_dir_opt {
            if let Some(readme) = find_extracted_file(extract_dir, "README.md", 0) {
                let _ = fs::copy(readme, exe_dir.join("README.md"));
            }
        }

        // Launch the newly installed executable cleanly.
        let spawn_res = Command::new(&current_exe).current_dir(exe_dir).spawn();
        if let Err(e) = spawn_res {
            let _ = fs::remove_file(&current_exe);
            let _ = fs::rename(&backup_exe, &current_exe);
            return Err(format!("Failed to launch updated app (rolled back): {e}"));
        }

        Ok(())
    })();

    let _ = fs::remove_dir_all(&staging_dir);
    result
}

/// Downloads, extracts, atomically swaps the executable, and spawns the new version.
pub fn spawn_self_update(
    download_url: String,
    version: String,
    ctx: egui::Context,
) -> Receiver<UpdateInstallEvent> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let emit = |ev: UpdateInstallEvent| {
            let _ = tx.send(ev);
            ctx.request_repaint();
        };
        match perform_self_update(&download_url, &version, emit) {
            Ok(()) => {
                let _ = tx.send(UpdateInstallEvent::Restarting);
                ctx.request_repaint();
            }
            Err(err) => {
                let _ = tx.send(UpdateInstallEvent::Failed(err));
                ctx.request_repaint();
            }
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_comparison() {
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.2.0", "0.2.1"));
        assert!(is_newer_version("0.9.5", "v0.10.0"));
        assert!(!is_newer_version("0.2.0", "v0.2.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        assert!(!is_newer_version("1.0.0", "v0.99.99"));
        assert!(is_newer_version("0.2.0-beta", "v0.2.1"));
    }

    #[test]
    fn test_parse_release_json() {
        let sample = r#"{
            "tag_name": "v0.3.0",
            "name": "v0.3.0 - More Recipes",
            "body": "- Added Oil & Plastic\n- Fixed minor layout spacing",
            "html_url": "https://github.com/Unai78o/satisfactory-planner/releases/tag/v0.3.0",
            "assets": [
                {
                    "name": "satisfactory-planner-v0.3.0-win64-portable.zip",
                    "browser_download_url": "https://github.com/Unai78o/satisfactory-planner/releases/download/v0.3.0/satisfactory-planner-v0.3.0-win64-portable.zip"
                }
            ]
        }"#;

        match parse_release_json(sample, "0.2.0") {
            UpdateCheckResult::UpdateAvailable(info) => {
                assert_eq!(info.version, "0.3.0");
                assert_eq!(info.title, "v0.3.0 - More Recipes");
                assert!(info.download_url.is_some());
            }
            other => panic!("Expected UpdateAvailable, got {:?}", other),
        }

        match parse_release_json(sample, "0.3.0") {
            UpdateCheckResult::UpToDate => {}
            other => panic!("Expected UpToDate, got {:?}", other),
        }
    }

    #[test]
    fn test_validate_binary_and_atomic_replace() {
        let dir = std::env::temp_dir().join(format!("ficsit_upd_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let cur = dir.join("satisfactory-planner.exe");
        let new_ok = dir.join("new.exe");
        let bad_html = dir.join("bad.exe");

        let mut old_bytes = vec![0u8; 70 * 1024];
        old_bytes[0] = b'M';
        old_bytes[1] = b'Z';
        old_bytes[2] = 1;
        fs::write(&cur, &old_bytes).unwrap();

        let mut new_bytes = vec![0u8; 70 * 1024];
        new_bytes[0] = b'M';
        new_bytes[1] = b'Z';
        new_bytes[2] = 2;
        fs::write(&new_ok, &new_bytes).unwrap();

        fs::write(&bad_html, b"<html>404 Not Found</html>").unwrap();

        assert!(validate_binary(&new_ok).is_ok());
        assert!(validate_binary(&bad_html).is_err());

        // Atomic swap succeeds and creates .old backup
        let backup = replace_executable_atomically(&cur, &new_ok).unwrap();
        assert_eq!(fs::read(&cur).unwrap()[2], 2);
        assert_eq!(fs::read(&backup).unwrap()[2], 1);

        // Rollback restores current_exe if replacement source is missing
        let missing = dir.join("does_not_exist.exe");
        assert!(replace_executable_atomically(&cur, &missing).is_err());
        assert_eq!(fs::read(&cur).unwrap()[2], 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_find_extracted_exe_nested() {
        let dir = std::env::temp_dir().join(format!("ficsit_find_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let nested = dir.join("release");
        fs::create_dir_all(&nested).unwrap();
        let target = nested.join("satisfactory-planner.exe");
        fs::write(&target, b"MZ").unwrap();

        let found = find_extracted_exe(&dir, "satisfactory-planner.exe");
        assert_eq!(found.as_deref(), Some(target.as_path()));

        let _ = fs::remove_dir_all(&dir);
    }
}
