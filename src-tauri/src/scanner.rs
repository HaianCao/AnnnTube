use crate::compress::is_compress_running;
use crate::db::{db_path, DbState};
use crate::platform::{self, MediaFile};
use crate::utils::EXTS;
use rusqlite::params;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
}

type ProbeCache = HashMap<String, (u64, i64, platform::MediaInfo)>;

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

/// Stores the scan's probe results and forgets files that are no longer in the library.
fn save_probe_cache(
    conn: &rusqlite::Connection,
    root: &Path,
    items: &[VideoItem],
    fresh: &ProbeCache,
) {
    let Ok(tx) = conn.unchecked_transaction() else {
        return;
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
    let root_key = root.to_string_lossy().to_string();
    if let Ok(mut stmt) = tx.prepare("SELECT path FROM probe_cache") {
        let stale: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map(|rows| rows.flatten().collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .filter(|p| {
                !present.contains(p.as_str())
                    && (p.starts_with(&root_key) || !Path::new(p).exists())
            })
            .collect();
        drop(stmt);
        for p in stale {
            let _ = tx.execute("DELETE FROM probe_cache WHERE path=?1", params![p]);
        }
    }
    let _ = tx.commit();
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

fn make_thumbnail(video: &Path, dur: f64, app_data: &Path) -> Option<String> {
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
            return Some(out.to_string_lossy().to_string());
        }
    }
    let _ = std::fs::create_dir_all(&thumbs);
    // Full-size thumbnail from before the size was in the name.
    let _ = std::fs::remove_file(thumbs.join(format!("{}.jpg", hash_path_hex(video))));
    let seek = if dur > 0.0 { dur * 0.25 } else { 0.0 };
    if platform::get().thumbnailer.extract_frame(video, seek, &out) {
        Some(out.to_string_lossy().to_string())
    } else {
        None
    }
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

    let progress: HashMap<String, (f64, f64)> = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let mut m = HashMap::new();
        if let Ok(mut stmt) = conn.prepare("SELECT path, pos, dur FROM progress") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, f64>(2)?,
                ))
            }) {
                for row in rows.flatten() {
                    m.insert(row.0, (row.1, row.2));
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
    let (items, fresh) = tauri::async_runtime::spawn_blocking(move || {
        let cands: Vec<MediaFile> = platform::get().storage.list_media_files(&scan_root);

        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .min(8);
        let mut items: Vec<VideoItem> = Vec::with_capacity(cands.len());
        let mut fresh: ProbeCache = HashMap::new();
        std::thread::scope(|s| {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut handles = Vec::new();
            for cand in cands {
                let tx = tx.clone();
                let app_data = app_data.clone();
                let progress = &progress;
                let cache = &cache;
                handles.push(s.spawn(move || {
                    let path_str = cand.path.to_string_lossy().to_string();
                    let mut name = cand
                        .path
                        .file_stem()
                        .map(|x| x.to_string_lossy().to_string())
                        .unwrap_or_default();
                    for suf in [".ai1080", ".ai720", ".annntube"] {
                        if let Some(stripped) = name.strip_suffix(suf) {
                            name = stripped.to_string();
                            break;
                        }
                    }
                    let cached = cache
                        .get(&path_str)
                        .filter(|(size, modified, _)| {
                            *size == cand.size && *modified == cand.modified_ms
                        })
                        .map(|(_, _, info)| info.clone());
                    let probed = cached.is_none();
                    let info = cached.unwrap_or_else(|| platform::get().probe.info(&cand.path));
                    let dur = info.duration;
                    let thumb = make_thumbnail(&cand.path, dur, &app_data);
                    let sibling_sub = ["srt", "vtt"]
                        .iter()
                        .map(|e| cand.path.with_extension(e))
                        .find(|p| p.is_file())
                        .map(|p| p.to_string_lossy().to_string());
                    let (pos, pdur) = progress.get(&path_str).copied().unwrap_or((0.0, 0.0));
                    let ratio = if pdur > 1.0 && pos > 0.0 {
                        (pos / pdur).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let item = VideoItem {
                        path: path_str,
                        name,
                        ext: cand.ext,
                        size: cand.size,
                        duration: dur,
                        modified: cand.modified_ms,
                        thumbnail: thumb,
                        subtitle_path: sibling_sub,
                        progress: ratio,
                        watched: ratio >= 0.95,
                        width: info.width,
                        height: info.height,
                        video_codec: info.video_codec.clone(),
                        audio_codec: info.audio_codec.clone(),
                    };
                    // Only cache successful probes, so a file that failed is retried next scan.
                    let entry = (probed && info.duration > 0.0).then_some((
                        cand.size,
                        cand.modified_ms,
                        info,
                    ));
                    let _ = tx.send((item, entry));
                }));
                if handles.len() >= threads {
                    for h in handles.drain(..) {
                        let _ = h.join();
                    }
                }
            }
            drop(tx);
            for h in handles {
                let _ = h.join();
            }
            for (item, entry) in rx {
                if let Some(e) = entry {
                    fresh.insert(item.path.clone(), e);
                }
                items.push(item);
            }
        });

        items.sort_by_key(|a| std::cmp::Reverse(a.modified));
        (items, fresh)
    })
    .await
    .map_err(|e| e.to_string())?;

    if let Ok(conn) = db.0.lock() {
        save_probe_cache(&conn, &root_path, &items, &fresh);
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
        return Err("Đang có tiến trình nén chạy — hãy tạm dừng hoặc huỷ trước".to_string());
    }
    let work = PathBuf::from(&root).join(".annntube-work");
    if work.exists() {
        std::fs::remove_dir_all(&work).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Result of an import: what ended up in the library and what was left out.
#[derive(Serialize, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Library paths of the imported videos (already-in-library files included).
    pub imported: Vec<String>,
    /// File names that were skipped (unsupported type or unreadable).
    pub skipped: Vec<String>,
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
        .map_err(|e| format!("Không sao chép được {}: {e}", src.display()))
        .and_then(|_| {
            // `fs::copy` keeps the source's modified time; stamp the copy with the
            // import time so "Recently added" sorting puts it first.
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&tmp) {
                let _ = f.set_modified(std::time::SystemTime::now());
            }
            std::fs::rename(&tmp, dest)
                .map_err(|e| format!("Không hoàn tất sao chép {}: {e}", src.display()))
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
/// - Unsupported files are reported in `skipped` instead of failing the import.
pub fn import_videos_inner(paths: Vec<String>, root: String) -> Result<ImportReport, String> {
    let root_path = PathBuf::from(&root);
    std::fs::create_dir_all(&root_path).map_err(|e| format!("Không tạo được thư mục: {e}"))?;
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
        std::fs::create_dir_all(&dir).map_err(|e| format!("Không tạo được thư mục: {e}"))?;
        let Some(file_name) = src.file_name() else {
            continue;
        };
        let dest = unique_dest(&dir, file_name);
        copy_atomic(&src, &dest)?;
        report.imported.push(dest.to_string_lossy().to_string());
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
    for dest in &report.imported {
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
        return Err("File phụ đề không tồn tại".into());
    }
    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if ext != "srt" && ext != "vtt" {
        return Err("Chỉ hỗ trợ phụ đề .srt hoặc .vtt".into());
    }
    let dir = vpath.parent().ok_or("Không xác định được thư mục video")?;
    let stem = vpath
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "subtitle".into());
    let dest = dir.join(format!("{stem}.{ext}"));
    if src != dest {
        std::fs::copy(&src, &dest).map_err(|e| format!("Không sao chép được phụ đề: {e}"))?;
    }
    let dest_str = dest.to_string_lossy().to_string();
    crate::db::record_managed_file(&app, &dest_str);
    Ok(dest_str)
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn delete_video(path: String, app: AppHandle, db: State<'_, DbState>) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if p.exists() {
        platform::require(platform::capabilities().trash, "Xoá vào Thùng rác")?;
        if !platform::get().storage.move_to_trash(&p) {
            return Err("Không xoá được file video".to_string());
        }
    }
    if let Some(thumbs) = db_path(&app).parent().map(|d| d.join("thumbs")) {
        let _ = std::fs::remove_file(thumbs.join(thumb_file_name(&p)));
        let _ = std::fs::remove_file(thumbs.join(format!("{}.jpg", hash_path_hex(&p))));
    }
    let mut deleted_sub: Option<String> = None;
    {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        if let Ok(Some(sub)) = conn.query_row(
            "SELECT subtitle_path FROM media_meta WHERE uri=?1",
            params![path],
            |r| r.get::<_, Option<String>>(0),
        ) {
            let sp = PathBuf::from(&sub);
            if sp.is_file() && sp.parent() == p.parent() {
                let _ = platform::get().storage.move_to_trash(&sp);
                deleted_sub = Some(sub);
            }
        }
        for table in ["progress", "history", "jobs"] {
            let _ = conn.execute(&format!("DELETE FROM {table} WHERE path=?1"), params![path]);
        }
        let _ = conn.execute("DELETE FROM media_meta WHERE uri=?1", params![path]);
    }
    crate::db::remove_managed_file(&app, &path);
    if let Some(sub) = deleted_sub {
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
}
