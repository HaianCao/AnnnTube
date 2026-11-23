use crate::utils::now_ms;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::PathBuf;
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
         );",
    )
    .map_err(|e| e.to_string())?;
    let _ = conn.execute("ALTER TABLE jobs ADD COLUMN pid INTEGER", []);
    Ok(conn)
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
pub fn set_setting(key: String, value: String, db: State<'_, DbState>) -> Result<(), String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2",
        params![key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn reset_database(app: AppHandle, db: State<'_, DbState>) -> Result<(), String> {
    {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        for t in ["progress", "history", "jobs"] {
            let _ = conn.execute(&format!("DELETE FROM {t}"), []);
        }
    }
    if let Some(d) = db_path(&app).parent().map(|p| p.join("thumbs")) {
        let _ = std::fs::remove_dir_all(&d);
    }
    Ok(())
}

#[tauri::command]
pub fn app_paths(app: AppHandle) -> Result<AppPaths, String> {
    let db = db_path(&app);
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
    Ok(AppPaths {
        default_root: default_root.to_string_lossy().to_string(),
        db_dir: db
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
    })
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
}
