//! App updates: reads a small JSON manifest published with each release and,
//! when the user agrees, downloads and runs the new installer.
//!
//! Manifest (see `update.json` at the repository root; `scripts/make-update-manifest.mjs`
//! fills in the installer's hash and size):
//!
//! ```json
//! {
//!   "version": "0.2.0",
//!   "date": "2026-12-20",
//!   "required": false,
//!   "min_version": "0.1.0",
//!   "notes": { "vi": ["..."], "en": ["..."] },
//!   "platforms": {
//!     "windows-x86_64": { "url": "https://...setup.exe", "sha256": "...", "size": 59000000 }
//!   }
//! }
//! ```
//!
//! An update is required, and the app cannot be used until it is installed,
//! when the manifest says `required`, or when the running version is older
//! than `min_version` (for example after the video sites changed something the
//! old version cannot handle). Otherwise the user may install it later.

use crate::utils::{download_to_file, http_client, ProgressEmitter};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::AppHandle;

/// Where released versions are announced. `ANNNTUBE_UPDATE_URL` replaces it,
/// for testing a release before it is published.
const MANIFEST_URL: &str = "https://raw.githubusercontent.com/HaianCao/AnnnTube/main/update.json";

#[derive(Deserialize)]
struct Manifest {
    version: String,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    min_version: Option<String>,
    #[serde(default)]
    notes: HashMap<String, Vec<String>>,
    #[serde(default)]
    platforms: HashMap<String, PlatformBuild>,
}

#[derive(Deserialize, Clone)]
struct PlatformBuild {
    url: String,
    sha256: String,
    #[serde(default)]
    size: Option<u64>,
}

#[derive(Serialize)]
pub struct UpdateInfo {
    pub current: String,
    pub available: bool,
    pub required: bool,
    pub version: String,
    pub date: Option<String>,
    /// Release notes by language code ("vi", "en").
    pub notes: HashMap<String, Vec<String>>,
    pub size: Option<u64>,
}

/// The manifest key of the build this binary can install.
fn platform_key() -> &'static str {
    if cfg!(all(windows, target_arch = "x86_64")) {
        "windows-x86_64"
    } else if cfg!(all(windows, target_arch = "aarch64")) {
        "windows-aarch64"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// Splits "1.2.3" or "v1.2.3-beta.1" into numbers and whether it is a
/// pre-release. Missing parts count as 0.
fn parse_version(v: &str) -> ([u64; 3], bool) {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let (core, pre) = match v.split_once(['-', '+']) {
        Some((c, rest)) => (c, v[c.len()..].starts_with('-') && !rest.is_empty()),
        None => (v, false),
    };
    let mut parts = [0u64; 3];
    for (slot, p) in parts.iter_mut().zip(core.split('.')) {
        *slot = p.trim().parse().unwrap_or(0);
    }
    (parts, pre)
}

/// Compares two versions; a pre-release comes before its release.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let (na, pa) = parse_version(a);
    let (nb, pb) = parse_version(b);
    na.cmp(&nb).then(pb.cmp(&pa))
}

fn current_version(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

fn fetch_manifest() -> Result<Manifest, String> {
    let url = std::env::var("ANNNTUBE_UPDATE_URL").unwrap_or_else(|_| MANIFEST_URL.to_string());
    let resp = http_client()
        .get(&url)
        .header("Cache-Control", "no-cache")
        .timeout(Duration::from_secs(15))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Không kiểm tra được bản cập nhật ({e})"))?;
    let text = resp.text().map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| format!("Thông tin cập nhật không hợp lệ ({e})"))
}

fn update_info(current: &str, m: &Manifest) -> UpdateInfo {
    let build = m.platforms.get(platform_key());
    let available = build.is_some() && compare_versions(&m.version, current) == Ordering::Greater;
    let below_min = m
        .min_version
        .as_deref()
        .is_some_and(|min| compare_versions(current, min) == Ordering::Less);
    UpdateInfo {
        current: current.to_string(),
        available,
        required: available && (m.required || below_min),
        version: m.version.clone(),
        date: m.date.clone(),
        notes: m.notes.clone(),
        size: build.and_then(|b| b.size),
    }
}

