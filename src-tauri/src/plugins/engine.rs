//! The yt-dlp engine: where it is, installing and updating it.

use super::*;

pub(super) fn engine_bin_name() -> &'static str {
    #[cfg(windows)]
    {
        "yt-dlp.exe"
    }
    #[cfg(not(windows))]
    {
        "yt-dlp"
    }
}

pub(super) fn app_engine_path(app: &AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("bin");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(engine_bin_name())
}

/// yt-dlp for Windows also comes unpacked, as a folder. The single file unpacks
/// itself anew each time it starts, which takes seconds. Each version gets a
/// folder of its own, `yt-dlp-<time>`: one in use can be neither replaced nor
/// renamed. A folder has that name only once it is complete.
const UNPACKED: &str = "yt-dlp-";
const UNPACKING: &str = "unpacking-";
const UNPACKED_ASSET: &str = "yt-dlp_win.zip";

/// The unpacked versions in `bin`, newest first.
fn unpacked_engines(bin: &Path) -> Vec<PathBuf> {
    let mut found: Vec<(u64, PathBuf)> = std::fs::read_dir(bin)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let at = e
                .file_name()
                .to_str()?
                .strip_prefix(UNPACKED)?
                .parse()
                .ok()?;
            Some((at, e.path()))
        })
        .collect();
    found.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    found.into_iter().map(|(_, dir)| dir).collect()
}

fn unpacked_engine(bin: &Path) -> Option<PathBuf> {
    unpacked_engines(bin)
        .into_iter()
        .map(|dir| dir.join(engine_bin_name()))
        .find(|exe| exe.is_file())
}

/// Deletes what the newest unpacked version replaces, as far as nothing runs
/// from it, and what was being unpacked when the app was closed. Under
/// `engine_lock`, as nothing is unpacked then.
fn remove_replaced_engines(bin: &Path) {
    for left in std::fs::read_dir(bin).into_iter().flatten().flatten() {
        if left.file_name().to_string_lossy().starts_with(UNPACKING) {
            let _ = std::fs::remove_dir_all(left.path());
        }
    }
    let zip = bin.join(UNPACKED_ASSET);
    let _ = std::fs::remove_file(zip.with_extension("download"));
    let _ = std::fs::remove_file(zip);
    let Some(current) = unpacked_engine(bin) else {
        return;
    };
    for dir in unpacked_engines(bin) {
        // The program first: while it runs it cannot be deleted, and then its
        // folder has to stay whole.
        if !current.starts_with(&dir) && std::fs::remove_file(dir.join(engine_bin_name())).is_ok() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
    let _ = std::fs::remove_file(bin.join(engine_bin_name()));
}

/// Unpacks `zip` into a new folder of `bin`.
fn unpack_engine(zip: &Path, bin: &Path) -> Result<(), String> {
    let at = crate::utils::now_ms();
    let part = bin.join(format!("{UNPACKING}{at}"));
    let result = (|| {
        std::fs::create_dir_all(&part).map_err(|e| e.to_string())?;
        // Part of Windows 10 and later; by its full path, so that no other
        // program of that name runs.
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let mut cmd = silent_cmd(Path::new(&root).join("System32").join("tar.exe"));
        cmd.arg("-xf").arg(zip).arg("-C").arg(&part);
        let out = run_output_with_timeout(cmd, Duration::from_secs(120))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        if !part.join(engine_bin_name()).is_file() {
            return Err(format!("no {} in the archive", engine_bin_name()));
        }
        let done = bin.join(format!("{UNPACKED}{at}"));
        // A virus scanner may still be reading the new files.
        for _ in 0..20 {
            if std::fs::rename(&part, &done).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        std::fs::rename(&part, &done).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&part);
    }
    result
}

fn asset_url(name: &str) -> String {
    format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{name}")
}

/// The sha256 of the file `name` in the list yt-dlp publishes with a release.
fn listed_sha256<'a>(list: &'a str, name: &str) -> Option<&'a str> {
    list.lines().find_map(|line| {
        let (hash, of) = line.split_once(char::is_whitespace)?;
        (of.trim_start_matches([' ', '*']).trim_end() == name).then_some(hash)
    })
}

/// Downloads the file `name` of the newest yt-dlp, if it is the one its makers
/// list.
fn download_asset(
    name: &str,
    dest: &Path,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), String> {
    let list = crate::utils::http_client()
        .get(asset_url("SHA2-256SUMS"))
        .timeout(Duration::from_secs(15))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())
        .and_then(|r| crate::utils::read_limited(r, 64 * 1024))?;
    let list = String::from_utf8_lossy(&list);
    let sha256 = listed_sha256(&list, name).ok_or_else(|| err!("update.hashMismatch"))?;
    crate::utils::download_to_file(&asset_url(name), dest, sha256, on_progress)
}

fn download_unpacked(
    app: &AppHandle,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), String> {
    let single = app_engine_path(app);
    let bin = single.parent().ok_or("no folder")?;
    let zip = bin.join(UNPACKED_ASSET);
    let result =
        download_asset(UNPACKED_ASSET, &zip, on_progress).and_then(|()| unpack_engine(&zip, bin));
    let _ = std::fs::remove_file(&zip);
    result?;
    remove_replaced_engines(bin);
    Ok(())
}

