use crate::compress::is_compress_running;
use crate::db::{db_path, DbState, WATCHED_SHARE};
use crate::platform::{self, MediaFile};
use crate::utils::EXTS;
use rusqlite::params;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;
use tauri::{AppHandle, State};

#[derive(Serialize)]
pub struct VideoItem {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub size: u64,
    pub duration: f64,
    pub modified: i64,
    pub thumbnail: Option<String>,
    pub subtitle_path: Option<String>,
    pub progress: f64,
    pub watched: bool,
    /// When its place was last saved (milliseconds since 1970), if it was played.
    pub watched_at: Option<i64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
}

/// Size, modification time and probe result of a file.
type ProbeEntry = (u64, i64, platform::MediaInfo);
type ProbeCache = HashMap<String, ProbeEntry>;

/// Probe results from earlier scans, keyed by path and valid while size and mtime match.
fn load_probe_cache(conn: &rusqlite::Connection) -> ProbeCache {
    let mut m = HashMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT path, size, modified, info FROM probe_cache") {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        }) {
            for (path, size, modified, info) in rows.flatten() {
                if let Ok(info) = serde_json::from_str(&info) {
                    m.insert(path, (size.max(0) as u64, modified, info));
                }
            }
        }
    }
    m
}

/// Stores the scan's probe results and forgets files that are no longer in the
/// library; returns the paths forgotten.
fn save_probe_cache(
    conn: &rusqlite::Connection,
    root: &Path,
    items: &[VideoItem],
    fresh: &ProbeCache,
) -> Vec<String> {
    let Ok(tx) = conn.unchecked_transaction() else {
        return Vec::new();
    };
    for (path, (size, modified, info)) in fresh {
        if let Ok(json) = serde_json::to_string(info) {
            let _ = tx.execute(
                "INSERT OR REPLACE INTO probe_cache(path,size,modified,info) VALUES(?1,?2,?3,?4)",
                params![path, *size as i64, modified, json],
            );
        }
    }
    let present: std::collections::HashSet<&str> = items.iter().map(|i| i.path.as_str()).collect();
    let mut gone = Vec::new();
    if let Ok(mut stmt) = tx.prepare("SELECT path FROM probe_cache") {
        let stale: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map(|rows| rows.flatten().collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .filter(|p| {
                !present.contains(p.as_str())
                    && (Path::new(p).starts_with(root) || !Path::new(p).exists())
            })
            .collect();
        drop(stmt);
        for p in stale {
            let _ = tx.execute("DELETE FROM probe_cache WHERE path=?1", params![p]);
            gone.push(p);
        }
    }
    let _ = tx.commit();
    gone
}

#[derive(Serialize)]
pub struct StorageStats {
    pub raw_bytes: u64,
    pub raw_count: usize,
    pub compressed_bytes: u64,
    pub compressed_count: usize,
    pub work_bytes: u64,
    pub thumbs_bytes: u64,
    pub db_bytes: u64,
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn check_ffmpeg() -> bool {
    platform::capabilities().media_tools
}

fn hash_path_hex(p: &Path) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in p.to_string_lossy().as_bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// File name of a video's thumbnail. The width is part of the name so thumbnails
/// made at another size (older versions saved full-size frames) are made again.
pub(crate) fn thumb_file_name(video: &Path) -> String {
    format!("{}-w{}.jpg", hash_path_hex(video), platform::THUMB_WIDTH)
}

/// The picture of a video, made when there is none newer than the video. An
/// empty file in its place says that the video has none (a song without a
/// cover), so later scans do not look for one again.
fn make_thumbnail(video: &Path, info: &platform::MediaInfo, app_data: &Path) -> Option<String> {
    let stamp = video
        .metadata()
        .and_then(|m| m.modified())
        .map(|t| {
            t.duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        })
        .unwrap_or(0);
    let thumbs = app_data.join("thumbs");
    let out = thumbs.join(thumb_file_name(video));
    if let Ok(meta) = std::fs::metadata(&out) {
        if meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0)
            >= stamp
        {
            return (meta.len() > 0).then(|| out.to_string_lossy().to_string());
        }
    }
    let _ = std::fs::create_dir_all(&thumbs);
    // Full-size thumbnail from before the size was in the name.
    let _ = std::fs::remove_file(thumbs.join(format!("{}.jpg", hash_path_hex(video))));
    let seek = info.duration.max(0.0) * 0.25;
    if platform::get().thumbnailer.extract_frame(video, seek, &out) {
        return Some(out.to_string_lossy().to_string());
    }
    // Only when it is known to be sound alone and the tools do work: anything
    // else that failed may work the next time.
    let sound_alone = info.video_codec.is_none() && info.audio_codec.is_some();
    if sound_alone && platform::capabilities().media_tools {
        let _ = std::fs::write(&out, b"");
    }
    None
}

fn remove_thumbnail(thumbs: &Path, video: &Path) {
    let _ = std::fs::remove_file(thumbs.join(thumb_file_name(video)));
    let _ = std::fs::remove_file(thumbs.join(format!("{}.jpg", hash_path_hex(video))));
}

/// The subtitle file next to a video, named after it. A compressed copy
/// (`a.annntube.mp4`) also takes the subtitle its original had (`a.srt`).
fn sibling_subtitle(video: &Path) -> Option<PathBuf> {
    let stem = video.file_stem()?.to_string_lossy().to_string();
    let original = stem.strip_suffix(".annntube").map(str::to_string);
    std::iter::once(stem)
        .chain(original)
        .flat_map(|stem| ["srt", "vtt"].map(|ext| video.with_file_name(format!("{stem}.{ext}"))))
        .find(|p| p.is_file())
}

/// The place reached in each video: position, length and when it was saved.
type Places = HashMap<String, (f64, f64, i64)>;

/// Everything the library shows about one file, plus the entry to remember in
/// the probe cache when the file had to be read again.
fn read_video(
    file: MediaFile,
    progress: &Places,
    cache: &ProbeCache,
    app_data: &Path,
) -> (VideoItem, Option<ProbeEntry>) {
    let path = file.path.to_string_lossy().to_string();
    let stem = file
        .path
        .file_stem()
        .map(|x| x.to_string_lossy().to_string())
        .unwrap_or_default();
    let name = [".ai1080", ".ai720", ".annntube"]
        .iter()
        .find_map(|suffix| stem.strip_suffix(suffix))
        .unwrap_or(&stem)
        .to_string();
    let cached = cache
        .get(&path)
        .filter(|(size, modified, _)| *size == file.size && *modified == file.modified_ms)
        .map(|(_, _, info)| info.clone());
    let probed = cached.is_none();
    let info = cached.unwrap_or_else(|| platform::get().probe.info(&file.path));
    let place = progress.get(&path).copied();
    let (pos, dur, _) = place.unwrap_or((0.0, 0.0, 0));
    let ratio = if dur > 1.0 && pos > 0.0 {
        (pos / dur).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let item = VideoItem {
        path,
        name,
        ext: file.ext,
        size: file.size,
        duration: info.duration,
        modified: file.modified_ms,
        thumbnail: make_thumbnail(&file.path, &info, app_data),
        subtitle_path: sibling_subtitle(&file.path).map(|p| p.to_string_lossy().to_string()),
        progress: ratio,
        watched: ratio >= WATCHED_SHARE,
        watched_at: place.map(|(_, _, at)| at),
        width: info.width,
        height: info.height,
        video_codec: info.video_codec.clone(),
        audio_codec: info.audio_codec.clone(),
    };
    // Only successful probes are remembered, so a file that failed is read
    // again by the next scan.
    let entry = (probed && info.duration > 0.0).then_some((file.size, file.modified_ms, info));
    (item, entry)
}

/// Every video in `root`, newest first, and what to remember of those that had
/// to be read again. Fails when the folder is not there (a drive taken out):
/// that is not a library its videos were deleted from.
fn read_library(
    root: &Path,
    progress: &Places,
    cache: &ProbeCache,
    app_data: &Path,
) -> Result<(Vec<VideoItem>, ProbeCache), String> {
    let files = platform::get().storage.list_media_files(root);
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(8);
    let mut items: Vec<VideoItem> = Vec::with_capacity(files.len());
    let mut fresh: ProbeCache = HashMap::new();
    let queue = Mutex::new(files.into_iter());
    std::thread::scope(|s| {
        let (tx, rx) = std::sync::mpsc::channel();
        for _ in 0..workers {
            let tx = tx.clone();
            let queue = &queue;
            s.spawn(move || loop {
                let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                let Some(file) = next else { break };
                if tx
                    .send(read_video(file, progress, cache, app_data))
                    .is_err()
                {
                    break;
                }
            });
        }
        drop(tx);
        for (item, entry) in rx {
            if let Some(e) = entry {
                fresh.insert(item.path.clone(), e);
            }
            items.push(item);
        }
    });
    // Asked last, as it may also go while it is read.
    if !root.is_dir() {
        return Err(err!("library.missing", path = root.display()));
    }
    items.sort_by_key(|a| std::cmp::Reverse(a.modified));
    Ok((items, fresh))
}

#[tauri::command]
pub async fn scan_videos(
    root: String,
    app: AppHandle,
    db: State<'_, DbState>,
) -> Result<Vec<VideoItem>, String> {
    let root_path = PathBuf::from(&root);
    let app_data = db_path(&app)
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf();

    let progress: Places = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let mut m = HashMap::new();
        if let Ok(mut stmt) = conn.prepare("SELECT path, pos, dur, updated_at FROM progress") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, f64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            }) {
                for row in rows.flatten() {
                    m.insert(row.0, (row.1, row.2, row.3));
                }
            }
        }
        m
    };
    let cache = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        load_probe_cache(&conn)
    };

    let scan_root = root_path.clone();
    let thumbs_dir = app_data.join("thumbs");
    let (items, fresh) = tauri::async_runtime::spawn_blocking(move || {
        read_library(&scan_root, &progress, &cache, &app_data)
    })
    .await
    .map_err(|e| e.to_string())??;

    let gone = match db.0.lock() {
        Ok(conn) => save_probe_cache(&conn, &root_path, &items, &fresh),
        Err(_) => Vec::new(),
    };
    for path in gone {
        remove_thumbnail(&thumbs_dir, Path::new(&path));
    }
    Ok(items)
}

