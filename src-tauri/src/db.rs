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

pub fn init_db_at(path: &Path) -> Result<Connection, String> {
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
    migrate(&conn)?;
    Ok(conn)
}

/// The schema version this build writes, kept in SQLite's `user_version`.
const SCHEMA_VERSION: i64 = 8;

/// Brings an older database up to `SCHEMA_VERSION`, one step at a time, each
/// step in a transaction with the version it reaches. A database from a newer
/// build is left as it is: its extra columns and indexes do not get in the
/// way of this one.
fn migrate(conn: &Connection) -> Result<(), String> {
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    if version < 1 {
        // Columns added before versions were kept. Databases made then have
        // some of them already, so a column that exists is not an error.
        for column in [
            "jobs ADD COLUMN pid INTEGER",
            "media_meta ADD COLUMN description TEXT",
            "media_meta ADD COLUMN tags TEXT",
            "media_meta ADD COLUMN subtitle_path TEXT",
            // JSON object: uploader + MediaDetails captured when an online video was played.
            "media_meta ADD COLUMN details TEXT",
            // "video" or "short", as the source's extension classified it when played.
            "media_meta ADD COLUMN media_kind TEXT",
        ] {
            if let Err(e) = conn.execute(&format!("ALTER TABLE {column}"), []) {
                if !e.to_string().contains("duplicate column") {
                    return Err(err!("db.upgrade", e = e));
                }
            }
        }
        set_schema_version(conn, 1)?;
    }
    if version < 2 {
        // Indexes for what is read most: the history by video and by time,
        // and the newest online videos and library files for recommendations.
        upgrade(
            conn,
            2,
            "CREATE INDEX IF NOT EXISTS history_path_watched ON history(path, watched_at);
             CREATE INDEX IF NOT EXISTS history_watched ON history(watched_at);
             CREATE INDEX IF NOT EXISTS media_meta_updated ON media_meta(updated_at);
             CREATE INDEX IF NOT EXISTS probe_cache_modified ON probe_cache(modified);",
        )?;
    }
    if version < 3 {
        // How many times each video was watched, whether it was watched as a
        // Short, and what the user asked recommendations to leave out: a
        // video by its link, or a channel by its lowercase name within a source.
        // `rec_arm` and `rec_shown` are what the feed learns from what it
        // showed and what of it was watched (see `plugins::bandit`).
        upgrade(
            conn,
            3,
            "ALTER TABLE history ADD COLUMN plays INTEGER NOT NULL DEFAULT 1;
             ALTER TABLE history ADD COLUMN short INTEGER NOT NULL DEFAULT 0;
             CREATE TABLE IF NOT EXISTS rec_hidden (
                kind TEXT NOT NULL,
                source_id TEXT NOT NULL,
                value TEXT NOT NULL,
                label TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                PRIMARY KEY (kind, source_id, value)
             );
             CREATE TABLE IF NOT EXISTS rec_arm (
                arm TEXT PRIMARY KEY,
                shown REAL NOT NULL,
                won REAL NOT NULL,
                at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS rec_shown (
                link TEXT PRIMARY KEY,
                arms TEXT NOT NULL,
                at INTEGER NOT NULL
             );",
        )?;
    }
    if version < 4 {
        // What a recommended video was credited for once opened, which grows
        // as it is watched; null until then.
        upgrade(conn, 4, "ALTER TABLE rec_shown ADD COLUMN credited REAL;")?;
    }
    if version < 5 {
        // What the user set aside to watch later (since version 7 one of the
        // `playlists`), and what they follow with the videos found there (see
        // `plugins::follows`). `link` is an address as it is compared;
        // `old`: it was there before the list was followed.
        upgrade(
            conn,
            5,
            "CREATE TABLE IF NOT EXISTS watch_later (
                link TEXT PRIMARY KEY,
                uri TEXT NOT NULL,
                source_id TEXT NOT NULL,
                title TEXT NOT NULL,
                thumbnail TEXT,
                duration REAL NOT NULL DEFAULT 0,
                media_kind TEXT NOT NULL,
                details TEXT,
                added_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS follows (
                link TEXT PRIMARY KEY,
                url TEXT NOT NULL,
                source_id TEXT NOT NULL,
                kind TEXT NOT NULL,
                title TEXT NOT NULL,
                thumbnail TEXT,
                added_at INTEGER NOT NULL,
                checked_at INTEGER,
                tried_at INTEGER,
                failed INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS follow_items (
                follow TEXT NOT NULL,
                link TEXT NOT NULL,
                item TEXT NOT NULL,
                at INTEGER NOT NULL,
                found_at INTEGER NOT NULL,
                old INTEGER NOT NULL,
                listed_at INTEGER NOT NULL,
                PRIMARY KEY (follow, link)
             );
             CREATE INDEX IF NOT EXISTS follow_items_at ON follow_items(at);",
        )?;
    }
    if version < 6 {
        // Captions made from the sound of a video (see `captions`), as JSON.
        upgrade(
            conn,
            6,
            "CREATE TABLE IF NOT EXISTS captions (
                uri TEXT NOT NULL,
                service TEXT NOT NULL,
                lang TEXT NOT NULL,
                made TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (uri, service, lang)
             );",
        )?;
    }
    if version < 7 {
        // The user's lists of videos (see `playlists`). Watch later is one,
        // the latest added first; its old table stays for an older build.
        upgrade(
            conn,
            7,
            "CREATE TABLE IF NOT EXISTS playlists (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS playlist_items (
                playlist TEXT NOT NULL,
                link TEXT NOT NULL,
                uri TEXT NOT NULL,
                source_id TEXT NOT NULL,
                title TEXT NOT NULL,
                thumbnail TEXT,
                duration REAL NOT NULL DEFAULT 0,
                media_kind TEXT NOT NULL,
                details TEXT,
                added_at INTEGER NOT NULL,
                place INTEGER NOT NULL,
                PRIMARY KEY (playlist, link)
             );
             INSERT INTO playlist_items
                SELECT 'later', link, uri, source_id, title, thumbnail, duration, media_kind,
                       details, added_at, ROW_NUMBER() OVER (ORDER BY added_at DESC, rowid DESC)
                FROM watch_later;
             DELETE FROM watch_later;",
        )?;
    }
    if version < 8 {
        // The user's lists stand in the order the user puts them.
        upgrade(
            conn,
            8,
            "ALTER TABLE playlists ADD COLUMN place INTEGER NOT NULL DEFAULT 0;
             UPDATE playlists SET place = rowid;",
        )?;
    }
    Ok(())
}