/// Gets the unpacked version for someone who has the single file, which goes
/// on working meanwhile and if this fails.
fn unpack_in_background(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let _guard = engine_lock();
        let single = app_engine_path(&app);
        if single.parent().and_then(unpacked_engine).is_none() {
            if let Err(e) = download_unpacked(&app, &mut |_, _| {}) {
                eprintln!("[engine] the unpacked yt-dlp: {e}");
            }
        }
    });
}

pub fn ytdlp_path(app: &AppHandle) -> PathBuf {
    let local = app_engine_path(app);
    if let Some(unpacked) = local.parent().and_then(unpacked_engine) {
        return unpacked;
    }
    if local.exists() {
        return local;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sidecar = dir.join(engine_bin_name());
            if sidecar.exists() {
                return sidecar;
            }
        }
    }
    PathBuf::from("yt-dlp")
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn plugin_engine_status(app: AppHandle) -> EngineStatus {
    let bin = ytdlp_path(&app);
    let (mut cmd, _temp) = engine_cmd(&bin);
    let out = cmd
        .arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    match out {
        Ok(o) if o.status.success() => EngineStatus {
            installed: true,
            version: Some(String::from_utf8_lossy(&o.stdout).trim().to_string()),
            path: bin.to_string_lossy().to_string(),
        },
        _ => EngineStatus {
            installed: false,
            version: None,
            path: bin.to_string_lossy().to_string(),
        },
    }
}

/// Held while the engine file is written or replaced. Without it a first-run
/// download started by Home and one started by pressing play wrote the same
/// temp file at once, leaving a broken `yt-dlp.exe`.
pub(super) static ENGINE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn engine_lock() -> std::sync::MutexGuard<'static, ()> {
    ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The yt-dlp build that runs by itself. The plain `yt-dlp` file needs Python,
/// which a Linux machine may not have in a recent enough version.
fn engine_asset() -> &'static str {
    if cfg!(windows) {
        "yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else if cfg!(target_arch = "aarch64") {
        "yt-dlp_linux_aarch64"
    } else {
        "yt-dlp_linux"
    }
}

/// Downloads the official yt-dlp build into the app's data folder. Callers
/// hold `engine_lock`.
pub(super) fn download_engine(app: &AppHandle) -> Result<(), String> {
    let dest = app_engine_path(app);
    crate::utils::remove_stale_copies(&dest);
    let mut progress = crate::utils::ProgressEmitter::new(app, "engine-download");
    if cfg!(windows) {
        match download_unpacked(app, &mut |got, total| progress.update(got, total)) {
            Ok(()) => {
                progress.finish(None);
                return Ok(());
            }
            // The single file needs no unpacking by the app.
            Err(e) => eprintln!("[engine] the unpacked yt-dlp: {e}"),
        }
    }
    let result = download_asset(engine_asset(), &dest, &mut |got, total| {
        progress.update(got, total)
    });
    progress.finish(result.as_ref().err());
    result.map_err(|e| err!("engine.download", e = e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&dest) {
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(&dest, perms);
        }
    }
    Ok(())
}

