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

#[tauri::command]
pub fn import_videos(paths: Vec<String>, root: String) -> Result<Vec<String>, String> {
    let root_path = PathBuf::from(&root);
    std::fs::create_dir_all(&root_path).map_err(|e| format!("Không tạo được thư mục: {e}"))?;
    let mut copied = Vec::new();
    for raw in paths {
        let src = PathBuf::from(&raw);
        if !src.is_file() {
            continue;
        }
        let ext = src
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !EXTS.contains(&ext.as_str()) {
            continue;
        }
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "video".to_string());
        let mut dest = root_path.join(format!("{stem}.{ext}"));
        if src == dest {
            copied.push(dest.to_string_lossy().to_string());
            continue;
        }
        let mut n = 1u32;
        while dest.exists() {
            dest = root_path.join(format!("{stem} ({n}).{ext}"));
            n += 1;
        }
        std::fs::copy(&src, &dest)
            .map_err(|e| format!("Không sao chép được {}: {e}", src.display()))?;
        copied.push(dest.to_string_lossy().to_string());
    }
    Ok(copied)
}

#[tauri::command]
pub fn import_subtitle(sub_path: String, video_path: String) -> Result<String, String> {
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
    Ok(dest.to_string_lossy().to_string())
}

#[tauri::command]
pub fn delete_video(path: String, app: AppHandle, db: State<'_, DbState>) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if p.exists() && !recycle_delete(&p) {
        return Err("Không xoá được file video".to_string());
    }
    let thumb_name = format!(
        "{}.jpg",
        path.bytes()
            .map(|b| if b.is_ascii_alphanumeric() {
                b as char
            } else {
                '_'
            })
            .collect::<String>()
    );
    if let Some(thumb) = db_path(&app)
        .parent()
        .map(|d| d.join("thumbs").join(thumb_name))
    {
        let _ = std::fs::remove_file(thumb);
    }
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    if let Ok(Some(sub)) = conn.query_row(
        "SELECT subtitle_path FROM media_meta WHERE uri=?1",
        params![path],
        |r| r.get::<_, Option<String>>(0),
    ) {
        let sp = PathBuf::from(&sub);
        if sp.is_file() && sp.parent() == p.parent() {
            let _ = recycle_delete(&sp);
        }
    }
    for table in ["progress", "history", "jobs"] {
        let _ = conn.execute(&format!("DELETE FROM {table} WHERE path=?1"), params![path]);
    }
    let _ = conn.execute("DELETE FROM media_meta WHERE uri=?1", params![path]);
    Ok(())
}

#[tauri::command]
pub fn reveal_in_folder(path: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(format!("/select,{path}"))
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .args(["-R", &path])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let dir = Path::new(&path)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::now_ms;

    #[test]
    fn internal_and_temp_paths_detected() {
        assert!(is_temp_file(Path::new("movie.mp4.part")));
        assert!(is_temp_file(Path::new("clip.crdownload")));
        assert!(!is_temp_file(Path::new("movie.mp4")));

        assert!(is_internal_path(
            &Path::new("v")
                .join(".annntube-work")
                .join("a")
                .join("seg-0000.mp4")
        ));
        assert!(is_internal_path(
            &Path::new("v").join("movie.annntube.mp4.part")
        ));
        assert!(!is_internal_path(
            &Path::new("v").join("movie.annntube.mp4")
        ));
        assert!(!is_internal_path(&Path::new("v").join("my-seg-clip.mp4")));
    }

    #[test]
    fn import_videos_renames_on_collision() {
        let tmp = std::env::temp_dir().join(format!("annntube_import_{}", now_ms()));
        let src_dir = tmp.join("src");
        let dst_dir = tmp.join("dst");
        std::fs::create_dir_all(&src_dir).unwrap();
        let src = src_dir.join("ep1.mp4");
        std::fs::write(&src, b"dummy").unwrap();

        let r1 = import_videos(
            vec![src.to_string_lossy().to_string()],
            dst_dir.to_string_lossy().to_string(),
        )
        .unwrap();
        assert_eq!(r1.len(), 1);
        assert!(Path::new(&r1[0]).ends_with("ep1.mp4"));

        let r2 = import_videos(
            vec![src.to_string_lossy().to_string()],
            dst_dir.to_string_lossy().to_string(),
        )
        .unwrap();
        assert_eq!(r2.len(), 1);
        assert!(Path::new(&r2[0]).ends_with("ep1 (1).mp4"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