/// Runs one step of `migrate`, which leaves the database at version `to`, or
/// as it was when any of it fails.
fn upgrade(conn: &Connection, to: i64, sql: &str) -> Result<(), String> {
    let step = || {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", to)?;
        tx.commit()
    };
    step().map_err(|e| err!("db.upgrade", e = e))
}

fn set_schema_version(conn: &Connection, v: i64) -> Result<(), String> {
    conn.execute_batch(&format!("PRAGMA user_version = {v};"))
        .map_err(|e| e.to_string())
}

/// Videos kept in the history; older ones are forgotten.
const HISTORY_LIMIT: i64 = 2000;

/// How long an online video's details stay after it was last played when
/// nothing refers to it any more.
const ONLINE_META_GRACE_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// The share of a video after which it counts as watched to the end.
pub const WATCHED_SHARE: f64 = 0.95;

/// Forgets the details (title, picture, description...) saved for online
/// videos that are neither in the history nor half-watched, last played
/// before `before` (ms). They are kept only to show and recommend what the
/// user watched, so without that they would only pile up. Library files are
/// left alone. Returns how many went.
pub fn prune_online_meta(conn: &Connection, before: i64) -> Result<usize, String> {
    let gone = conn.execute(
        "DELETE FROM media_meta
         WHERE source_id <> 'local'
           AND (uri LIKE 'http://%' OR uri LIKE 'https://%')
           AND updated_at < ?1
           AND NOT EXISTS (SELECT 1 FROM history h WHERE h.path = media_meta.uri)
           AND NOT EXISTS (SELECT 1 FROM progress p
                           WHERE p.path = media_meta.uri AND NOT (p.dur > 1 AND p.pos >= p.dur * ?2))",
        params![before, WATCHED_SHARE],
    )
    .map_err(|e| e.to_string())?;
    // The captions made of a video hold all that was said in it.
    conn.execute(
        "DELETE FROM captions
         WHERE (uri LIKE 'http://%' OR uri LIKE 'https://%')
           AND updated_at < ?1
           AND NOT EXISTS (SELECT 1 FROM media_meta m WHERE m.uri = captions.uri)",
        params![before],
    )
    .map_err(|e| e.to_string())?;
    Ok(gone)
}