fn dir_size(path: &Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    walkdir::WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok().map(|m| m.len()))
        .sum()
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn storage_stats(root: String, app: AppHandle) -> Result<StorageStats, String> {
    let root_path = PathBuf::from(&root);
    let mut raw_bytes = 0u64;
    let mut raw_count = 0usize;
    let mut compressed_bytes = 0u64;
    let mut compressed_count = 0usize;

    for f in platform::get().storage.list_media_files(&root_path) {
        if f.path
            .to_string_lossy()
            .to_lowercase()
            .ends_with(".annntube.mp4")
        {
            compressed_bytes += f.size;
            compressed_count += 1;
        } else {
            raw_bytes += f.size;
            raw_count += 1;
        }
    }

    let work_bytes = dir_size(&root_path.join(".annntube-work"));
    let db = db_path(&app);
    let db_bytes = std::fs::metadata(&db).map(|m| m.len()).unwrap_or(0);
    let thumbs_bytes = db
        .parent()
        .map(|p| dir_size(&p.join("thumbs")))
        .unwrap_or(0);

    Ok(StorageStats {
        raw_bytes,
        raw_count,
        compressed_bytes,
        compressed_count,
        work_bytes,
        thumbs_bytes,
        db_bytes,
    })
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn clear_thumbs_cache(app: AppHandle) -> Result<(), String> {
    if let Some(d) = db_path(&app).parent().map(|p| p.join("thumbs")) {
        if d.exists() {
            std::fs::remove_dir_all(&d).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn clear_work_cache(root: String) -> Result<(), String> {
    if is_compress_running() {
        return Err(err!("compress.running"));
    }
    let work = PathBuf::from(&root).join(".annntube-work");
    if work.exists() {
        std::fs::remove_dir_all(&work).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Result of an import: what ended up in the library and what was left out.
#[derive(Serialize, Debug, Default)]
pub struct ImportReport {
    /// Library paths of the imported videos (already-in-library files included).
    pub imported: Vec<String>,
    /// Those of `imported` that were copied into the library by this import.
    #[serde(skip)]
    pub copied: Vec<String>,
    /// File names that were skipped (unsupported type or missing).
    pub skipped: Vec<String>,
    /// Why each video that could not be copied was not.
    pub failed: Vec<String>,
}

fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn is_supported_media(p: &Path) -> bool {
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    EXTS.contains(&ext.as_str())
}

/// First free `stem.ext`, `stem (1).ext`, ... in `dir`.
pub(crate) fn unique_dest(dir: &Path, file_name: &std::ffi::OsStr) -> PathBuf {
    let first = dir.join(file_name);
    if !first.exists() {
        return first;
    }
    let as_path = Path::new(file_name);
    let stem = as_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "video".into());
    let ext = as_path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (1u32..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Copies through a temp name the scanner ignores, so a half-copied file never
/// shows up in the library and a failed copy leaves nothing behind.
fn copy_atomic(src: &Path, dest: &Path) -> Result<(), String> {
    let mut tmp_name = dest.as_os_str().to_owned();
    tmp_name.push(".annntube-tmp");
    let tmp = PathBuf::from(tmp_name);
    let result = std::fs::copy(src, &tmp)
        .map_err(|e| err!("import.copy", file = src.display(), e = e))
        .and_then(|_| {
            // `fs::copy` keeps the source's modified time; stamp the copy with the
            // import time so "Recently added" sorting puts it first.
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&tmp) {
                let _ = f.set_modified(std::time::SystemTime::now());
            }
            std::fs::rename(&tmp, dest)
                .map_err(|e| err!("import.finish", file = src.display(), e = e))
        });
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Imports files and folders into `root` (the library folder or a subfolder of it).
///
/// - Folders are imported recursively into `root/<folder name>/...`, keeping
///   their structure.
/// - Files already inside `root` are kept where they are instead of copied again.
/// - Unsupported files are reported in `skipped`, and files that could not be
///   copied in `failed`, instead of failing the import.
pub fn import_videos_inner(paths: Vec<String>, root: String) -> Result<ImportReport, String> {
    let root_path = PathBuf::from(&root);
    std::fs::create_dir_all(&root_path).map_err(|e| err!("folder.create", e = e))?;
    let root_canon = canonical(&root_path);
    let mut report = ImportReport::default();

    // (source file, destination folder)
    let mut jobs: Vec<(PathBuf, PathBuf)> = Vec::new();
    for raw in paths {
        let src = PathBuf::from(&raw);
        if src.is_dir() {
            let src_canon = canonical(&src);
            if src_canon.starts_with(&root_canon) {
                // Already part of the library: the scanner picks it up as-is.
                report.imported.extend(
                    platform::walk_media_files(&src)
                        .into_iter()
                        .map(|f| f.path.to_string_lossy().to_string()),
                );
                continue;
            }
            let folder_name = src
                .file_name()
                .map(|n| n.to_os_string())
                .unwrap_or_else(|| "Imported".into());
            let base = root_path.join(folder_name);
            for f in platform::walk_media_files(&src) {
                // The folder may hold the library itself: that stays as it is.
                if canonical(&f.path).starts_with(&root_canon) {
                    report.imported.push(f.path.to_string_lossy().to_string());
                    continue;
                }
                let rel_parent = f
                    .path
                    .parent()
                    .and_then(|p| p.strip_prefix(&src).ok())
                    .map(Path::to_path_buf)
                    .unwrap_or_default();
                jobs.push((f.path, base.join(rel_parent)));
            }
            continue;
        }
        let name = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| raw.clone());
        if !src.is_file() || !is_supported_media(&src) {
            report.skipped.push(name);
            continue;
        }
        if canonical(&src).starts_with(&root_canon) {
            report.imported.push(src.to_string_lossy().to_string());
            continue;
        }
        jobs.push((src, root_path.clone()));
    }

    for (src, dir) in jobs {
        let Some(file_name) = src.file_name() else {
            continue;
        };
        let copied = std::fs::create_dir_all(&dir)
            .map_err(|e| err!("folder.create", e = e))
            .and_then(|_| {
                let dest = unique_dest(&dir, file_name);
                copy_atomic(&src, &dest).map(|_| dest)
            });
        match copied {
            Ok(dest) => {
                let dest = dest.to_string_lossy().to_string();
                report.copied.push(dest.clone());
                report.imported.push(dest);
            }
            Err(e) => report.failed.push(e),
        }
    }
    let mut seen = std::collections::HashSet::new();
    report
        .imported
        .retain(|p| seen.insert(canonical(Path::new(p))));
    Ok(report)
}

#[tauri::command]
pub async fn import_videos(
    app: AppHandle,
    paths: Vec<String>,
    root: String,
) -> Result<ImportReport, String> {
    // Copying can take minutes for large files: keep it off the UI thread.
    let report = tauri::async_runtime::spawn_blocking(move || import_videos_inner(paths, root))
        .await
        .map_err(|e| e.to_string())??;
    // Only what was copied belongs to the app: the uninstaller offers to delete
    // these files, and videos already in the folder are the user's own.
    for dest in &report.copied {
        crate::db::record_managed_file(&app, dest);
    }
    Ok(report)
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn import_subtitle(
    app: AppHandle,
    sub_path: String,
    video_path: String,
) -> Result<String, String> {
    let src = PathBuf::from(&sub_path);
    let vpath = PathBuf::from(&video_path);
    if !src.is_file() {
        return Err(err!("subtitle.missing"));
    }
    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if ext != "srt" && ext != "vtt" {
        return Err(err!("subtitle.format"));
    }
    let dir = vpath.parent().ok_or_else(|| err!("subtitle.noFolder"))?;
    let stem = vpath
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "subtitle".into());
    let dest = dir.join(format!("{stem}.{ext}"));
    let dest_str = dest.to_string_lossy().to_string();
    if put_subtitle(&src, &dest, &|p| platform::get().storage.move_to_trash(p))? {
        crate::db::record_managed_file(&app, &dest_str);
    }
    Ok(dest_str)
}

/// Copies the subtitle `src` to `dest`; whether it had to: it may be that very
/// file. One already there may be the user's own work, so it goes to the trash,
/// and is left alone when it cannot.
fn put_subtitle(src: &Path, dest: &Path, trash: &dyn Fn(&Path) -> bool) -> Result<bool, String> {
    if dest.exists() {
        // By where they are: the same path can be written in many ways.
        if canonical(src) == canonical(dest) {
            return Ok(false);
        }
        if !trash(dest) {
            return Err(err!("subtitle.replace", file = dest.display()));
        }
    }
    copy_atomic(src, dest).map(|_| true)
}

/// The videos given the subtitle `sub` by hand.
fn videos_given(conn: &rusqlite::Connection, sub: &str) -> Vec<String> {
    conn.prepare("SELECT uri FROM media_meta WHERE subtitle_path=?1")
        .and_then(|mut st| {
            let rows = st.query_map(params![sub], |r| r.get(0))?;
            Ok(rows.flatten().collect())
        })
        .unwrap_or_default()
}

/// Whether a video other than `deleted` shows the subtitle `sub`: an original
/// and its compressed copy share one, and so do the videos `given` it.
fn subtitle_in_use(given: &[String], sub: &Path, deleted: &Path) -> bool {
    let given = given.iter().map(Path::new);
    let picked = given.filter(|v| *v != deleted).any(|v| v.is_file());
    let next_to_it = || {
        let Some(Ok(entries)) = sub.parent().map(std::fs::read_dir) else {
            return false;
        };
        entries.flatten().map(|e| e.path()).any(|p| {
            p != deleted && is_supported_media(&p) && sibling_subtitle(&p).as_deref() == Some(sub)
        })
    };
    picked || next_to_it()
}

/// Whether `p` is a video file: the only thing `delete_video` may put in the
/// trash, whatever path it is given.
fn is_video_file(p: &Path) -> bool {
    p.is_file() && is_supported_media(p)
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn delete_video(path: String, app: AppHandle, db: State<'_, DbState>) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if p.exists() {
        platform::require(platform::capabilities().trash, "trash")?;
        if !is_video_file(&p) || !platform::get().storage.move_to_trash(&p) {
            return Err(err!("video.delete"));
        }
    }
    if let Some(thumbs) = db_path(&app).parent().map(|d| d.join("thumbs")) {
        remove_thumbnail(&thumbs, &p);
    }
    let subtitle: Option<(String, Vec<String>)> = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let sub: Option<String> = conn
            .query_row(
                "SELECT subtitle_path FROM media_meta WHERE uri=?1",
                params![path],
                |r| r.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten();
        for table in ["progress", "history", "jobs"] {
            let _ = conn.execute(&format!("DELETE FROM {table} WHERE path=?1"), params![path]);
        }
        for table in ["media_meta", "captions"] {
            let _ = conn.execute(&format!("DELETE FROM {table} WHERE uri=?1"), params![path]);
        }
        sub.map(|s| {
            let given = videos_given(&conn, &s);
            (s, given)
        })
    };
    // Without holding the database: the trash can take a while.
    let deleted_sub = subtitle.filter(|(sub, given)| {
        let sub = Path::new(sub);
        sub.is_file()
            && sub.parent() == p.parent()
            && !subtitle_in_use(given, sub, &p)
            && platform::get().storage.move_to_trash(sub)
    });
    crate::db::remove_managed_file(&app, &path);
    if let Some((sub, _)) = deleted_sub {
        crate::db::remove_managed_file(&app, &sub);
    }
    Ok(())
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn reveal_in_folder(app: AppHandle, path: String) -> Result<(), String> {
    platform::reveal_in_folder(&app, Path::new(&path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::now_ms;

    #[test]
    fn a_picture_is_not_looked_for_again_in_what_has_none() {
        let dir = std::env::temp_dir().join(format!("annntube-no-picture-{}", now_ms()));
        std::fs::create_dir_all(dir.join("thumbs")).unwrap();
        let song = dir.join("song.mp3");
        std::fs::write(&song, b"not really a song").unwrap();
        let picture = dir.join("thumbs").join(thumb_file_name(&song));
        let info = platform::MediaInfo::default();
        // Noted by an earlier scan: nothing is tried.
        std::fs::write(&picture, b"").unwrap();
        assert_eq!(make_thumbnail(&song, &info, &dir), None);
        assert!(picture.exists());
        // Not known to be sound alone: the next scan tries again.
        std::fs::remove_file(&picture).unwrap();
        assert_eq!(make_thumbnail(&song, &info, &dir), None);
        assert!(!picture.exists());
        if platform::capabilities().media_tools {
            let sound = platform::MediaInfo {
                audio_codec: Some("mp3".into()),
                ..info
            };
            assert_eq!(make_thumbnail(&song, &sound, &dir), None);
            assert!(picture.exists());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_video_file_can_be_deleted() {
        let dir = std::env::temp_dir().join(format!("annntube-deletable-{}", now_ms()));
        // A folder may be called like a video.
        std::fs::create_dir_all(dir.join("folder.mp4")).unwrap();
        std::fs::write(dir.join("a.mp4"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        assert!(is_video_file(&dir.join("a.mp4")));
        assert!(!is_video_file(&dir.join("notes.txt")));
        assert!(!is_video_file(&dir.join("folder.mp4")));
        assert!(!is_video_file(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn names(paths: &[String], root: &Path) -> Vec<String> {
        let mut v: Vec<String> = paths
            .iter()
            .map(|p| {
                Path::new(p)
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        v.sort();
        v
    }

    #[test]
    fn import_videos_renames_on_collision() {
        let tmp = std::env::temp_dir().join(format!("annntube_import_{}", now_ms()));
        let src_dir = tmp.join("src");
        let dst_dir = tmp.join("dst");
        std::fs::create_dir_all(&src_dir).unwrap();
        let src = src_dir.join("Êm tai.mp4");
        std::fs::write(&src, b"dummy").unwrap();
        let old_time =
            std::time::SystemTime::now() - std::time::Duration::from_secs(90 * 24 * 3600);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&src)
            .unwrap()
            .set_modified(old_time)
            .unwrap();
        let arg = vec![src.to_string_lossy().to_string()];
        let dst = dst_dir.to_string_lossy().to_string();

        let r1 = import_videos_inner(arg.clone(), dst.clone()).unwrap();
        assert_eq!(names(&r1.imported, &dst_dir), vec!["Êm tai.mp4"]);
        let r2 = import_videos_inner(arg, dst).unwrap();
        assert_eq!(names(&r2.imported, &dst_dir), vec!["Êm tai (1).mp4"]);
        assert_eq!(
            std::fs::read(dst_dir.join("Êm tai (1).mp4")).unwrap(),
            b"dummy"
        );
        let age = std::fs::metadata(dst_dir.join("Êm tai.mp4"))
            .unwrap()
            .modified()
            .unwrap()
            .elapsed()
            .unwrap_or_default();
        assert!(age.as_secs() < 60, "copy is stamped with the import time");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn import_folders_recursively_and_reports_skipped_files() {
        let tmp = std::env::temp_dir().join(format!("annntube_import_dir_{}", now_ms()));
        let album = tmp.join("src").join("Album");
        std::fs::create_dir_all(album.join("Phần 2")).unwrap();
        std::fs::write(album.join("a.mp4"), b"a").unwrap();
        std::fs::write(album.join("Phần 2").join("b.MKV"), b"b").unwrap();
        std::fs::write(album.join("notes.txt"), b"x").unwrap();
        let stray = tmp.join("src").join("cover.jpg");
        std::fs::write(&stray, b"x").unwrap();
        let dst_dir = tmp.join("lib");

        let r = import_videos_inner(
            vec![
                album.to_string_lossy().to_string(),
                stray.to_string_lossy().to_string(),
                tmp.join("missing.mp4").to_string_lossy().to_string(),
            ],
            dst_dir.to_string_lossy().to_string(),
        )
        .unwrap();
        assert_eq!(
            names(&r.imported, &dst_dir),
            vec!["Album/Phần 2/b.MKV", "Album/a.mp4"]
        );
        assert_eq!(r.skipped, vec!["cover.jpg", "missing.mp4"]);
        // No temp files left behind, and the scanner sees exactly the two videos.
        let found = crate::platform::walk_media_files(&dst_dir);
        assert_eq!(found.len(), 2);
        let leftovers = walkdir::WalkDir::new(&dst_dir)
            .into_iter()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains("annntube-tmp"))
            .count();
        assert_eq!(leftovers, 0);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn import_keeps_files_already_in_library() {
        let tmp = std::env::temp_dir().join(format!("annntube_import_in_{}", now_ms()));
        let lib = tmp.join("lib");
        std::fs::create_dir_all(lib.join("sub")).unwrap();
        let inside = lib.join("sub").join("c.mp4");
        std::fs::write(&inside, b"c").unwrap();

        let r = import_videos_inner(
            vec![
                inside.to_string_lossy().to_string(),
                lib.join("sub").to_string_lossy().to_string(),
            ],
            lib.to_string_lossy().to_string(),
        )
        .unwrap();
        assert_eq!(r.imported.len(), 1, "file and its folder count once");
        assert!(Path::new(&r.imported[0]).ends_with("c.mp4"));
        assert_eq!(
            crate::platform::walk_media_files(&lib).len(),
            1,
            "no duplicate copy"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_library_that_is_not_there_is_not_an_empty_one() {
        let dir = std::env::temp_dir().join(format!("annntube_missing_{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let read = |root: &Path| read_library(root, &Places::new(), &ProbeCache::new(), &dir);
        assert!(read(&dir).unwrap().0.is_empty());
        let e = read(&dir.join("gone")).err().unwrap();
        assert!(e.contains("library.missing"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_cannot_be_copied_does_not_stop_the_others() {
        let tmp = std::env::temp_dir().join(format!("annntube_import_fail_{}", now_ms()));
        let (src, lib) = (tmp.join("src"), tmp.join("lib"));
        std::fs::create_dir_all(src.join("Album")).unwrap();
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(src.join("Album").join("a.mp4"), b"a").unwrap();
        std::fs::write(src.join("b.mp4"), b"b").unwrap();
        // A file where the album's folder has to go.
        std::fs::write(lib.join("Album"), b"x").unwrap();
        let arg = |p: PathBuf| p.to_string_lossy().to_string();
        let r = import_videos_inner(
            vec![arg(src.join("Album")), arg(src.join("b.mp4"))],
            arg(lib.clone()),
        )
        .unwrap();
        assert_eq!(names(&r.copied, &lib), vec!["b.mp4"]);
        assert_eq!(r.failed.len(), 1);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_folder_holding_the_library_does_not_copy_it_into_itself() {
        let tmp = std::env::temp_dir().join(format!("annntube_import_outer_{}", now_ms()));
        let lib = tmp.join("Videos").join("AnnnTube");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("mine.mp4"), b"a").unwrap();
        std::fs::write(tmp.join("Videos").join("new.mp4"), b"b").unwrap();
        let r = import_videos_inner(
            vec![tmp.join("Videos").to_string_lossy().to_string()],
            lib.to_string_lossy().to_string(),
        )
        .unwrap();
        assert_eq!(names(&r.copied, &lib), vec!["Videos/new.mp4"]);
        assert_eq!(crate::platform::walk_media_files(&lib).len(), 2);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_subtitle_is_replaced_only_by_another_and_once_the_old_is_safe() {
        let dir = std::env::temp_dir().join(format!("annntube_put_sub_{}", now_ms()));
        std::fs::create_dir_all(dir.join("x")).unwrap();
        let (new, dest) = (dir.join("new.srt"), dir.join("a.srt"));
        std::fs::write(&new, b"new").unwrap();
        std::fs::write(&dest, b"old").unwrap();
        let read = |p: &Path| std::fs::read_to_string(p).unwrap();
        let never = |_: &Path| -> bool { panic!("nothing to put in the trash") };

        let same = dir.join("x").join("..").join("a.srt");
        assert_eq!(put_subtitle(&same, &dest, &never), Ok(false));
        assert!(put_subtitle(&new, &dest, &|_| false).is_err());
        assert_eq!(read(&dest), "old", "not in the trash, so not replaced");
        let remove = |p: &Path| std::fs::remove_file(p).is_ok();
        assert_eq!(put_subtitle(&new, &dest, &remove), Ok(true));
        assert_eq!(read(&dest), "new");
        assert_eq!(put_subtitle(&new, &dir.join("b.srt"), &never), Ok(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_subtitle_another_video_shows_is_in_use() {
        let dir = std::env::temp_dir().join(format!("annntube_sub_use_{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::db::init_db_at(&dir.join("t.db")).unwrap();
        let (video, copy, sub) = (
            dir.join("a.mkv"),
            dir.join("a.annntube.mp4"),
            dir.join("a.srt"),
        );
        std::fs::write(&sub, b"1").unwrap();
        std::fs::write(&video, b"1").unwrap();
        let in_use = |deleted: &Path| {
            subtitle_in_use(&videos_given(&conn, &sub.to_string_lossy()), &sub, deleted)
        };
        assert!(!in_use(&video), "only by itself");
        std::fs::write(&copy, b"1").unwrap();
        assert!(in_use(&video), "by its copy");
        assert!(in_use(&copy), "by the original");
        std::fs::remove_file(&copy).unwrap();

        let other = dir.join("other.mp4");
        conn.execute(
            "INSERT INTO media_meta(uri,source_id,title,subtitle_path,updated_at) \
             VALUES(?1,'local','t',?2,1)",
            params![other.to_string_lossy(), sub.to_string_lossy()],
        )
        .unwrap();
        assert!(!in_use(&video), "that video is gone");
        std::fs::write(&other, b"1").unwrap();
        assert!(in_use(&video));
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_compressed_copy_keeps_the_subtitle_of_its_original() {
        let dir = std::env::temp_dir().join(format!("annn-sub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.srt"), b"1").unwrap();
        assert_eq!(
            sibling_subtitle(&dir.join("a.mkv")),
            Some(dir.join("a.srt"))
        );
        assert_eq!(
            sibling_subtitle(&dir.join("a.annntube.mp4")),
            Some(dir.join("a.srt"))
        );
        std::fs::write(dir.join("a.annntube.vtt"), b"1").unwrap();
        assert_eq!(
            sibling_subtitle(&dir.join("a.annntube.mp4")),
            Some(dir.join("a.annntube.vtt")),
            "its own subtitle comes first"
        );
        assert_eq!(sibling_subtitle(&dir.join("b.mkv")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
