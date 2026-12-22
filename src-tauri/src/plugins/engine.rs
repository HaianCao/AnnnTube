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

pub fn ytdlp_path(app: &AppHandle) -> PathBuf {
    let local = app_engine_path(app);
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
    let url = format!(
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/{}",
        engine_asset()
    );
    let mut progress = crate::utils::ProgressEmitter::new(app, "engine-download");
    let result =
        crate::utils::download_to_file(&url, &dest, &mut |got, total| progress.update(got, total));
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
        crate::utils::remove_stale_copies(&app_engine_path(&app));
        if !plugin_engine_status(app.clone()).installed {
            download_engine(&app)?;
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
