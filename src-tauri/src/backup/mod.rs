//! A copy of what the user would miss on another computer or after a reset,
//! in one file: what they follow, their playlists, history, places reached,
//! notes, preferences and which extensions they have. Never in it: videos,
//! sign-ins, the cookies' browser, and the secret settings of extensions.
//!
//! Written when the user asks (`export_backup`) or by itself into a folder of
//! theirs (`schedule`). Restoring adds to what is there (`merge`). Another
//! computer of the user gets the same, without a file (`pair`).

mod merge;
mod schedule;

pub use schedule::*;

use crate::db::DbState;
use crate::plugins::{self, registry};
use crate::utils::{is_local_http, is_web_link, now_ms};
use rusqlite::{Connection, Row};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State};

/// What the file says it is, and the form of what is in it: raised when an
/// older build could not read it rightly.
const APP: &str = "AnnnTube";
const FORMAT: u32 = 1;
/// Far more than a library ever has; a larger file is something else.
pub const MAX_BYTES: usize = 512 * 1024 * 1024;

/// The preferences kept, all others being of this computer, of an account, or
/// something the user must be asked about.
const PREFERENCES: [&str; 12] = [
    plugins::UI_LANG_KEY,
    plugins::providers::SEARCH_LIMIT_KEY,
    "annntube_theme",
    "annntube_theme_extension",
    "annntube_theme_decor",
    "annntube_subtitle_style",
    "annntube_volume",
    "annntube_muted",
    "annntube_enhance",
    "annntube_compress_preset",
    "annntube_keep_searches",
    "annntube_online_suggestions",
];

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Backup {
    app: String,
    format: u32,
    made_at: i64,
    app_version: String,
    settings: BTreeMap<String, String>,
    extensions: Vec<Extension>,
    follows: Vec<Follow>,
    playlists: Vec<Playlist>,
    history: Vec<Watched>,
    progress: Vec<Reached>,
    media: Vec<Media>,
    hidden: Vec<Hidden>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Extension {
    id: String,
    name: String,
    #[serde(default)]
    settings: Map<String, Value>,
    /// API keys and the like, only for another computer and when the user
    /// wants it: never in a file.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    secrets: Map<String, Value>,
    /// The user is signed in to it there. Only for another computer, to say
    /// where to sign in there too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    signed_in: bool,
}

#[derive(Serialize, Deserialize)]
struct Follow {
    url: String,
    source_id: String,
    kind: String,
    title: String,
    thumbnail: Option<String>,
    added_at: i64,
}

#[derive(Serialize, Deserialize)]
struct Playlist {
    id: String,
    /// Empty for Watch later.
    name: String,
    created_at: i64,
    updated_at: i64,
    videos: Vec<Listed>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Listed {
    uri: String,
    source_id: String,
    title: String,
    thumbnail: Option<String>,
    duration: f64,
    media_kind: String,
    details: Option<String>,
    added_at: i64,
}

#[derive(Serialize, Deserialize)]
struct Watched {
    path: String,
    watched_at: i64,
    plays: i64,
    short: bool,
}

#[derive(Serialize, Deserialize)]
struct Reached {
    path: String,
    pos: f64,
    dur: f64,
    updated_at: i64,
}

/// What was saved of a video: its title and notes.
#[derive(Serialize, Deserialize)]
struct Media {
    uri: String,
    source_id: String,
    title: String,
    description: Option<String>,
    tags: Option<String>,
    subtitle_path: Option<String>,
    thumbnail: Option<String>,
    duration: f64,
    updated_at: i64,
    details: Option<String>,
    media_kind: Option<String>,
}

/// What the user asked recommendations to leave out.
#[derive(Serialize, Deserialize)]
struct Hidden {
    kind: String,
    source_id: String,
    value: String,
    label: String,
    created_at: i64,
}

fn rows<T>(
    conn: &Connection,
    sql: &str,
    read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, String> {
    conn.prepare(sql)
        .and_then(|mut s| s.query_map([], read)?.collect())
        .map_err(|e| e.to_string())
}

/// A picture others can load too: not one this app serves while it runs.
fn picture(r: &Row<'_>, column: &str) -> rusqlite::Result<Option<String>> {
    let url: Option<String> = r.get(column)?;
    Ok(url.filter(|u| is_web_link(u) && !is_local_http(u)))
}

/// A number JSON can hold; the file could not be read again with another.
fn number(r: &Row<'_>, column: &str) -> rusqlite::Result<f64> {
    let n: f64 = r.get(column)?;
    Ok(if n.is_finite() { n } else { 0.0 })
}

/// Whether `value` may be kept and put back as the setting `key`.
fn is_kept_setting(key: &str, value: &str) -> bool {
    if PREFERENCES.contains(&key) {
        return value.len() <= 200;
    }
    // An extension being on, and updating by itself.
    key.strip_prefix("plugin.")
        .and_then(|k| k.rsplit_once('.'))
        .is_some_and(|(id, what)| {
            registry::is_valid_plugin_id(id)
                // The library cannot be turned off.
                && id != "local"
                && matches!(what, "enabled" | "auto_update")
                && matches!(value, "0" | "1")
        })
}

fn collect(conn: &Connection, extensions: Vec<Extension>, now: i64) -> Result<Backup, String> {
    let mut playlists: Vec<Playlist> = vec![Playlist {
        id: crate::playlists::LATER.into(),
        name: String::new(),
        created_at: 0,
        updated_at: 0,
        videos: Vec::new(),
    }];
    playlists.extend(rows(
        conn,
        "SELECT id, name, created_at, updated_at FROM playlists ORDER BY place, rowid",
        |r| {
            Ok(Playlist {
                id: r.get(0)?,
                name: r.get(1)?,
                created_at: r.get(2)?,
                updated_at: r.get(3)?,
                videos: Vec::new(),
            })
        },
    )?);
    let listed = rows(
        conn,
        "SELECT * FROM playlist_items ORDER BY place",
        |r| -> rusqlite::Result<(String, Listed)> {
            Ok((
                r.get("playlist")?,
                Listed {
                    uri: r.get("uri")?,
                    source_id: r.get("source_id")?,
                    title: r.get("title")?,
                    thumbnail: picture(r, "thumbnail")?,
                    duration: number(r, "duration")?,
                    media_kind: r.get("media_kind")?,
                    details: r.get("details")?,
                    added_at: r.get("added_at")?,
                },
            ))
        },
    )?;
    for (id, video) in listed {
        if let Some(list) = playlists.iter_mut().find(|l| l.id == id) {
            list.videos.push(video);
        }
    }
    let settings = rows(conn, "SELECT key, value FROM settings", |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    Ok(Backup {
        app: APP.into(),
        format: FORMAT,
        made_at: now,
        app_version: env!("CARGO_PKG_VERSION").into(),
        settings: settings
            .into_iter()
            .filter(|(k, v)| is_kept_setting(k, v))
            .collect(),
        extensions,
        follows: rows(conn, "SELECT * FROM follows ORDER BY added_at", |r| {
            Ok(Follow {
                url: r.get("url")?,
                source_id: r.get("source_id")?,
                kind: r.get("kind")?,
                title: r.get("title")?,
                thumbnail: picture(r, "thumbnail")?,
                added_at: r.get("added_at")?,
            })
        })?,
        playlists,
        history: rows(
            conn,
            "SELECT path, MAX(watched_at), MAX(plays), MAX(short) FROM history GROUP BY path",
            |r| {
                Ok(Watched {
                    path: r.get(0)?,
                    watched_at: r.get(1)?,
                    plays: r.get(2)?,
                    short: r.get(3)?,
                })
            },
        )?,
        progress: rows(
            conn,
            "SELECT path, pos, dur, updated_at FROM progress",
            |r| {
                Ok(Reached {
                    path: r.get(0)?,
                    pos: number(r, "pos")?,
                    dur: number(r, "dur")?,
                    updated_at: r.get(3)?,
                })
            },
        )?,
        media: rows(conn, "SELECT * FROM media_meta", |r| {
            Ok(Media {
                uri: r.get("uri")?,
                source_id: r.get("source_id")?,
                title: r.get("title")?,
                description: r.get("description")?,
                tags: r.get("tags")?,
                subtitle_path: r.get("subtitle_path")?,
                thumbnail: picture(r, "thumbnail")?,
                duration: number(r, "duration")?,
                updated_at: r.get("updated_at")?,
                details: r.get("details")?,
                media_kind: r.get("media_kind")?,
            })
        })?,
        hidden: rows(conn, "SELECT * FROM rec_hidden", |r| {
            Ok(Hidden {
                kind: r.get("kind")?,
                source_id: r.get("source_id")?,
                value: r.get("value")?,
                label: r.get("label")?,
                created_at: r.get("created_at")?,
            })
        })?,
    })
}

/// The installed extensions, with those of their settings that are no secret.
fn installed(dir: &Path) -> Vec<Extension> {
    registry::load_installed_manifests_from(dir)
        .into_iter()
        .map(|m| Extension {
            settings: plugins::settings::without_secrets(
                &m.settings,
                &plugins::settings::settings_path(dir, &m.id),
            ),
            id: m.id,
            name: m.name,
            secrets: Map::new(),
            signed_in: false,
        })
        .collect()
}

fn write_backup(app: &AppHandle, db: &DbState, path: &Path) -> Result<(), String> {
    let extensions = installed(&registry::plugins_dir(app));
    let backup = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        collect(&conn, extensions, now_ms())?
    };
    let json = to_json(&backup, MAX_BYTES)?;
    crate::utils::write_atomic(path, &json).map_err(|e| err!("backup.write", detail = e))
}

/// None is made that could not be read again.
fn to_json(backup: &Backup, max: usize) -> Result<Vec<u8>, String> {
    let json = serde_json::to_vec(backup).map_err(|e| e.to_string())?;
    if json.len() > max {
        return Err(err!("backup.tooLarge", mb = max / (1024 * 1024)));
    }
    Ok(json)
}

fn parse(bytes: &[u8]) -> Result<Backup, String> {
    // Looked at first: the rest of a newer file may have another form.
    #[derive(Deserialize)]
    struct Head {
        app: String,
        format: u32,
    }
    let head: Head = serde_json::from_slice(bytes).map_err(|_| err!("backup.notOne"))?;
    if head.app != APP {
        return Err(err!("backup.notOne"));
    }
    if head.format > FORMAT {
        return Err(err!("backup.newer"));
    }
    serde_json::from_slice(bytes).map_err(|_| err!("backup.notOne"))
}

fn read_file(path: &str) -> Result<Backup, String> {
    let failed = |e: std::io::Error| err!("backup.read", detail = e);
    if std::fs::metadata(path).map_err(failed)?.len() > MAX_BYTES as u64 {
        return Err(err!("backup.notOne"));
    }
    let mut backup = parse(&std::fs::read(path).map_err(failed)?)?;
    for e in &mut backup.extensions {
        e.secrets.clear();
        e.signed_in = false;
    }
    Ok(backup)
}

/// Leaves out what is of videos in the library, which is not on the other
/// computer.
fn drop_local(backup: &mut Backup) {
    backup.media.retain(|m| is_web_link(&m.uri));
    for m in &mut backup.media {
        m.subtitle_path = None;
    }
    backup.history.retain(|w| is_web_link(&w.path));
    backup.progress.retain(|p| is_web_link(&p.path));
    // Nor lists with nothing else in them.
    backup.playlists.retain_mut(|list| {
        let had = !list.videos.is_empty();
        list.videos.retain(|v| is_web_link(&v.uri));
        list.id == crate::playlists::LATER || !had || !list.videos.is_empty()
    });
}

/// What another computer of the user gets.
pub fn for_other_computer(app: &AppHandle, secrets: bool) -> Result<Vec<u8>, String> {
    let dir = registry::plugins_dir(app);
    let mut backup = {
        let db = app.state::<DbState>();
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let mut extensions = installed(&dir);
        for e in &mut extensions {
            e.signed_in = is_signed_in(&conn, &e.id);
        }
        collect(&conn, extensions, now_ms())?
    };
    drop_local(&mut backup);
    if secrets {
        for m in registry::load_installed_manifests_from(&dir) {
            if let Some(e) = backup.extensions.iter_mut().find(|e| e.id == m.id) {
                let path = plugins::settings::settings_path(&dir, &m.id);
                e.secrets = plugins::settings::secrets(&m.settings, &path);
            }
        }
    }
    to_json(&backup, MAX_BYTES)
}

fn is_signed_in(conn: &Connection, id: &str) -> bool {
    crate::db::setting(conn, &plugins::signed_in_key(id)).is_some_and(|v| v == "1")
}

/// What another computer sent, until it is added or the user leaves it.
static RECEIVED: Mutex<Option<Arc<Backup>>> = Mutex::new(None);

pub fn keep_received(app: &AppHandle, bytes: &[u8]) -> Result<BackupInfo, String> {
    let backup = parse(bytes)?;
    let info = info(app, &backup)?;
    *RECEIVED.lock().map_err(|e| e.to_string())? = Some(Arc::new(backup));
    Ok(info)
}

pub fn forget_received() {
    if let Ok(mut received) = RECEIVED.lock() {
        *received = None;
    }
}

/// Writes a backup to the file the user chose.
#[tauri::command(async)]
pub fn export_backup(app: AppHandle, db: State<'_, DbState>, path: String) -> Result<(), String> {
    let mut path = PathBuf::from(path);
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        path.as_mut_os_string().push(".json");
    }
    write_backup(&app, &db, &path)
}

#[derive(Serialize, Clone)]
pub struct BackupExtension {
    pub id: String,
    pub name: String,
    pub installed: bool,
    /// The user is signed in to it there and not here.
    pub sign_in: bool,
}

/// What a backup holds, to show before it is restored.
#[derive(Serialize, Clone)]
pub struct BackupInfo {
    pub made_at: i64,
    pub follows: usize,
    /// The user's own, and Watch later when it has something.
    pub playlists: usize,
    pub watched: usize,
    pub extensions: Vec<BackupExtension>,
}

#[tauri::command(async)]
pub fn read_backup(app: AppHandle, path: String) -> Result<BackupInfo, String> {
    info(&app, &read_file(&path)?)
}

fn info(app: &AppHandle, backup: &Backup) -> Result<BackupInfo, String> {
    let here = registry::load_installed_manifests_from(&registry::plugins_dir(app));
    let db = app.state::<DbState>();
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    Ok(BackupInfo {
        made_at: backup.made_at,
        follows: backup.follows.len(),
        playlists: backup
            .playlists
            .iter()
            .filter(|l| l.id != crate::playlists::LATER || !l.videos.is_empty())
            .count(),
        watched: backup.history.len(),
        extensions: backup
            .extensions
            .iter()
            .filter(|e| registry::is_valid_plugin_id(&e.id))
            .map(|e| BackupExtension {
                installed: here.iter().any(|m| m.id == e.id),
                name: e.name.chars().take(48).collect(),
                sign_in: e.signed_in && !is_signed_in(&conn, &e.id),
                id: e.id.clone(),
            })
            .collect(),
    })
}

#[derive(Serialize)]
pub struct Restored {
    #[serde(flatten)]
    pub added: merge::Added,
    /// The preferences put back, for the page to use.
    pub settings: BTreeMap<String, String>,
}

/// Adds what the backup holds to what is here. `settings`: its preferences
/// take the place of those here, and so do those of installed extensions.
/// Without a `path`, it is what another computer sent.
#[tauri::command(async)]
pub fn restore_backup(
    app: AppHandle,
    db: State<'_, DbState>,
    path: Option<String>,
    settings: bool,
) -> Result<Restored, String> {
    let backup = match path {
        Some(path) => Arc::new(read_file(&path)?),
        None => {
            let received = RECEIVED.lock().map_err(|e| e.to_string())?.clone();
            received.ok_or_else(|| err!("backup.read", detail = "-"))?
        }
    };
    let keys = plugins::all_link_keys(&app);
    let chosen: BTreeMap<String, String> = backup
        .settings
        .iter()
        .filter(|(k, v)| settings && is_kept_setting(k, v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let added = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        crate::db::at_once(&conn, || {
            for (key, value) in &chosen {
                crate::db::write_setting(&conn, key, value)?;
            }
            merge::merge(&conn, &keys, &backup, now_ms())
        })?
    };
    for (key, value) in &chosen {
        crate::db::setting_changed(&app, key, value);
    }
    let dir = registry::plugins_dir(&app);
    for e in backup.extensions.iter().cloned() {
        let mut put = plugins::settings::fill_secrets(&dir, &e.id, e.secrets);
        if settings {
            put = put.and(plugins::settings::put_back(&dir, &e.id, e.settings));
        }
        if let Err(why) = put {
            eprintln!("[backup] settings of {} stay as they are: {why}", e.id);
        }
    }
    forget_received();
    Ok(Restored {
        added,
        settings: chosen,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        crate::db::init_db_at(Path::new(":memory:")).unwrap()
    }

    #[test]
    fn a_backup_has_no_sign_ins_and_nothing_of_this_computer() {
        let conn = db();
        conn.execute_batch(
            "INSERT INTO settings VALUES
               ('annntube_theme','sakura-night'), ('plugin.tube.enabled','0'),
               ('plugin.tube.signed_in','1'), ('plugin.tube.cookies_browser','edge'),
               ('plugin.cookies_browser','edge'), ('plugin.registry_url','https://x.test'),
               ('library_root','D:\\v'), ('annntube_recent_searches','[\"cats\"]');
             INSERT INTO playlist_items(playlist,link,uri,source_id,title,thumbnail,media_kind,added_at,place)
             VALUES('later','a','D:\\v\\a.mp4','local','A','http://127.0.0.1:5000/thumb','video',1,1);",
        )
        .unwrap();
        let backup = collect(&conn, Vec::new(), 5).unwrap();
        let kept: Vec<&str> = backup.settings.keys().map(String::as_str).collect();
        assert_eq!(kept, ["annntube_theme", "plugin.tube.enabled"]);
        assert_eq!(backup.playlists[0].videos[0].thumbnail, None);
        let again = parse(&serde_json::to_vec(&backup).unwrap()).unwrap();
        assert_eq!(again.playlists[0].videos[0].title, "A");
    }

    #[test]
    fn none_is_written_that_could_not_be_read() {
        let backup = collect(&db(), Vec::new(), 5).unwrap();
        let size = to_json(&backup, MAX_BYTES).unwrap().len();
        assert!(to_json(&backup, size).is_ok());
        let refused = to_json(&backup, size - 1).unwrap_err();
        assert!(refused.contains("backup.tooLarge"));
    }

    #[test]
    fn a_length_without_end_does_not_spoil_the_file() {
        let conn = db();
        conn.execute_batch(
            "INSERT INTO progress VALUES('https://t.test/live',1e999,-1e999,1);
             INSERT INTO media_meta(uri,source_id,title,duration,updated_at)
             VALUES('https://t.test/live','tube','Live',1e999,1);",
        )
        .unwrap();
        let backup = collect(&conn, Vec::new(), 5).unwrap();
        let again = parse(&serde_json::to_vec(&backup).unwrap()).unwrap();
        assert_eq!((again.progress[0].pos, again.media[0].duration), (0.0, 0.0));
    }

    #[test]
    fn another_computer_gets_nothing_of_the_library() {
        let conn = db();
        conn.execute_batch(
            "INSERT INTO progress VALUES('D:\\v\\a.mp4',1,9,1), ('https://t.test/1',1,9,1);
             INSERT INTO history(path,watched_at) VALUES('D:\\v\\a.mp4',1);
             INSERT INTO media_meta(uri,source_id,title,updated_at) VALUES('/v/a.mp4','local','A',1);
             INSERT INTO playlist_items(playlist,link,uri,source_id,title,media_kind,added_at,place)
             VALUES('later','a','D:\\v\\a.mp4','local','A','video',1,1),
                   ('later','b','https://t.test/1','tube','B','video',1,2),
                   ('mine','a','D:\\v\\a.mp4','local','A','video',1,1);
             INSERT INTO playlists(id,name,created_at,updated_at) VALUES('mine','Mine',1,1), ('none','None',1,1);",
        )
        .unwrap();
        let mut backup = collect(&conn, Vec::new(), 5).unwrap();
        drop_local(&mut backup);
        assert_eq!(backup.progress.len(), 1);
        assert_eq!(backup.history.len() + backup.media.len(), 0);
        assert_eq!(backup.playlists[0].videos.len(), 1);
        assert_eq!(backup.playlists[0].videos[0].title, "B");
        let ids: Vec<&str> = backup.playlists.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(ids, ["later", "none"]);
    }

    #[test]
    fn other_files_and_newer_backups_are_refused() {
        let code = |s: &str| crate::errors::code_of(&parse(s.as_bytes()).err().unwrap()).unwrap();
        assert_eq!(code("PNG"), "backup.notOne");
        assert_eq!(code("{}"), "backup.notOne");
        assert_eq!(code(r#"{"app":"Other","format":1}"#), "backup.notOne");
        assert_eq!(
            code(r#"{"app":"AnnnTube","format":2,"follows":"?"}"#),
            "backup.newer"
        );
        assert!(parse(br#"{"app":"AnnnTube","format":1}"#).is_ok());
    }

    #[test]
    fn a_file_cannot_set_what_a_backup_never_holds() {
        assert!(is_kept_setting("plugin.tube.auto_update", "0"));
        for (key, value) in [
            ("plugin.registry_url", "https://evil.test"),
            ("library_root", "C:\\"),
            ("plugin.tube.cookies_browser", "chrome"),
            ("plugin.../x.enabled", "1"),
            ("plugin.tube.enabled", "yes"),
            ("backup_dir", "C:\\"),
            ("plugin.local.enabled", "0"),
        ] {
            assert!(!is_kept_setting(key, value), "{key}");
        }
    }
}