/// Makes sure a yt-dlp that runs is there before searching, recommending,
/// resolving or downloading.
///
/// The installer ships ffmpeg but not yt-dlp. Before this, only pressing play
/// fetched it, so on a fresh install Home had no recommendations and every
/// search failed with "program not found" until the engine was installed by
/// hand in Extensions. Calls wait on one lock so a burst of requests downloads
/// it once, and a working engine is remembered for the rest of the run.
pub(super) async fn ensure_engine(app: &AppHandle) -> Result<(), String> {
    static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if READY.load(std::sync::atomic::Ordering::Relaxed)
        || !crate::platform::capabilities().external_engine
    {
        return Ok(());
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = engine_lock();
        if READY.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(());
        }
        // Copies set aside last run while they were running are free by now.
        let single = app_engine_path(&app);
        crate::utils::remove_stale_copies(&single);
        if let Some(bin) = single.parent() {
            remove_replaced_engines(bin);
        }
        // One the app downloaded is whole once it is there. Only another
        // one, found on the computer, is tried first: that takes seconds.
        let own = ytdlp_path(&app).is_absolute();
        if !own && !plugin_engine_status(app.clone()).installed {
            download_engine(&app)?;
        }
        if cfg!(windows) && single.is_file() {
            unpack_in_background(&app);
        }
        READY.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn install_ytdlp_engine(app: AppHandle) -> Result<EngineStatus, String> {
    crate::platform::require(crate::platform::capabilities().external_engine, "engine")?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = engine_lock();
        download_engine(&app)?;
        Ok(plugin_engine_status(app))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The version of the newest release: the page of the latest one leads to its own.
fn latest_version() -> Option<String> {
    let resp = crate::utils::http_client()
        .get("https://github.com/yt-dlp/yt-dlp/releases/latest")
        .timeout(Duration::from_secs(15))
        .send()
        .ok()?;
    let (_, tag) = resp.url().path().split_once("/releases/tag/")?;
    Some(tag.to_string())
}

#[tauri::command]
pub async fn update_ytdlp_engine(app: AppHandle) -> Result<EngineStatus, String> {
    crate::platform::require(crate::platform::capabilities().external_engine, "engine")?;
    tauri::async_runtime::spawn_blocking(move || {
        // yt-dlp downloads its new version itself and reports no byte counts,
        // so the corner note only shows that it is working.
        let _guard = engine_lock();
        let mut progress = crate::utils::ProgressEmitter::new(&app, "engine-update");
        progress.update(0, None);
        let bin = ytdlp_path(&app);
        if app_engine_path(&app)
            .parent()
            .is_some_and(|dir| bin.starts_with(dir) && unpacked_engine(dir).is_some())
        {
            // An unpacked yt-dlp does not update itself.
            let now = plugin_engine_status(app.clone());
            let result = if now.version.is_some() && now.version == latest_version() {
                Ok(())
            } else {
                download_unpacked(&app, &mut |got, total| progress.update(got, total))
                    .map_err(|e| err!("engine.update", e = e))
            };
            progress.finish(result.as_ref().err());
            result?;
            return Ok(plugin_engine_status(app));
        }
        let (mut cmd, _temp) = engine_cmd(&bin);
        let result = cmd
            .arg("-U")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| err!("engine.update", e = e))
            .and_then(|st| {
                if st.success() {
                    Ok(())
                } else {
                    Err(err!("engine.updateFailed"))
                }
            });
        progress.finish(result.as_ref().err());
        result?;
        Ok(plugin_engine_status(app))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_the_checksum_listed_under_its_own_name() {
        let list = "aa11  yt-dlp\nbb22  yt-dlp.exe\r\ncc33 *yt-dlp_win.zip\n";
        assert_eq!(listed_sha256(list, "yt-dlp"), Some("aa11"));
        assert_eq!(listed_sha256(list, "yt-dlp.exe"), Some("bb22"));
        assert_eq!(listed_sha256(list, "yt-dlp_win.zip"), Some("cc33"));
        assert_eq!(listed_sha256(list, "yt-dlp_macos"), None);
    }

    #[test]
    fn the_newest_unpacked_version_is_used_and_the_others_go() {
        let bin = std::env::temp_dir().join(format!("annntube-engine-{}", now_ms()));
        let put = |dir: &str| {
            std::fs::create_dir_all(bin.join(dir)).unwrap();
            std::fs::write(bin.join(dir).join(engine_bin_name()), "x").unwrap();
        };
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(engine_bin_name()), "x").unwrap();
        assert_eq!(unpacked_engine(&bin), None);
        remove_replaced_engines(&bin);
        assert!(bin.join(engine_bin_name()).exists(), "nothing replaces it");

        put("yt-dlp-900");
        put("yt-dlp-1000");
        put("unpacking-2000");
        // One whose program is gone, deleted by a virus scanner say.
        std::fs::create_dir_all(bin.join("yt-dlp-3000")).unwrap();
        let newest = bin.join("yt-dlp-1000").join(engine_bin_name());
        assert_eq!(unpacked_engine(&bin), Some(newest.clone()));
        remove_replaced_engines(&bin);
        assert!(newest.exists());
        assert!(!bin.join("yt-dlp-900").exists());
        assert!(!bin.join("unpacking-2000").exists());
        assert!(!bin.join(engine_bin_name()).exists());
        std::fs::remove_dir_all(bin).unwrap();
    }

    #[test]
    #[cfg(windows)]
    fn an_archive_is_unpacked_whole_or_not_at_all() {
        let bin = std::env::temp_dir().join(format!("annntube-unpack-{}", now_ms()));
        std::fs::create_dir_all(bin.join("src/_internal")).unwrap();
        std::fs::write(bin.join("src/yt-dlp.exe"), "x").unwrap();
        std::fs::write(bin.join("src/_internal/a.dll"), "y").unwrap();
        let pack = |name: &str, what: &str| {
            let ok = std::process::Command::new("C:\\Windows\\System32\\tar.exe")
                .args(["-a", "-cf"])
                .arg(bin.join(name))
                .arg("-C")
                .arg(bin.join("src"))
                .arg(what)
                .status()
                .unwrap()
                .success();
            assert!(ok);
            bin.join(name)
        };
        let without = pack("no.zip", "_internal");
        assert!(unpack_engine(&without, &bin).is_err());
        assert_eq!(unpacked_engine(&bin), None);
        unpack_engine(&pack("all.zip", "."), &bin).unwrap();
        let exe = unpacked_engine(&bin).unwrap();
        assert!(exe.with_file_name("_internal").join("a.dll").exists());
        let left = std::fs::read_dir(&bin).unwrap().flatten();
        assert!(!left
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .any(|n| n.starts_with("unpacking-")));
        std::fs::remove_dir_all(bin).unwrap();
    }
}
