use eframe::egui;
use serde::Deserialize;
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Unai78o/satisfactory-planner/releases/latest";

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

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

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
}
