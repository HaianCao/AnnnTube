//! A copy of what the user would miss on another computer or after a reset,
//! in one file: what they follow, their playlists, history, places reached,
//! notes, preferences and which extensions they have. Never in it: videos,
//! sign-ins, the cookies' browser, and the secret settings of extensions.
//!
//! Written when the user asks (`export_backup`) or by itself into a folder of
//! theirs (`schedule`). Restoring adds to what is there (`merge`).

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
use tauri::{AppHandle, State};

/// What the file says it is, and the form of what is in it: raised when an
/// older build could not read it rightly.
const APP: &str = "AnnnTube";
const FORMAT: u32 = 1;
pub const MAX_BYTES: usize = 64 * 1024 * 1024;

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

#[derive(Serialize, Deserialize)]
struct Extension {
    id: String,
    name: String,
    #[serde(default)]
    settings: Map<String, Value>,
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
        })
        .collect()
}

fn write_backup(app: &AppHandle, db: &DbState, path: &Path) -> Result<(), String> {
    let extensions = installed(&registry::plugins_dir(app));
    let backup = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        collect(&conn, extensions, now_ms())?
    };
    let json = serde_json::to_vec(&backup).map_err(|e| e.to_string())?;
    crate::utils::write_atomic(path, &json).map_err(|e| err!("backup.write", detail = e))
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
    parse(&std::fs::read(path).map_err(failed)?)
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
#[tauri::command(async)]
pub fn restore_backup(
    app: AppHandle,
    db: State<'_, DbState>,
    path: String,
    settings: bool,
) -> Result<Restored, String> {
    let backup = read_file(&path)?;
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
    let extensions = if settings {
        backup.extensions
    } else {
        Vec::new()
    };
    for e in extensions {
        if let Err(why) = plugins::settings::put_back(&dir, &e.id, e.settings) {
            eprintln!("[backup] settings of {} stay as they are: {why}", e.id);
        }
    }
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
