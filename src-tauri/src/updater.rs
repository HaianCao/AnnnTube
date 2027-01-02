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
//! The announcement is signed: `signed.payload` holds the manifest above as
//! text and `signed.signature` an Ed25519 signature of it (hex), made with
//! the release key (`scripts/update-key.mjs`). Only the signed payload is
//! read, and only when the signature matches `UPDATE_PUBLIC_KEY`, so whoever
//! can change the file where it is published (or the connection to it) still
//! cannot announce a version, mark one required or point to an installer:
//! the installer's sha256 is part of what is signed. The fields outside
//! `signed` are for versions released before signing.
//!
//! An update is required, and the app cannot be used until it is installed,
//! when the manifest says `required`, or when the running version is older
//! than `min_version` (for example after the video sites changed something the
//! old version cannot handle). Otherwise the user may install it later.

use crate::utils::{download_to_file, http_client, read_limited, ProgressEmitter};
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

/// The Ed25519 public key (hex) of the release key, which signs announcements.
pub(crate) const UPDATE_PUBLIC_KEY: &str =
    "27fa4eb50fe7dd29fe3f34a0e0e82473b4c6278a117599b7851e84f45081a459";

/// Put before the payload when signing, so a signature made by this key for
/// something else can never pass as an announcement.
const SIGNING_CONTEXT: &str = "AnnnTube update manifest v1\n";

#[derive(Deserialize)]
struct Announcement {
    #[serde(default)]
    signed: Option<Signed>,
}

#[derive(Deserialize)]
struct Signed {
    payload: String,
    signature: String,
}

pub(crate) fn hex_bytes<const N: usize>(hex: &str) -> Option<[u8; N]> {
    let hex = hex.trim();
    if hex.len() != N * 2 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// The manifest an announcement carries, if `public_key` signed it.
fn verified_manifest(text: &str, public_key: &str) -> Result<Manifest, String> {
    use ed25519_dalek::{Signature, VerifyingKey};
    let announcement: Announcement =
        serde_json::from_str(text).map_err(|e| err!("update.badInfo", e = e))?;
    let signed = announcement.signed.ok_or_else(|| err!("update.unsigned"))?;
    let key = hex_bytes::<32>(public_key)
        .and_then(|k| VerifyingKey::from_bytes(&k).ok())
        .ok_or_else(|| err!("update.badSignature"))?;
    let signature = hex_bytes::<64>(&signed.signature)
        .map(|s| Signature::from_bytes(&s))
        .ok_or_else(|| err!("update.badSignature"))?;
    let message = format!("{SIGNING_CONTEXT}{}", signed.payload);
    key.verify_strict(message.as_bytes(), &signature)
        .map_err(|_| err!("update.badSignature"))?;
    serde_json::from_str(&signed.payload).map_err(|e| err!("update.badInfo", e = e))
}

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
fn parse_version(v: &str) -> ([u64; 3], &str) {
    let v = v.trim().trim_start_matches(['v', 'V']);
    // Build data ("+5") does not count.
    let v = v.split('+').next().unwrap_or(v);
    let (core, pre) = v.split_once('-').unwrap_or((v, ""));
    let mut parts = [0u64; 3];
    for (slot, p) in parts.iter_mut().zip(core.split('.')) {
        *slot = p.trim().parse().unwrap_or(0);
    }
    (parts, pre)
}

/// Orders two pre-release names ("beta.2" before "beta.10"), part by part;
/// no name is the release itself, which comes last.
fn compare_pre_releases(a: &str, b: &str) -> Ordering {
    if a.is_empty() || b.is_empty() {
        return a.is_empty().cmp(&b.is_empty());
    }
    let (mut a, mut b) = (a.split('.'), b.split('.'));
    loop {
        let order = match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(x), Some(y)) => match (x.parse::<u64>(), y.parse::<u64>()) {
                (Ok(x), Ok(y)) => x.cmp(&y),
                // Numbers come before words.
                (Ok(_), Err(_)) => Ordering::Less,
                (Err(_), Ok(_)) => Ordering::Greater,
                (Err(_), Err(_)) => x.cmp(y),
            },
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

/// Compares two versions; a pre-release comes before its release.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let (na, pa) = parse_version(a);
    let (nb, pb) = parse_version(b);
    na.cmp(&nb).then_with(|| compare_pre_releases(pa, pb))
}

fn current_version(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

/// It names a version and its builds; the notes are the longest part.
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

fn fetch_manifest() -> Result<Manifest, String> {
    let url = std::env::var("ANNNTUBE_UPDATE_URL").unwrap_or_else(|_| MANIFEST_URL.to_string());
    let resp = http_client()
        .get(&url)
        .header("Cache-Control", "no-cache")
        .timeout(Duration::from_secs(15))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| err!("update.check", e = e))?;
    let bytes = read_limited(resp, MAX_MANIFEST_BYTES).map_err(|e| err!("update.check", e = e))?;
    verified_manifest(&String::from_utf8_lossy(&bytes), UPDATE_PUBLIC_KEY)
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
    let https = reqwest::Url::parse(&build.url)
        .map_err(|e| e.to_string())?
        .scheme()
        == "https";
    if !https && !crate::utils::is_local_http(&build.url) {
        return Err(err!("update.insecure"));
    }
    let hash_ok = build.sha256.len() == 64 && build.sha256.chars().all(|c| c.is_ascii_hexdigit());
    if !hash_ok {
        return Err(err!("update.noHash"));
    }
    Ok(())
}

fn installer_dir() -> PathBuf {
    std::env::temp_dir().join("AnnnTube-update")
}

/// Removes the installer an update left. It opens the app again before it ends,
/// so for a while it may still be running.
pub fn remove_old_installer() {
    let dir = installer_dir();
    crate::cleanup::retry(20, Duration::from_secs(3), || {
        !dir.exists() || std::fs::remove_dir_all(&dir).is_ok()
    });
}

fn download_installer(
    app: &AppHandle,
    version: &str,
    build: &PlatformBuild,
) -> Result<PathBuf, String> {
    let dir = installer_dir();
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
            Err(err!("update.hashMismatch"))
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
                return Err(err!("update.badPath"));
            }
            crate::utils::silent_cmd("cmd")
                .raw_arg(format!("/C start \"\" \"{p}\" {}", ARGS.join(" ")))
                .spawn()
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        Err(e) => Err(err!("update.launch", e = e)),
    }
}