#[tauri::command]
pub async fn check_app_update(app: AppHandle) -> Result<UpdateInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manifest = fetch_manifest()?;
        Ok(update_info(&current_version(&app), &manifest))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn file_sha256(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = std::io::Read::read(&mut file, &mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Checks the build entry before anything is downloaded: only https links
/// (or a test server on this machine), and
/// a well-formed hash, since the file will be run.
fn validate_build(build: &PlatformBuild) -> Result<(), String> {
    // Plain http only for a test server on this machine.
    let url = reqwest::Url::parse(&build.url).map_err(|e| e.to_string())?;
    let local_test = url.scheme() == "http"
        && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
        && url.username().is_empty();
    if url.scheme() != "https" && !local_test {
        return Err("Liên kết bản cập nhật không an toàn (cần https)".into());
    }
    let hash_ok = build.sha256.len() == 64 && build.sha256.chars().all(|c| c.is_ascii_hexdigit());
    if !hash_ok {
        return Err("Thông tin cập nhật thiếu mã kiểm tra sha256".into());
    }
    Ok(())
}

fn download_installer(
    app: &AppHandle,
    version: &str,
    build: &PlatformBuild,
) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("AnnnTube-update");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let safe_version: String = version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .collect();
    let dest = dir.join(format!("AnnnTube_{safe_version}_setup.exe"));

    let mut progress = ProgressEmitter::new(app, "update-download");
    let result = download_to_file(&build.url, &dest, &mut |got, total| {
        progress.update(got, total.or(build.size))
    })
    .and_then(|()| {
        let hash = file_sha256(&dest)?;
        if hash.eq_ignore_ascii_case(&build.sha256) {
            Ok(())
        } else {
            let _ = std::fs::remove_file(&dest);
            Err("File tải về không khớp mã kiểm tra, đã huỷ cài đặt".to_string())
        }
    });
    progress.finish(result.as_ref().err());
    result.map(|()| dest)
}

/// Starts the installer in passive mode: it shows only a progress window,
/// keeps the user's data and relaunches the app when done (`/R`).
#[cfg(windows)]
fn launch_installer(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const ARGS: [&str; 3] = ["/P", "/R", "/UPDATE"];
    match std::process::Command::new(path).args(ARGS).spawn() {
        Ok(_) => Ok(()),
        // ERROR_ELEVATION_REQUIRED: an installer for all users asks for admin
        // rights, which only the shell's launch (`start`) can request.
        Err(e) if e.raw_os_error() == Some(740) => {
            let p = path.to_string_lossy();
            if p.contains('"') {
                return Err("Đường dẫn bộ cài không hợp lệ".into());
            }
            crate::utils::silent_cmd("cmd")
                .raw_arg(format!("/C start \"\" \"{p}\" {}", ARGS.join(" ")))
                .spawn()
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        Err(e) => Err(format!("Không chạy được bộ cài ({e})")),
    }
}

#[cfg(not(windows))]
fn launch_installer(_path: &Path) -> Result<(), String> {
    Err("Tự cập nhật chưa hỗ trợ hệ điều hành này".into())
}

/// Downloads the announced version, checks it, starts its installer and
/// closes the app so the installer can replace its files.
#[tauri::command]
pub async fn install_app_update(app: AppHandle) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Read the manifest again here rather than taking a link from the
        // page, so only what the release announces is ever run.
        let manifest = fetch_manifest()?;
        let info = update_info(&current_version(&app), &manifest);
        if !info.available {
            return Err("Không có bản cập nhật mới".to_string());
        }
        let build = manifest
            .platforms
            .get(platform_key())
            .cloned()
            .ok_or("Chưa có bản cập nhật cho hệ điều hành này")?;
        validate_build(&build)?;
        let installer = download_installer(&app, &manifest.version, &build)?;
        launch_installer(&installer)
    })
    .await
    .map_err(|e| e.to_string())??;

    crate::compress::kill_active_ffmpeg_on_exit();
    let _ = crate::plugins::cancel_download();
    // Let this command answer the page before the app exits.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        handle.exit(0);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(version: &str, required: bool, min: Option<&str>) -> Manifest {
        let mut platforms = HashMap::new();
        platforms.insert(
            platform_key().to_string(),
            PlatformBuild {
                url: "https://example.com/a.exe".into(),
                sha256: "0".repeat(64),
                size: Some(10),
            },
        );
        Manifest {
            version: version.into(),
            date: None,
            required,
            min_version: min.map(String::from),
            notes: HashMap::new(),
            platforms,
        }
    }

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(compare_versions("0.10.0", "0.9.9"), Ordering::Greater);
        assert_eq!(compare_versions("v1.2.3", "1.2.3"), Ordering::Equal);
        assert_eq!(compare_versions("1.2", "1.2.0"), Ordering::Equal);
        assert_eq!(compare_versions("1.2.0-beta.1", "1.2.0"), Ordering::Less);
        assert_eq!(compare_versions("1.2.0+build5", "1.2.0"), Ordering::Equal);
    }

    #[test]
    fn required_follows_flag_and_min_version() {
        let optional = update_info("0.1.0", &manifest("0.2.0", false, None));
        assert!(optional.available && !optional.required);

        let flagged = update_info("0.1.0", &manifest("0.2.0", true, None));
        assert!(flagged.required);

        let too_old = update_info("0.1.0", &manifest("0.3.0", false, Some("0.2.0")));
        assert!(too_old.required);
        let new_enough = update_info("0.2.1", &manifest("0.3.0", false, Some("0.2.0")));
        assert!(new_enough.available && !new_enough.required);

        let same = update_info("0.2.0", &manifest("0.2.0", true, Some("0.3.0")));
        assert!(!same.available && !same.required);
    }

    #[test]
    fn builds_need_https_and_a_hash() {
        let mut b = PlatformBuild {
            url: "https://x/a.exe".into(),
            sha256: "ab".repeat(32),
            size: None,
        };
        assert!(validate_build(&b).is_ok());
        b.url = "http://x/a.exe".into();
        assert!(validate_build(&b).is_err());
        b.url = "http://127.0.0.1:8000/a.exe".into();
        assert!(validate_build(&b).is_ok());
        b.url = "http://127.0.0.1.evil.com/a.exe".into();
        assert!(validate_build(&b).is_err());
        b.url = "http://localhost:@evil.com/a.exe".into();
        assert!(validate_build(&b).is_err());
        b.url = "https://x/a.exe".into();
        b.sha256 = "xyz".into();
        assert!(validate_build(&b).is_err());
    }
}
