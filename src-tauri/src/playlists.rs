//! The user's own lists of videos, of the library or of any source. Only
//! where the videos are is kept, with what a card shows of them. Watch later
//! is one of the lists: always there, and named by the interface.

use crate::db::{valid_details, DbState, RemoteMediaMeta, WATCHED_SHARE};
use crate::plugins::LinkKeys;
use crate::utils::{is_web_link, now_ms};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tauri::{AppHandle, State};

/// The id of Watch later, which has no row of its own. The latest added comes
/// first there; the other lists grow at their end.
const LATER: &str = "later";
const NAME_CHARS: usize = 100;

/// A video as the interface knows it.
#[derive(Deserialize, Default)]
pub struct SavedVideo {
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

#[derive(Serialize)]
pub struct Playlist {
    pub id: String,
    /// Empty for Watch later.
    pub name: String,
    /// In the order they play, each with the place reached in it;
    /// `updated_at` is when it was added.
    pub videos: Vec<RemoteMediaMeta>,
}

/// One video has one key, whichever of its links it was found by.
fn key(keys: &LinkKeys, uri: &str) -> String {
    if is_web_link(uri) {
        keys.key(uri)
    } else {
        uri.to_string()
    }
}

fn valid_name(name: &str) -> Result<String, String> {
    let name: String = name.trim().chars().take(NAME_CHARS).collect();
    if name.is_empty() {
        return Err(err!("playlist.noName"));
    }
    Ok(name)
}

/// Does `work`, all of it or nothing.
fn at_once<T>(conn: &Connection, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let done = work()?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(done)
}

/// Notes that a list changed; an error when it is not there.
fn touch(conn: &Connection, id: &str, now: i64) -> Result<(), String> {
    let found = conn
        .execute(
            "UPDATE playlists SET updated_at=?2 WHERE id=?1",
            params![id, now],
        )
        .map_err(|e| e.to_string())?;
    if found == 0 && id != LATER {
        return Err(err!("playlist.gone"));
    }
    Ok(())
}

fn create(conn: &Connection, name: &str, now: i64) -> Result<String, String> {
    conn.query_row(
        "INSERT INTO playlists(id,name,created_at,updated_at,place)
         SELECT lower(hex(randomblob(8))),?1,?2,?2,COALESCE(MAX(place),0)+1 FROM playlists
         RETURNING id",
        params![valid_name(name)?, now],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}

fn rename(conn: &Connection, id: &str, name: &str, now: i64) -> Result<(), String> {
    let name = valid_name(name)?;
    touch(conn, id, now)?;
    conn.execute(
        "UPDATE playlists SET name=?2 WHERE id=?1",
        params![id, name],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn delete(conn: &Connection, id: &str) -> Result<(), String> {
    if id == LATER {
        return Err(err!("playlist.gone"));
    }
    at_once(conn, || {
        for sql in [
            "DELETE FROM playlist_items WHERE playlist=?1",
            "DELETE FROM playlists WHERE id=?1",
        ] {
            conn.execute(sql, params![id]).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

fn add(
    conn: &Connection,
    keys: &LinkKeys,
    id: &str,
    v: SavedVideo,
    now: i64,
) -> Result<(), String> {
    let uri = v.uri.trim();
    if uri.is_empty() || uri.len() > 4096 || v.source_id.len() > 128 {
        return Err(err!("link.noSource"));
    }
    let title: String = v.title.trim().chars().take(300).collect();
    let kind = v.media_kind.filter(|k| k == "short");
    let place = if id == LATER {
        "COALESCE(MIN(place),0)-1"
    } else {
        "COALESCE(MAX(place),0)+1"
    };
    touch(conn, id, now)?;
    conn.execute(
        &format!(
            "INSERT INTO playlist_items(playlist,link,uri,source_id,title,thumbnail,duration,media_kind,details,added_at,place)
             SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,{place} FROM playlist_items WHERE playlist=?1
             ON CONFLICT(playlist,link) DO UPDATE SET added_at=excluded.added_at, place=excluded.place"
        ),
        params![
            id,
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

/// Watch later, then the user's own lists in the order they were put.
fn list(conn: &Connection, keys: &LinkKeys) -> Result<Vec<Playlist>, String> {
    let mut lists = vec![Playlist {
        id: LATER.into(),
        name: String::new(),
        videos: Vec::new(),
    }];
    let own: Vec<Playlist> = conn
        .prepare("SELECT id, name FROM playlists ORDER BY place, rowid")
        .and_then(|mut s| {
            s.query_map([], |r| {
                Ok(Playlist {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    videos: Vec::new(),
                })
            })?
            .collect()
        })
        .map_err(|e| e.to_string())?;
    lists.extend(own);
    let found: Vec<(String, String, RemoteMediaMeta)> = conn
        .prepare(
            "SELECT playlist, link, uri, source_id, title, thumbnail, duration, media_kind, details, added_at
             FROM playlist_items ORDER BY playlist, place",
        )
        .and_then(|mut s| {
            s.query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    RemoteMediaMeta {
                        uri: r.get(2)?,
                        source_id: r.get(3)?,
                        title: r.get(4)?,
                        description: None,
                        tags: None,
                        subtitle_path: None,
                        thumbnail: r.get(5)?,
                        duration: r.get(6)?,
                        progress: 0.0,
                        watched: false,
                        media_kind: r.get(7)?,
                        details: r
                            .get::<_, Option<String>>(8)?
                            .and_then(|d| serde_json::from_str(&d).ok()),
                        updated_at: r.get(9)?,
                    },
                ))
            })?
            .collect()
        })
        .map_err(|e| e.to_string())?;
    if found.is_empty() {
        return Ok(lists);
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
            })?
            .collect()
        })
        .map_err(|e| e.to_string())?;
    let place: HashMap<String, usize> = lists
        .iter()
        .enumerate()
        .map(|(i, l)| (l.id.clone(), i))
        .collect();
    for (id, link, mut v) in found {
        let Some(at) = place.get(&id) else { continue };
        v.progress = reached.get(&link).copied().unwrap_or(0.0);
        v.watched = v.progress >= WATCHED_SHARE;
        lists[*at].videos.push(v);
    }
    Ok(lists)
}

/// Takes videos out of a list, or of all of them when `id` is none.
fn remove(
    conn: &Connection,
    keys: &LinkKeys,
    id: Option<&str>,
    uris: &[String],
    now: i64,
) -> Result<(), String> {
    at_once(conn, || {
        for uri in uris {
            let link = key(keys, uri);
            conn.execute(
                "UPDATE playlists SET updated_at=?4 WHERE id IN (SELECT playlist FROM playlist_items
                 WHERE (link=?1 OR uri=?2) AND (?3 IS NULL OR playlist=?3))",
                params![link, uri, id, now],
            )
            .and_then(|_| {
                conn.execute(
                    "DELETE FROM playlist_items
                     WHERE (link=?1 OR uri=?2) AND (?3 IS NULL OR playlist=?3)",
                    params![link, uri, id],
                )
            })
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

/// Puts `moved` before `next`, or last when that is not there.
fn put_before(order: &mut Vec<String>, moved: String, next: Option<&str>) {
    if next == Some(moved.as_str()) {
        return;
    }
    order.retain(|k| *k != moved);
    let at = order.iter().position(|k| Some(k.as_str()) == next);
    order.insert(at.unwrap_or(order.len()), moved);
}

/// Puts one of the user's own lists before another, or last. Watch later
/// always comes first.
fn move_list(conn: &Connection, id: &str, before: Option<&str>) -> Result<(), String> {
    at_once(conn, || {
        let mut order: Vec<String> = conn
            .prepare("SELECT id FROM playlists ORDER BY place, rowid")
            .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
            .map_err(|e| e.to_string())?;
        if !order.iter().any(|l| l == id) {
            return Err(err!("playlist.gone"));
        }
        put_before(&mut order, id.to_string(), before);
        let mut put = conn
            .prepare("UPDATE playlists SET place=?2 WHERE id=?1")
            .map_err(|e| e.to_string())?;
        for (i, id) in order.iter().enumerate() {
            put.execute(params![id, i as i64])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

/// Puts a video of a list before another of it, or last.
fn move_video(
    conn: &Connection,
    keys: &LinkKeys,
    id: &str,
    uri: &str,
    before: Option<&str>,
    now: i64,
) -> Result<(), String> {
    at_once(conn, || {
        touch(conn, id, now)?;
        let link_of = |uri: &str| -> Result<Option<String>, String> {
            conn.query_row(
                "SELECT link FROM playlist_items WHERE playlist=?1 AND (link=?2 OR uri=?3)",
                params![id, key(keys, uri), uri],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())
        };
        // Taken out meanwhile: nothing to move.
        let Some(moved) = link_of(uri)? else {
            return Ok(());
        };
        let next = before.map(link_of).transpose()?.flatten();
        let mut order: Vec<String> = conn
            .prepare("SELECT link FROM playlist_items WHERE playlist=?1 ORDER BY place")
            .and_then(|mut s| s.query_map([id], |r| r.get(0))?.collect())
            .map_err(|e| e.to_string())?;
        put_before(&mut order, moved, next.as_deref());
        let mut put = conn
            .prepare("UPDATE playlist_items SET place=?3 WHERE playlist=?1 AND link=?2")
            .map_err(|e| e.to_string())?;
        for (i, link) in order.iter().enumerate() {
            put.execute(params![id, link, i as i64])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

// Off the UI thread, as those below: the rules of links are read from the
// sources' files.
#[tauri::command(async)]
pub fn list_playlists(app: AppHandle, db: State<'_, DbState>) -> Result<Vec<Playlist>, String> {
    let keys = crate::plugins::all_link_keys(&app);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    list(&conn, &keys)
}

/// Makes a list, with `video` in it when there is one; gives its id.
#[tauri::command(async)]
pub fn create_playlist(
    app: AppHandle,
    db: State<'_, DbState>,
    name: String,
    video: Option<SavedVideo>,
) -> Result<String, String> {
    let keys = crate::plugins::all_link_keys(&app);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let now = now_ms();
    at_once(&conn, || {
        let id = create(&conn, &name, now)?;
        if let Some(v) = video {
            add(&conn, &keys, &id, v, now)?;
        }
        Ok(id)
    })
}

#[tauri::command(async)]
pub fn rename_playlist(db: State<'_, DbState>, id: String, name: String) -> Result<(), String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    rename(&conn, &id, &name, now_ms())
}

#[tauri::command(async)]
pub fn delete_playlist(db: State<'_, DbState>, id: String) -> Result<(), String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    delete(&conn, &id)
}

#[tauri::command(async)]
pub fn add_to_playlist(
    app: AppHandle,
    db: State<'_, DbState>,
    id: String,
    video: SavedVideo,
) -> Result<(), String> {
    let keys = crate::plugins::all_link_keys(&app);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    add(&conn, &keys, &id, video, now_ms())
}

/// `id`: the list, or none for all of them.
#[tauri::command(async)]
pub fn remove_from_playlist(
    app: AppHandle,
    db: State<'_, DbState>,
    id: Option<String>,
    uris: Vec<String>,
) -> Result<(), String> {
    let keys = crate::plugins::all_link_keys(&app);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    remove(&conn, &keys, id.as_deref(), &uris, now_ms())
}

#[tauri::command(async)]
pub fn move_playlist(
    db: State<'_, DbState>,
    id: String,
    before: Option<String>,
) -> Result<(), String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    move_list(&conn, &id, before.as_deref())
}

#[tauri::command(async)]
pub fn move_in_playlist(
    app: AppHandle,
    db: State<'_, DbState>,
    id: String,
    uri: String,
    before: Option<String>,
) -> Result<(), String> {
    let keys = crate::plugins::all_link_keys(&app);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    move_video(&conn, &keys, &id, &uri, before.as_deref(), now_ms())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (Connection, LinkKeys) {
        let conn = crate::db::init_db_at(std::path::Path::new(":memory:")).unwrap();
        (conn, LinkKeys::default())
    }

    fn video(uri: &str) -> SavedVideo {
        SavedVideo {
            uri: uri.into(),
            source_id: "s".into(),
            title: uri.into(),
            ..Default::default()
        }
    }

    fn uris(conn: &Connection, keys: &LinkKeys, id: &str) -> Vec<String> {
        let lists = list(conn, keys).unwrap();
        let of = lists.into_iter().find(|l| l.id == id).unwrap();
        of.videos.into_iter().map(|v| v.uri).collect()
    }

    #[test]
    fn a_video_is_kept_once_with_the_place_reached() {
        let (conn, keys) = db();
        let add = |uri: &str, now| add(&conn, &keys, LATER, video(uri), now);
        add("https://x.test/a", 1).unwrap();
        add("D:\\v\\B.mp4", 2).unwrap();
        add("http://www.x.test/a/", 3).unwrap();
        assert!(add("  ", 4).is_err());
        conn.execute(
            "INSERT INTO progress(path,pos,dur,updated_at) VALUES('https://x.test/a/',50,100,1),
             ('D:\\v\\B.mp4',99,100,1)",
            [],
        )
        .unwrap();
        let found = list(&conn, &keys).unwrap().remove(0).videos;
        let of = |i: usize| (found[i].uri.as_str(), found[i].progress, found[i].watched);
        assert_eq!(found.len(), 2);
        assert_eq!(
            of(0),
            ("https://x.test/a", 0.5, false),
            "added again, on top"
        );
        assert_eq!(of(1), ("D:\\v\\B.mp4", 0.99, true));
        remove(
            &conn,
            &keys,
            Some(LATER),
            &["https://www.x.test/a".into()],
            5,
        )
        .unwrap();
        assert_eq!(uris(&conn, &keys, LATER), ["D:\\v\\B.mp4"]);
    }

    #[test]
    fn a_list_is_made_named_and_deleted_with_what_it_holds() {
        let (conn, keys) = db();
        assert!(create(&conn, "  ", 1).is_err());
        let one = create(&conn, " Music ", 1).unwrap();
        let two = create(&conn, "Music", 1).unwrap();
        assert_ne!(one, two);
        add(&conn, &keys, &one, video("a"), 2).unwrap();
        add(&conn, &keys, &two, video("a"), 2).unwrap();
        rename(&conn, &two, "Films", 3).unwrap();
        let names = |conn| -> Vec<String> {
            let lists = list(conn, &keys).unwrap();
            lists.into_iter().map(|l| l.name).collect()
        };
        assert_eq!(names(&conn), ["", "Music", "Films"]);
        delete(&conn, &one).unwrap();
        assert_eq!(names(&conn), ["", "Films"]);
        assert_eq!(uris(&conn, &keys, &two), ["a"]);
        assert!(add(&conn, &keys, &one, video("b"), 4).is_err());
        assert!(rename(&conn, &one, "x", 4).is_err());
        // Watch later stays, and keeps its name.
        assert!(delete(&conn, LATER).is_err());
        // A file that is gone leaves every list.
        add(&conn, &keys, LATER, video("a"), 5).unwrap();
        remove(&conn, &keys, None, &["a".into()], 6).unwrap();
        assert!(uris(&conn, &keys, &two).is_empty() && uris(&conn, &keys, LATER).is_empty());
    }

    #[test]
    fn videos_are_put_in_any_order() {
        let (conn, keys) = db();
        let id = create(&conn, "x", 1).unwrap();
        for v in ["a", "b", "c"] {
            add(&conn, &keys, &id, video(v), 2).unwrap();
        }
        let order = || uris(&conn, &keys, &id).concat();
        assert_eq!(order(), "abc", "new ones come last");
        let put = |v: &str, before: Option<&str>| {
            move_video(&conn, &keys, &id, v, before, 3).unwrap();
            order()
        };
        assert_eq!(put("c", Some("a")), "cab");
        assert_eq!(put("c", None), "abc");
        assert_eq!(put("a", Some("c")), "bac");
        assert_eq!(put("a", Some("a")), "bac");
        assert_eq!(put("gone", Some("a")), "bac");
        add(&conn, &keys, &id, video("d"), 4).unwrap();
        assert_eq!(order(), "bacd");
    }

    #[test]
    fn lists_are_put_in_any_order_after_watch_later() {
        let (conn, keys) = db();
        let [a, b, c] = ["a", "b", "c"].map(|n| create(&conn, n, 1).unwrap());
        let order = || -> String {
            let lists = list(&conn, &keys).unwrap();
            assert_eq!(lists[0].id, LATER);
            lists.into_iter().map(|l| l.name).collect()
        };
        assert_eq!(order(), "abc");
        move_list(&conn, &c, Some(&a)).unwrap();
        assert_eq!(order(), "cab");
        move_list(&conn, &c, Some(&b)).unwrap();
        assert_eq!(order(), "acb");
        move_list(&conn, &a, None).unwrap();
        create(&conn, "d", 1).unwrap();
        assert_eq!(order(), "cbad", "a new one comes last");
        assert!(move_list(&conn, LATER, None).is_err());
        assert!(move_list(&conn, "gone", None).is_err());
    }
}
