//! Watch later: videos the user set aside, of the library or online. Only
//! where they are is kept, with what a card shows of them.

use crate::db::{valid_details, DbState, RemoteMediaMeta, WATCHED_SHARE};
use crate::plugins::LinkKeys;
use crate::utils::{is_web_link, now_ms};
use rusqlite::{params, Connection};
use serde::Deserialize;
use std::collections::HashMap;
use tauri::{AppHandle, State};

/// A video as the interface knows it.
#[derive(Deserialize, Default)]
pub struct LaterVideo {
    /// A library file's path, or a video's link.
    pub uri: String,
    pub source_id: String,
    pub title: String,
    pub thumbnail: Option<String>,
    pub duration: f64,
    pub media_kind: Option<String>,
    /// JSON object, as for `upsert_media_meta`.
    pub details: Option<String>,
}

/// One video has one key, whichever of its links it was found by.
fn key(keys: &LinkKeys, uri: &str) -> String {
    if is_web_link(uri) {
        keys.key(uri)
    } else {
        uri.to_string()
    }
}

fn add(conn: &Connection, keys: &LinkKeys, v: LaterVideo, now: i64) -> Result<(), String> {
    let uri = v.uri.trim();
    if uri.is_empty() || uri.len() > 4096 || v.source_id.len() > 128 {
        return Err(err!("link.noSource"));
    }
    let title: String = v.title.trim().chars().take(300).collect();
    let kind = v.media_kind.filter(|k| k == "short");
    conn.execute(
        "INSERT INTO watch_later(link,uri,source_id,title,thumbnail,duration,media_kind,details,added_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
         ON CONFLICT(link) DO UPDATE SET added_at=?9",
        params![
            key(keys, uri),
            uri,
            v.source_id,
            title,
            v.thumbnail,
            v.duration.max(0.0),
            kind.as_deref().unwrap_or("video"),
            valid_details(v.details),
            now
        ],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// The latest added first, each with the place reached in it.
fn list(conn: &Connection, keys: &LinkKeys) -> Result<Vec<RemoteMediaMeta>, String> {
    let mut found: Vec<(String, RemoteMediaMeta)> = conn
        .prepare(
            "SELECT link, uri, source_id, title, thumbnail, duration, media_kind, details, added_at
             FROM watch_later ORDER BY added_at DESC, rowid DESC",
        )
        .and_then(|mut s| {
            s.query_map([], |r| {
                Ok((
                    r.get(0)?,
                    RemoteMediaMeta {
                        uri: r.get(1)?,
                        source_id: r.get(2)?,
                        title: r.get(3)?,
                        description: None,
                        tags: None,
                        subtitle_path: None,
                        thumbnail: r.get(4)?,
                        duration: r.get(5)?,
                        progress: 0.0,
                        watched: false,
                        media_kind: r.get(6)?,
                        details: r
                            .get::<_, Option<String>>(7)?
                            .and_then(|d| serde_json::from_str(&d).ok()),
                        updated_at: r.get(8)?,
                    },
                ))
            })
            .map(|rows| rows.flatten().collect())
        })
        .map_err(|e| e.to_string())?;
    if found.is_empty() {
        return Ok(Vec::new());
    }
    // It may have been played by another of its links.
    let reached: HashMap<String, f64> = conn
        .prepare("SELECT path, pos, dur FROM progress WHERE dur > 0")
        .and_then(|mut s| {
            s.query_map([], |r| {
                Ok((
                    key(keys, &r.get::<_, String>(0)?),
                    (r.get::<_, f64>(1)? / r.get::<_, f64>(2)?).clamp(0.0, 1.0),
                ))
            })
            .map(|rows| rows.flatten().collect())
        })
        .map_err(|e| e.to_string())?;
    for (link, v) in found.iter_mut() {
        v.progress = reached.get(link).copied().unwrap_or(0.0);
        v.watched = v.progress >= WATCHED_SHARE;
    }
    Ok(found.into_iter().map(|(_, v)| v).collect())
}

fn remove(conn: &Connection, keys: &LinkKeys, uris: &[String]) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for uri in uris {
        tx.execute(
            "DELETE FROM watch_later WHERE link=?1 OR uri=?2",
            params![key(keys, uri), uri],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

// Off the UI thread, as those below: the rules of links are read from the
// sources' files.
#[tauri::command(async)]
pub fn add_watch_later(
    app: AppHandle,
    db: State<'_, DbState>,
    video: LaterVideo,
) -> Result<(), String> {
    let keys = crate::plugins::all_link_keys(&app);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    add(&conn, &keys, video, now_ms())
}

#[tauri::command(async)]
pub fn list_watch_later(
    app: AppHandle,
    db: State<'_, DbState>,
) -> Result<Vec<RemoteMediaMeta>, String> {
    let keys = crate::plugins::all_link_keys(&app);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    list(&conn, &keys)
}

#[tauri::command(async)]
pub fn remove_watch_later(
    app: AppHandle,
    db: State<'_, DbState>,
    uris: Vec<String>,
) -> Result<(), String> {
    let keys = crate::plugins::all_link_keys(&app);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    remove(&conn, &keys, &uris)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_is_kept_once_with_the_place_reached() {
        let conn = crate::db::init_db_at(std::path::Path::new(":memory:")).unwrap();
        let keys = LinkKeys::default();
        let video = |uri: &str| LaterVideo {
            uri: uri.into(),
            source_id: "s".into(),
            title: uri.into(),
            ..Default::default()
        };
        add(&conn, &keys, video("https://x.test/a"), 1).unwrap();
        add(&conn, &keys, video("D:\\v\\B.mp4"), 2).unwrap();
        add(&conn, &keys, video("http://www.x.test/a/"), 3).unwrap();
        assert!(add(&conn, &keys, video("  "), 4).is_err());
        conn.execute(
            "INSERT INTO progress(path,pos,dur,updated_at) VALUES('https://x.test/a/',50,100,1),
             ('D:\\v\\B.mp4',99,100,1)",
            [],
        )
        .unwrap();
        let found = list(&conn, &keys).unwrap();
        let of = |i: usize| (found[i].uri.as_str(), found[i].progress, found[i].watched);
        assert_eq!(found.len(), 2);
        assert_eq!(
            of(0),
            ("https://x.test/a", 0.5, false),
            "added again, on top"
        );
        assert_eq!(of(1), ("D:\\v\\B.mp4", 0.99, true));
        remove(&conn, &keys, &["https://www.x.test/a".into()]).unwrap();
        assert_eq!(list(&conn, &keys).unwrap().len(), 1);
    }
}
