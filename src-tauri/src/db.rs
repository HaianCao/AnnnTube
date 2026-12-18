use crate::utils::now_ms;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, State};

pub struct DbState(pub Mutex<Connection>);

pub fn db_path(app: &AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| PathBuf::from("."));
    let _ = std::fs::create_dir_all(&dir);
    dir.join("annntube.db")
}

pub fn init_db_at(path: &PathBuf) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;
         CREATE TABLE IF NOT EXISTS progress (
            path TEXT PRIMARY KEY,
            pos REAL NOT NULL DEFAULT 0,
            dur REAL NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            path TEXT NOT NULL,
            watched_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS jobs (
            path TEXT PRIMARY KEY,
            status TEXT NOT NULL,
            progress REAL NOT NULL DEFAULT 0,
            error TEXT,
            updated_at INTEGER NOT NULL,
            pid INTEGER
         );
         CREATE TABLE IF NOT EXISTS media_meta (
            uri TEXT PRIMARY KEY,
            source_id TEXT NOT NULL,
            title TEXT NOT NULL,
            thumbnail TEXT,
            duration REAL NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS managed_files (
            path TEXT PRIMARY KEY,
            created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS probe_cache (
            path TEXT PRIMARY KEY,
            size INTEGER NOT NULL,
            modified INTEGER NOT NULL,
            info TEXT NOT NULL
         );",
    )
    .map_err(|e| e.to_string())?;
    let _ = conn.execute("ALTER TABLE jobs ADD COLUMN pid INTEGER", []);
    let _ = conn.execute("ALTER TABLE media_meta ADD COLUMN description TEXT", []);
    let _ = conn.execute("ALTER TABLE media_meta ADD COLUMN tags TEXT", []);
    let _ = conn.execute("ALTER TABLE media_meta ADD COLUMN subtitle_path TEXT", []);
    // JSON object: uploader + MediaDetails captured when an online video was played.
    let _ = conn.execute("ALTER TABLE media_meta ADD COLUMN details TEXT", []);
    // "video" or "short", as the source's extension classified it when played.
    let _ = conn.execute("ALTER TABLE media_meta ADD COLUMN media_kind TEXT", []);
    Ok(conn)
}

#[derive(Serialize)]
pub struct RemoteMediaMeta {
    pub uri: String,
    pub source_id: String,
    pub title: String,
    pub description: Option<String>,
    pub tags: Option<String>,
    pub subtitle_path: Option<String>,
    pub thumbnail: Option<String>,
    pub duration: f64,
    pub progress: f64,
    pub watched: bool,
    pub updated_at: i64,
    pub details: Option<serde_json::Value>,
    /// "video" or "short".
    pub media_kind: String,
}

/// Details are stored as given by the UI, but only as a small JSON object.
fn valid_details(raw: Option<String>) -> Option<String> {
    let raw = raw?;
    if raw.len() > 16 * 1024 {
        return None;
    }
    serde_json::from_str::<serde_json::Value>(&raw)
        .ok()
        .filter(|v| v.is_object())
        .map(|_| raw)
}

#[derive(Serialize)]
pub struct HistoryEntry {
    pub path: String,
    pub watched_at: i64,
}

#[derive(Serialize)]
pub struct AppPaths {
    pub default_root: String,
    pub db_dir: String,
}

#[tauri::command]
pub fn save_progress(
    path: String,
    pos: f64,
    dur: f64,
    db: State<'_, DbState>,
) -> Result<(), String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO progress(path,pos,dur,updated_at) VALUES(?1,?2,?3,?4)
         ON CONFLICT(path) DO UPDATE SET pos=?2, dur=?3, updated_at=?4",
        params![path, pos, dur, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn get_progress(path: String, db: State<'_, DbState>) -> Result<f64, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let pos: f64 = conn
        .query_row(
            "SELECT pos FROM progress WHERE path=?1",
            params![path],
            |r| r.get(0),
        )
        .unwrap_or(0.0);
    Ok(pos)
}

#[tauri::command]
pub fn clear_progress(path: String, db: State<'_, DbState>) -> Result<(), String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM progress WHERE path=?1", params![path])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn mark_watched(path: String, dur: f64, db: State<'_, DbState>) -> Result<(), String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let d = if dur > 1.0 { dur } else { 100.0 };
    conn.execute(
        "INSERT INTO progress(path,pos,dur,updated_at) VALUES(?1,?2,?3,?4)
         ON CONFLICT(path) DO UPDATE SET pos=?2, dur=?3, updated_at=?4",
        params![path, d, d, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn add_history(path: String, db: State<'_, DbState>) -> Result<(), String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO history(path,watched_at) VALUES(?1,?2)",
        params![path, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn list_history(db: State<'_, DbState>) -> Result<Vec<HistoryEntry>, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare("SELECT path, MAX(watched_at) AS last_at FROM history GROUP BY path ORDER BY last_at DESC LIMIT 100")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(HistoryEntry {
                path: r.get(0)?,
                watched_at: r.get(1)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn upsert_media_meta(
    uri: String,
    source_id: String,
    title: String,
    thumbnail: Option<String>,
    duration: f64,
    description: Option<String>,
    tags: Option<String>,
    subtitle_path: Option<String>,
    details: Option<String>,
    media_kind: Option<String>,
    db: State<'_, DbState>,
) -> Result<(), String> {
    let details = valid_details(details);
    let media_kind = media_kind.filter(|k| k == "video" || k == "short");
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO media_meta(uri,source_id,title,thumbnail,duration,description,tags,subtitle_path,updated_at,details,media_kind)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
         ON CONFLICT(uri) DO UPDATE SET
           source_id=?2,
           title=CASE WHEN ?3!='' THEN ?3 ELSE title END,
           thumbnail=COALESCE(?4,thumbnail),
           duration=CASE WHEN ?5>0 THEN ?5 ELSE duration END,
           description=CASE WHEN ?6 IS NULL THEN description WHEN ?6 = '' THEN NULL ELSE ?6 END,
           tags=CASE WHEN ?7 IS NULL THEN tags WHEN ?7 = '' THEN NULL ELSE ?7 END,
           subtitle_path=CASE WHEN ?8 IS NULL THEN subtitle_path WHEN ?8 = '' THEN NULL ELSE ?8 END,
           updated_at=?9,
           details=COALESCE(?10,details),
           media_kind=COALESCE(?11,media_kind)",
        params![uri, source_id, title, thumbnail, duration, description, tags, subtitle_path, now_ms(), details, media_kind],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn list_remote_media(
    app: tauri::AppHandle,
    db: State<'_, DbState>,
) -> Result<Vec<RemoteMediaMeta>, String> {
    // Rows saved before media_kind existed are classified with the rules of
    // the source's extension as installed now.
    let rules = crate::plugins::short_rules(&app);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT m.uri, m.source_id, m.title, m.description, m.tags, m.subtitle_path,
                    m.thumbnail, m.duration, COALESCE(p.pos, 0), COALESCE(p.dur, m.duration), m.updated_at,
                    m.details, m.media_kind
             FROM media_meta m
             LEFT JOIN progress p ON p.path = m.uri
             ORDER BY m.updated_at DESC
             LIMIT 2000",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            let dur: f64 = r.get(7)?;
            let pos: f64 = r.get(8)?;
            let pdur: f64 = r.get(9)?;
            let eff_dur = if pdur > 0.0 { pdur } else { dur };
            let pct = if eff_dur > 0.0 {
                (pos / eff_dur).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let uri: String = r.get(0)?;
            let source_id: String = r.get(1)?;
            let title: String = r.get(2)?;
            let media_kind = match r.get::<_, Option<String>>(12)? {
                Some(k) if k == "video" || k == "short" => k,
                _ => crate::plugins::classify_for_source(&rules, &source_id, &uri, &title, eff_dur),
            };
            Ok(RemoteMediaMeta {
                media_kind,
                uri,
                source_id,
                title,
                description: r.get(3)?,
                tags: r.get(4)?,
                subtitle_path: r.get(5)?,
                thumbnail: r.get(6)?,
                duration: eff_dur,
                progress: pct,
                watched: pct >= 0.95,
                updated_at: r.get(10)?,
                details: r
                    .get::<_, Option<String>>(11)?
                    .and_then(|s| serde_json::from_str(&s).ok()),
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

#[tauri::command]
pub fn clear_history(db: State<'_, DbState>) -> Result<(), String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM history", [])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn get_setting(key: String, db: State<'_, DbState>) -> Result<String, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let v: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key=?1",
            params![key],
            |r| r.get(0),
        )
        .unwrap_or_default();
    Ok(v)
}

#[tauri::command]
pub fn set_setting(
    app: AppHandle,
    key: String,
    value: String,
    db: State<'_, DbState>,
) -> Result<(), String> {
    // Changed only through `set_registry_url`, which asks the user first.
    if key == crate::plugins::REGISTRY_URL_KEY {
        return Err("Đổi Registry URL trong Cài đặt".into());
    }
    {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2",
            params![key, value],
        )
        .map_err(|e| e.to_string())?;
    }
    if key == "library_root" {
        sync_library_root_hint(&app, &value);
    }
    if key == crate::plugins::UI_LANG_KEY {
        crate::plugins::set_ui_language(&value);
    }
    if key == crate::plugins::providers::SEARCH_LIMIT_KEY {
        crate::plugins::providers::set_search_limit(&value);
    }
    Ok(())
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn reset_database(app: AppHandle, db: State<'_, DbState>) -> Result<(), String> {
    {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        for t in ["progress", "history", "jobs", "media_meta", "probe_cache"] {
            let _ = conn.execute(&format!("DELETE FROM {t}"), []);
        }
    }
    if let Some(d) = db_path(&app).parent().map(|p| p.join("thumbs")) {
        let _ = std::fs::remove_dir_all(&d);
    }
    Ok(())
}

#[tauri::command]
pub fn app_paths(app: AppHandle, db: State<'_, DbState>) -> Result<AppPaths, String> {
    let db_file = db_path(&app);
    let default_root = app
        .path()
        .video_dir()
        .map(|p| p.join("AnnnTube"))
        .unwrap_or_else(|_| {
            std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join("videos")
        });
    let _ = std::fs::create_dir_all(&default_root);
    let default_str = default_root.to_string_lossy().to_string();
    let active_root =
        db.0.lock()
            .ok()
            .and_then(|conn| {
                conn.query_row(
                    "SELECT value FROM settings WHERE key='library_root'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .ok()
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| default_str.clone());
    sync_library_root_hint(&app, &active_root);
    Ok(AppPaths {
        default_root: default_str,
        db_dir: db_file
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
    })
}

fn write_utf16le_file(path: &Path, content: &str) -> std::io::Result<()> {
    let mut bytes = Vec::with_capacity(2 + content.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]); // UTF-16LE BOM for Unicode NSIS FileReadUTF16LE
    for u in content.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(path, bytes)
}

fn normalize_dir_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\");
    s.trim_end_matches('\\').to_lowercase()
}

pub fn is_safe_removable_library_dir(path: &Path, protected: &[PathBuf]) -> bool {
    let trimmed = path.to_string_lossy().trim().to_string();
    if trimmed.is_empty() {
        return false;
    }
    let key = normalize_dir_key(path);
    // Reject drive roots (e.g. C:\, D:\) or shallow top-level directories across all OSes
    let depth = key.split('\\').filter(|s| !s.is_empty()).count();
    if depth <= 2 {
        return false;
    }
    if matches!(
        key.as_str(),
        "c:\\windows"
            | "c:\\program files"
            | "c:\\program files (x86)"
            | "c:\\users"
            | "c:\\programdata"
    ) {
        return false;
    }
    for p in protected {
        if normalize_dir_key(p) == key {
            return false;
        }
    }
    true
}

fn sync_managed_files_txt(app: &AppHandle, conn: &Connection) {
    let Some(app_dir) = db_path(app).parent().map(|p| p.to_path_buf()) else {
        return;
    };
    let manifest = app_dir.join("managed_files.txt");
    let mut lines = Vec::new();
    if let Ok(mut stmt) = conn.prepare("SELECT path FROM managed_files ORDER BY created_at ASC") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for p in rows.flatten() {
                let t = p.trim();
                if !t.is_empty() && !t.contains('\r') && !t.contains('\n') {
                    lines.push(t.to_string());
                }
            }
        }
    }
    if lines.is_empty() {
        let _ = std::fs::remove_file(&manifest);
    } else {
        let _ = write_utf16le_file(&manifest, &format!("{}\r\n", lines.join("\r\n")));
    }
}

pub fn record_managed_file(app: &AppHandle, path_str: &str) {
    let p = path_str.trim();
    if p.is_empty() {
        return;
    }
    let Some(db) = app.try_state::<DbState>() else {
        return;
    };
    let Ok(conn) = db.0.lock() else {
        return;
    };
    let _ = conn.execute(
        "INSERT INTO managed_files(path, created_at) VALUES(?1, ?2)
         ON CONFLICT(path) DO NOTHING",
        params![p, now_ms()],
    );
    sync_managed_files_txt(app, &conn);
}

pub fn remove_managed_file(app: &AppHandle, path_str: &str) {
    let p = path_str.trim();
    if p.is_empty() {
        return;
    }
    let Some(db) = app.try_state::<DbState>() else {
        return;
    };
    let Ok(conn) = db.0.lock() else {
        return;
    };
    let _ = conn.execute("DELETE FROM managed_files WHERE path=?1", params![p]);
    sync_managed_files_txt(app, &conn);
}

fn sync_library_root_hint(app: &AppHandle, path_str: &str) {
    let Some(app_dir) = db_path(app).parent().map(|p| p.to_path_buf()) else {
        return;
    };
    let hint_file = app_dir.join("library_root.txt");
    let target = PathBuf::from(path_str.trim());
    let mut protected = Vec::new();
    for maybe in [
        app.path().home_dir().ok(),
        app.path().desktop_dir().ok(),
        app.path().document_dir().ok(),
        app.path().download_dir().ok(),
        app.path().picture_dir().ok(),
        app.path().audio_dir().ok(),
        app.path().video_dir().ok(),
    ]
    .into_iter()
    .flatten()
    {
        protected.push(maybe);
    }
    if target.is_dir() && is_safe_removable_library_dir(&target, &protected) {
        let _ = write_utf16le_file(&hint_file, &target.to_string_lossy());
    } else {
        let _ = std::fs::remove_file(&hint_file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_init_is_idempotent_and_uses_wal() {
        let dir = std::env::temp_dir().join(format!("annntube_test_{}", now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("test.db");
        let conn = init_db_at(&p).expect("init_db_at failed");
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        drop(conn);
        let _ = init_db_at(&p).expect("second init_db_at failed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn details_must_be_a_small_json_object() {
        assert!(valid_details(Some(r#"{"uploader":"A","view_count":3}"#.into())).is_some());
        assert_eq!(valid_details(Some("[1,2]".into())), None);
        assert_eq!(valid_details(Some("not json".into())), None);
        assert_eq!(
            valid_details(Some(format!(r#"{{"d":"{}"}}"#, "x".repeat(20_000)))),
            None
        );
        assert_eq!(valid_details(None), None);
    }

    #[test]
    fn media_meta_upsert_and_progress_join_work() {
        let dir = std::env::temp_dir().join(format!("annntube_meta_{}", now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("test.db");
        let conn = init_db_at(&p).unwrap();

        conn.execute(
            "INSERT INTO media_meta(uri,source_id,title,duration,description,tags,subtitle_path,updated_at)
             VALUES('D:\\v\\a.mp4','local','Ep 1',100.0,'desc','anime','D:\\v\\a.srt',1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO progress(path,pos,dur,updated_at) VALUES('D:\\v\\a.mp4',95.0,100.0,2)",
            [],
        )
        .unwrap();

        let (title, pct): (String, f64) = conn
            .query_row(
                "SELECT m.title, COALESCE(p.pos,0)/COALESCE(p.dur,m.duration)
                 FROM media_meta m LEFT JOIN progress p ON p.path = m.uri
                 WHERE m.uri='D:\\v\\a.mp4'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(title, "Ep 1");
        assert!(pct >= 0.95);

        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_removable_library_dir_blocks_roots_and_protected_dirs() {
        let protected = vec![
            PathBuf::from("C:\\Users\\demo\\Videos"),
            PathBuf::from("C:\\Users\\demo\\Desktop"),
            PathBuf::from("C:\\Users\\demo\\Downloads"),
        ];
        assert!(!is_safe_removable_library_dir(
            Path::new("C:\\"),
            &protected
        ));
        assert!(!is_safe_removable_library_dir(
            Path::new("D:\\"),
            &protected
        ));
        assert!(!is_safe_removable_library_dir(
            Path::new("C:\\Windows"),
            &protected
        ));
        assert!(!is_safe_removable_library_dir(
            Path::new("C:\\Users\\demo\\Videos\\"),
            &protected
        ));
        assert!(!is_safe_removable_library_dir(
            Path::new("C:\\Users\\demo\\Downloads"),
            &protected
        ));
        assert!(is_safe_removable_library_dir(
            Path::new("C:\\Users\\demo\\Videos\\AnnnTube"),
            &protected
        ));
        assert!(is_safe_removable_library_dir(
            Path::new("D:\\Media\\AnnnTube"),
            &protected
        ));
    }

    #[test]
    fn write_utf16le_file_preserves_vietnamese_paths() {
        let dir = std::env::temp_dir().join(format!("annntube_u16_{}", now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("managed.txt");
        let sample = "D:\\Thư viện\\Sơn Tùng M-TP.mp4\r\n";
        write_utf16le_file(&p, sample).unwrap();
        let raw = std::fs::read(&p).unwrap();
        assert_eq!(&raw[..2], &[0xFF, 0xFE]);
        let units: Vec<u16> = raw[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        assert_eq!(String::from_utf16(&units).unwrap(), sample);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