/// `prune_online_meta` for what was last played over a month ago.
pub fn prune_old_online_meta(conn: &Connection) -> Result<usize, String> {
    prune_online_meta(conn, now_ms() - ONLINE_META_GRACE_MS)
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
pub(crate) fn valid_details(raw: Option<String>) -> Option<String> {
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
    crate::plugins::credit_watching(&conn, &path, pos / dur, now_ms());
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
    crate::plugins::credit_watching(&conn, &path, 1.0, now_ms());
    Ok(())
}

#[tauri::command]
pub fn add_history(
    path: String,
    short: Option<bool>,
    db: State<'_, DbState>,
) -> Result<(), String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let (now, short) = (now_ms(), short.unwrap_or(false));
    record_watch(&conn, &path, now, short)?;
    crate::plugins::credit_recommendation(&conn, &path, short, now);
    Ok(())
}

/// One row a video, at its last watch, with how many times it was watched:
/// the history grows with the videos watched, not with every time one is.
/// Past `HISTORY_LIMIT` videos the ones watched longest ago are dropped.
/// `short`: watched in the Shorts player; a video once watched so stays a Short.
pub(crate) fn record_watch(
    conn: &Connection,
    path: &str,
    at: i64,
    short: bool,
) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO history(path,watched_at,plays,short) \
         VALUES(?1,?2,1 + (SELECT COALESCE(SUM(plays),0) FROM history WHERE path=?1), \
         MAX(?3, (SELECT COALESCE(MAX(short),0) FROM history WHERE path=?1)))",
        params![path, at, short],
    )
    .map_err(|e| e.to_string())?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "DELETE FROM history WHERE path=?1 AND id<?2",
        params![path, id],
    )
    .map_err(|e| e.to_string())?;
    trim_history(&tx).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

/// Drops the videos watched longest ago past `HISTORY_LIMIT`.
pub(crate) fn trim_history(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM history WHERE id NOT IN \
         (SELECT id FROM history ORDER BY watched_at DESC, id DESC LIMIT ?1)",
        params![HISTORY_LIMIT],
    )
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

/// What was saved of the videos: every library video's (its title, notes and
/// subtitles must not depend on how many others there are) and the online ones
/// watched last.
const SAVED_MEDIA_SQL: &str =
    "SELECT m.uri, m.source_id, m.title, m.description, m.tags, m.subtitle_path,
            m.thumbnail, m.duration, COALESCE(p.pos, 0), COALESCE(p.dur, m.duration), m.updated_at,
            m.details, m.media_kind
     FROM media_meta m
     LEFT JOIN progress p ON p.path = m.uri
     WHERE m.source_id = 'local' OR m.uri IN (
         SELECT uri FROM media_meta WHERE source_id <> 'local'
         ORDER BY updated_at DESC LIMIT ?1)
     ORDER BY m.updated_at DESC";