#[cfg(not(windows))]
fn launch_installer(_path: &Path) -> Result<(), String> {
    Err(err!("update.unsupported"))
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
            return Err(err!("update.none"));
        }
        let build = manifest
            .platforms
            .get(platform_key())
            .cloned()
            .ok_or_else(|| err!("update.noBuild"))?;
        validate_build(&build)?;
        let installer = download_installer(&app, &manifest.version, &build)?;
        launch_installer(&installer)
    })
    .await
    .map_err(|e| e.to_string())??;

    crate::compress::kill_active_ffmpeg_on_exit();
    let _ = crate::plugins::cancel_download(None);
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

    /// A key pair made for these tests only (RFC 8032, test 1).
    const TEST_SECRET: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
    const TEST_PUBLIC: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";

    fn sign(payload: &str) -> String {
        use ed25519_dalek::{Signer, SigningKey};
        let key = SigningKey::from_bytes(&hex_bytes::<32>(TEST_SECRET).unwrap());
        let sig = key.sign(format!("{SIGNING_CONTEXT}{payload}").as_bytes());
        sig.to_bytes().iter().map(|b| format!("{b:02x}")).collect()
    }

    fn announcement(payload: &str, signature: &str) -> String {
        serde_json::json!({
            "version": "9.9.9",
            "signed": { "payload": payload, "signature": signature },
        })
        .to_string()
    }

    #[test]
    fn only_a_signed_announcement_is_read() {
        let payload = r#"{"version":"0.3.0","required":true,"platforms":{}}"#;
        let good = announcement(payload, &sign(payload));
        let m = verified_manifest(&good, TEST_PUBLIC).expect("signed by the key");
        assert_eq!(m.version, "0.3.0");
        assert!(m.required);

        let code = |r: Result<Manifest, String>| crate::errors::code_of(&r.err().unwrap());
        // Unsigned, as before signing: the top-level fields are not trusted.
        assert_eq!(
            code(verified_manifest(
                r#"{"version":"9.9.9","platforms":{}}"#,
                TEST_PUBLIC
            ))
            .as_deref(),
            Some("update.unsigned")
        );
        // The payload changed after signing, a signature by another key, a
        // signature of something else, or one that is not hex.
        let changed = payload.replace("0.3.0", "0.4.0");
        for bad in [
            announcement(&changed, &sign(payload)),
            announcement(payload, &sign(&changed)),
            announcement(payload, &"0".repeat(128)),
            announcement(payload, "zz"),
        ] {
            assert_eq!(
                code(verified_manifest(&bad, TEST_PUBLIC)).as_deref(),
                Some("update.badSignature")
            );
        }
        // Signed by the test key, which is not the release key.
        assert_eq!(
            code(verified_manifest(&good, UPDATE_PUBLIC_KEY)).as_deref(),
            Some("update.badSignature")
        );
    }

    #[test]
    fn the_published_announcement_is_signed_by_the_release_key() {
        let text = include_str!("../../update.json");
        verified_manifest(text, UPDATE_PUBLIC_KEY)
            .expect("update.json is signed by the release key");
    }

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
        assert_eq!(compare_versions("1.2.0", "1.2.0-beta.1"), Ordering::Greater);
        assert_eq!(compare_versions("1.2.0+build5", "1.2.0"), Ordering::Equal);
        for (older, newer) in [
            ("1.0.0-beta.1", "1.0.0-beta.2"),
            ("1.0.0-beta.2", "1.0.0-beta.10"),
            ("1.0.0-alpha.9", "1.0.0-beta.1"),
            ("1.0.0-beta", "1.0.0-beta.1"),
        ] {
            assert_eq!(compare_versions(older, newer), Ordering::Less);
        }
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