const MAX_ONLINE_MEDIA: u32 = 2000;

#[tauri::command]
pub fn list_remote_media(
    app: tauri::AppHandle,
    db: State<'_, DbState>,
) -> Result<Vec<RemoteMediaMeta>, String> {
    // Rows saved before media_kind existed are classified with the rules of
    // the source's extension as installed now.
    let rules = crate::plugins::short_rules(&app);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn.prepare(SAVED_MEDIA_SQL).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([MAX_ONLINE_MEDIA], |r| {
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
                watched: pct >= WATCHED_SHARE,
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
    forget_history(&conn)?;
    crate::captions::history_cleared();
    Ok(())
}

fn forget_history(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM history", [])
        .map_err(|e| e.to_string())?;
    // What the feed learned from the history goes with it, and what was
    // saved of the online videos watched, unless one is still half-watched.
    for t in ["rec_arm", "rec_shown"] {
        let _ = conn.execute(&format!("DELETE FROM {t}"), []);
    }
    prune_online_meta(conn, i64::MAX)?;
    // The place reached in a finished one still names its link.
    conn.execute(
        "DELETE FROM progress
         WHERE (path LIKE 'http://%' OR path LIKE 'https://%')
           AND dur > 1 AND pos >= dur * ?1",
        params![WATCHED_SHARE],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// A stored setting; `None` when it was never set.
pub fn setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row(
        "SELECT value FROM settings WHERE key=?1",
        params![key],
        |r| r.get(0),
    )
    .ok()
}

pub fn write_setting(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2",
        params![key, value],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

pub fn remove_setting(conn: &Connection, key: &str) -> Result<(), String> {
    conn.execute("DELETE FROM settings WHERE key=?1", params![key])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Does `work`, all of it or nothing.
pub(crate) fn at_once<T>(
    conn: &Connection,
    work: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let done = work()?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(done)
}

#[tauri::command]
pub fn get_setting(key: String, db: State<'_, DbState>) -> Result<String, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    Ok(setting(&conn, &key).unwrap_or_default())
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
        return Err(err!("settings.registryUrl"));
    }
    {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        write_setting(&conn, &key, &value)?;
    }
    setting_changed(&app, &key, &value);
    Ok(())
}

/// Tells those who keep a setting of their own that it is another now.
pub(crate) fn setting_changed(app: &AppHandle, key: &str, value: &str) {
    if key == "library_root" {
        sync_library_root_hint(app, value);
    }
    if key == crate::plugins::UI_LANG_KEY {
        crate::plugins::set_ui_language(value);
    }
    if key == crate::plugins::providers::SEARCH_LIMIT_KEY {
        crate::plugins::providers::set_search_limit(value);
    }
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn reset_database(app: AppHandle, db: State<'_, DbState>) -> Result<(), String> {
    // Its job would come back into the emptied list, without its record.
    if crate::compress::is_compress_running() {
        return Err(err!("compress.running"));
    }
    {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        for t in [
            "progress",
            "history",
            "jobs",
            "media_meta",
            "probe_cache",
            "rec_hidden",
            "rec_arm",
            "rec_shown",
            // An older build may have filled it since.
            "watch_later",
            "playlists",
            "playlist_items",
            "follows",
            "follow_items",
            "captions",
        ] {
            tx.execute(&format!("DELETE FROM {t}"), [])
                .map_err(|e| e.to_string())?;
        }
        // The backups made so far are left alone from now on: those of the
        // emptied app must not take their places.
        remove_setting(&tx, crate::backup::ID_KEY)?;
        tx.commit().map_err(|e| e.to_string())?;
        crate::captions::history_cleared();
    }
    if let Some(d) = db_path(&app).parent().map(|p| p.join("thumbs")) {
        let _ = std::fs::remove_dir_all(&d);
    }
    Ok(())
}

fn default_library_root(app: &AppHandle) -> PathBuf {
    let videos = app.path().video_dir().map(|p| p.join("AnnnTube"));
    videos.unwrap_or_else(|_| {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("videos")
    })
}

/// The library's folder: the one chosen, or the app's own.
pub fn library_root(app: &AppHandle, conn: &Connection) -> PathBuf {
    setting(conn, "library_root")
        .filter(|s| !s.trim().is_empty())
        .map_or_else(|| default_library_root(app), PathBuf::from)
}

#[tauri::command]
pub fn app_paths(app: AppHandle, db: State<'_, DbState>) -> Result<AppPaths, String> {
    let db_file = db_path(&app);
    let default_root = default_library_root(&app);
    let _ = std::fs::create_dir_all(&default_root);
    let active_root = match db.0.lock() {
        Ok(conn) => library_root(&app, &conn),
        Err(_) => default_root.clone(),
    };
    sync_library_root_hint(&app, &active_root.to_string_lossy());
    Ok(AppPaths {
        default_root: default_root.to_string_lossy().to_string(),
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

/// Whether the app added this file to the library (downloaded or imported).
pub fn is_managed_file(app: &AppHandle, path_str: &str) -> bool {
    let Some(db) = app.try_state::<DbState>() else {
        return false;
    };
    let Ok(conn) = db.0.lock() else {
        return false;
    };
    conn.query_row(
        "SELECT 1 FROM managed_files WHERE path=?1",
        params![path_str.trim()],
        |_| Ok(()),
    )
    .is_ok()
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

    fn temp_db(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("annntube_{name}_{}", now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        dir.join("test.db")
    }

    /// Windows deletes no file that is open.
    fn remove_db(conn: Connection, file: &Path) {
        drop(conn);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    fn user_version(conn: &Connection) -> i64 {
        conn.query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn an_old_database_is_brought_up_to_date() {
        let p = temp_db("migrate");
        {
            // As a build from before versions left it: no version, some of
            // the added columns there already, the same video watched twice.
            let c = Connection::open(&p).unwrap();
            c.execute_batch(
                "CREATE TABLE history (id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT NOT NULL, watched_at INTEGER NOT NULL);
                 CREATE TABLE media_meta (uri TEXT PRIMARY KEY, source_id TEXT NOT NULL, title TEXT NOT NULL,
                    thumbnail TEXT, duration REAL NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL, description TEXT);
                 INSERT INTO history(path, watched_at) VALUES('a.mp4', 1), ('a.mp4', 2);
                 INSERT INTO media_meta(uri, source_id, title, updated_at, description) VALUES('u', 's', 't', 1, 'd');",
            )
            .unwrap();
        }
        let c = init_db_at(&p).expect("migrates");
        assert_eq!(user_version(&c), SCHEMA_VERSION);
        let count = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(
            count("SELECT COUNT(*) FROM history"),
            2,
            "migrating keeps every row"
        );
        assert_eq!(count("SELECT SUM(plays) FROM history"), 2);
        assert_eq!(count("SELECT COUNT(*) FROM rec_hidden"), 0);
        assert_eq!(
            count("SELECT COUNT(*) FROM media_meta WHERE description='d' AND media_kind IS NULL"),
            1
        );
        assert_eq!(
            count(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name LIKE 'history_%'"
            ),
            2
        );
        let plan: String = c
            .query_row(
                "EXPLAIN QUERY PLAN SELECT path, MAX(watched_at) FROM history GROUP BY path",
                [],
                |r| r.get(3),
            )
            .unwrap();
        assert!(plan.contains("history_path_watched"), "{plan}");
        drop(c);
        // Opening again changes nothing.
        let c = init_db_at(&p).unwrap();
        assert_eq!(user_version(&c), SCHEMA_VERSION);
        remove_db(c, &p);
    }

    #[test]
    fn watch_later_becomes_a_list_in_the_same_order() {
        let p = temp_db("later");
        let c = init_db_at(&p).unwrap();
        c.execute_batch(
            "DROP TABLE playlists; DROP TABLE playlist_items; PRAGMA user_version = 6;
             INSERT INTO watch_later(link,uri,source_id,title,media_kind,added_at)
             VALUES('a','a','s','A','video',1), ('b','b','s','B','video',3), ('c','c','s','C','video',2);",
        )
        .unwrap();
        drop(c);
        let c = init_db_at(&p).expect("migrates");
        let links: Vec<String> = c
            .prepare("SELECT link FROM playlist_items WHERE playlist='later' ORDER BY place")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(links, ["b", "c", "a"]);
        remove_db(c, &p);
    }

    #[test]
    fn a_newer_database_is_left_as_it_is() {
        let p = temp_db("newer");
        init_db_at(&p)
            .unwrap()
            .execute_batch("PRAGMA user_version = 99;")
            .unwrap();
        let c = init_db_at(&p).expect("opens");
        assert_eq!(user_version(&c), 99);
        remove_db(c, &p);
    }

    #[test]
    fn the_history_keeps_each_video_once_and_is_bounded() {
        let c = init_db_at(Path::new(":memory:")).unwrap();
        record_watch(&c, "a.mp4", 1, true).unwrap();
        record_watch(&c, "b.mp4", 2, false).unwrap();
        record_watch(&c, "a.mp4", 3, false).unwrap();
        let rows: Vec<(String, i64)> = c
            .prepare("SELECT path, watched_at FROM history ORDER BY watched_at")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(rows, vec![("b.mp4".into(), 2), ("a.mp4".into(), 3)]);
        let plays = |path: &str| -> i64 {
            c.query_row("SELECT plays FROM history WHERE path=?1", [path], |r| {
                r.get(0)
            })
            .unwrap()
        };
        assert_eq!(
            (plays("a.mp4"), plays("b.mp4")),
            (2, 1),
            "watching again counts"
        );
        let short = |path: &str| -> bool {
            c.query_row("SELECT short FROM history WHERE path=?1", [path], |r| {
                r.get(0)
            })
            .unwrap()
        };
        assert!(short("a.mp4"), "a Short stays one when watched again");
        assert!(!short("b.mp4"));
        for i in 0..HISTORY_LIMIT + 5 {
            record_watch(&c, &format!("v{i}.mp4"), 10 + i, false).unwrap();
        }
        let count: i64 = c
            .query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, HISTORY_LIMIT);
        let oldest: i64 = c
            .query_row("SELECT MIN(watched_at) FROM history", [], |r| r.get(0))
            .unwrap();
        assert_eq!(oldest, 15);
    }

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
    fn clearing_the_history_forgets_online_videos_watched_to_the_end() {
        let dir = std::env::temp_dir().join(format!("annntube_forget_{}", now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let conn = init_db_at(&dir.join("test.db")).unwrap();
        conn.execute_batch(
            "INSERT INTO media_meta(uri,source_id,title,updated_at) VALUES
               ('https://s.example/end', 'yt', 'Watched to the end', 100),
               ('https://s.example/half', 'yt', 'Half-watched', 100);
             INSERT INTO history(path,watched_at) VALUES
               ('https://s.example/end', 100), ('https://s.example/half', 100);
             INSERT INTO progress(path,pos,dur,updated_at) VALUES
               ('https://s.example/end', 599, 600, 100),
               ('https://s.example/half', 300, 600, 100),
               ('D:\\v\\a.mp4', 600, 600, 100);
             INSERT INTO captions(uri,service,lang,made,updated_at) VALUES
               ('https://s.example/end', 'c', 'vi', '{}', 100),
               ('https://s.example/half', 'c', 'vi', '{}', 100),
               ('D:\\v\\a.mp4', 'c', 'vi', '{}', 100);",
        )
        .unwrap();
        // While the history has it, it stays.
        assert_eq!(prune_online_meta(&conn, i64::MAX).unwrap(), 0);
        forget_history(&conn).unwrap();
        let all = |sql: &str| -> Vec<String> {
            let mut st = conn.prepare(sql).unwrap();
            st.query_map([], |r| r.get(0)).unwrap().flatten().collect()
        };
        assert_eq!(
            all("SELECT uri FROM media_meta"),
            ["https://s.example/half"]
        );
        for list in [
            "SELECT path FROM progress ORDER BY path",
            "SELECT uri FROM captions ORDER BY uri",
        ] {
            assert_eq!(
                all(list),
                ["D:\\v\\a.mp4", "https://s.example/half"],
                "a library file keeps being watched"
            );
        }
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn online_details_go_once_nothing_refers_to_them() {
        let conn = init_db_at(Path::new(":memory:")).unwrap();
        conn.execute_batch(
            "INSERT INTO media_meta(uri,source_id,title,updated_at) VALUES
               ('https://s.example/old', 'yt', 'Old, forgotten', 100),
               ('https://s.example/new', 'yt', 'Played lately', 900),
               ('https://s.example/hist', 'yt', 'In the history', 100),
               ('https://s.example/half', 'yt', 'Half-watched', 100),
               ('D:\\v\\a.mp4', 'local', 'Library file', 100),
               ('https://s.example/lib', 'local', 'Imported with a link', 100);
             INSERT INTO history(path,watched_at) VALUES('https://s.example/hist', 100);
             INSERT INTO progress(path,pos,dur,updated_at) VALUES('https://s.example/half', 30, 600, 100);
             INSERT INTO captions(uri,service,lang,made,updated_at) VALUES
               ('https://s.example/old', 'c', 'vi', '{}', 100),
               ('https://s.example/hist', 'c', 'vi', '{}', 100),
               ('D:\\v\\a.mp4', 'c', 'vi', '{}', 100);",
        )
        .unwrap();
        let left = |conn: &Connection| -> Vec<String> {
            let mut st = conn
                .prepare("SELECT uri FROM media_meta ORDER BY uri")
                .unwrap();
            st.query_map([], |r| r.get(0)).unwrap().flatten().collect()
        };
        assert_eq!(prune_online_meta(&conn, 500).unwrap(), 1);
        assert!(!left(&conn).contains(&"https://s.example/old".to_string()));
        assert_eq!(left(&conn).len(), 5);
        let captions: i64 = conn
            .query_row("SELECT COUNT(*) FROM captions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(captions, 2, "the captions of a forgotten video go with it");
        // Clearing the history takes what it kept, whatever its age, except
        // what is still half-watched.
        conn.execute("DELETE FROM history", []).unwrap();
        assert_eq!(prune_online_meta(&conn, i64::MAX).unwrap(), 2);
        assert_eq!(
            left(&conn),
            vec![
                "D:\\v\\a.mp4".to_string(),
                "https://s.example/half".to_string(),
                "https://s.example/lib".to_string(),
            ]
        );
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
    fn library_videos_keep_their_titles_however_many_online_ones_there_are() {
        let conn = init_db_at(Path::new(":memory:")).unwrap();
        conn.execute_batch(
            "INSERT INTO media_meta(uri,source_id,title,updated_at) VALUES
               ('D:\\v\\a.mp4', 'local', 'Renamed long ago', 1),
               ('D:\\v\\b.mp4', 'local', 'Renamed too', 2),
               ('https://s.example/1', 'yt', 'One', 10),
               ('https://s.example/2', 'yt', 'Two', 20),
               ('https://s.example/3', 'yt', 'Three', 30);",
        )
        .unwrap();
        let titles: Vec<String> = conn
            .prepare(SAVED_MEDIA_SQL)
            .unwrap()
            .query_map([2], |r| r.get(2))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(titles, ["Three", "Two", "Renamed too", "Renamed long ago"]);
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
