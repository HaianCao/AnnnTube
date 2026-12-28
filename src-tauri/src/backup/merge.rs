//! Restoring adds: nothing here is lost, and of two versions of the same
//! thing the newer one stays. The file may have been changed by anyone, so
//! what it says is checked as if it came from the page.

use super::{Backup, Listed, Playlist};
use crate::db::{trim_history, valid_details};
use crate::playlists::{key, valid_name, LATER};
use crate::plugins::{registry, CollectionKind, LinkKeys, MAX_FOLLOWS};
use crate::utils::is_web_link;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashSet;

/// What was not here before.
#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Added {
    pub follows: usize,
    pub playlists: usize,
    pub watched: usize,
}

fn short(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

fn is_uri(uri: &str) -> bool {
    !uri.trim().is_empty() && uri.len() <= 4096
}

fn is_source(id: &str) -> bool {
    id == "local" || registry::is_valid_plugin_id(id)
}

fn link(url: &Option<String>) -> Option<&String> {
    url.as_ref().filter(|u| is_web_link(u) && u.len() <= 4096)
}

fn kind(kind: &str) -> &str {
    if kind == "short" {
        "short"
    } else {
        "video"
    }
}

pub(super) fn merge(
    conn: &Connection,
    keys: &LinkKeys,
    backup: &Backup,
    now: i64,
) -> Result<Added, String> {
    let sql = |e: rusqlite::Error| e.to_string();
    let mut added = Added::default();

    let mut room = MAX_FOLLOWS
        - conn
            .query_row("SELECT COUNT(*) FROM follows", [], |r| r.get::<_, i64>(0))
            .map_err(sql)?;
    for f in &backup.follows {
        let url = f.url.trim();
        let known = is_web_link(url)
            && url.len() <= 2048
            && is_source(&f.source_id)
            && CollectionKind::parse(&f.kind).is_some();
        if !known || room <= 0 {
            continue;
        }
        let new = conn
            .execute(
                "INSERT INTO follows(link,url,source_id,kind,title,thumbnail,added_at)
                 SELECT ?1,?2,?3,?4,?5,?6,?7
                 WHERE NOT EXISTS (SELECT 1 FROM follows WHERE link=?1 OR url=?2)",
                params![
                    keys.key(url),
                    url,
                    f.source_id,
                    f.kind,
                    short(&f.title, 200),
                    link(&f.thumbnail),
                    f.added_at.min(now)
                ],
            )
            .map_err(sql)?;
        added.follows += new;
        room -= new as i64;
    }

    for list in &backup.playlists {
        added.playlists += usize::from(merge_list(conn, keys, list, now)?);
    }

    for w in backup.history.iter().filter(|w| is_uri(&w.path)) {
        let here: Option<(i64, i64, bool)> = conn
            .query_row(
                "SELECT MAX(watched_at), MAX(plays), MAX(short) FROM history
                 WHERE path=?1 GROUP BY path",
                [&w.path],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(sql)?;
        added.watched += usize::from(here.is_none());
        let (at, plays, as_short) = here.unwrap_or((i64::MIN, 0, false));
        conn.execute("DELETE FROM history WHERE path=?1", [&w.path])
            .map_err(sql)?;
        conn.execute(
            "INSERT INTO history(path,watched_at,plays,short) VALUES(?1,?2,?3,?4)",
            params![
                w.path,
                w.watched_at.min(now).max(at),
                w.plays.clamp(1, 1_000_000).max(plays),
                w.short || as_short
            ],
        )
        .map_err(sql)?;
    }
    trim_history(conn).map_err(sql)?;

    for p in &backup.progress {
        if !is_uri(&p.path) || p.pos < 0.0 || p.dur < 0.0 {
            continue;
        }
        conn.execute(
            "INSERT INTO progress(path,pos,dur,updated_at) VALUES(?1,?2,?3,?4)
             ON CONFLICT(path) DO UPDATE SET pos=?2, dur=?3, updated_at=?4
             WHERE excluded.updated_at > progress.updated_at",
            params![p.path, p.pos, p.dur, p.updated_at.min(now)],
        )
        .map_err(sql)?;
    }

    // What only one of them knows, as the user's notes, is kept from either.
    for m in &backup.media {
        if !is_uri(&m.uri) || !is_source(&m.source_id) {
            continue;
        }
        conn.execute(
            "INSERT INTO media_meta(uri,source_id,title,description,tags,subtitle_path,thumbnail,duration,updated_at,details,media_kind)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(uri) DO UPDATE SET
               title=CASE WHEN ?3<>'' AND (?9>updated_at OR title='') THEN ?3 ELSE title END,
               duration=CASE WHEN ?8>0 AND (?9>updated_at OR duration<=0) THEN ?8 ELSE duration END,
               description=CASE WHEN ?9>updated_at THEN COALESCE(?4,description) ELSE COALESCE(description,?4) END,
               tags=CASE WHEN ?9>updated_at THEN COALESCE(?5,tags) ELSE COALESCE(tags,?5) END,
               subtitle_path=CASE WHEN ?9>updated_at THEN COALESCE(?6,subtitle_path) ELSE COALESCE(subtitle_path,?6) END,
               thumbnail=CASE WHEN ?9>updated_at THEN COALESCE(?7,thumbnail) ELSE COALESCE(thumbnail,?7) END,
               details=CASE WHEN ?9>updated_at THEN COALESCE(?10,details) ELSE COALESCE(details,?10) END,
               media_kind=CASE WHEN ?9>updated_at THEN COALESCE(?11,media_kind) ELSE COALESCE(media_kind,?11) END,
               updated_at=MAX(?9,updated_at)",
            params![
                m.uri,
                m.source_id,
                short(&m.title, 300),
                m.description,
                m.tags,
                m.subtitle_path,
                link(&m.thumbnail),
                m.duration.max(0.0),
                m.updated_at.min(now),
                valid_details(m.details.clone()),
                m.media_kind.as_deref().map(kind)
            ],
        )
        .map_err(sql)?;
    }

    for h in &backup.hidden {
        if !matches!(h.kind.as_str(), "video" | "channel") || !is_uri(&h.value) {
            continue;
        }
        conn.execute(
            "INSERT OR IGNORE INTO rec_hidden(kind,source_id,value,label,created_at)
             VALUES(?1,?2,?3,?4,?5)",
            params![
                h.kind,
                h.source_id,
                h.value,
                short(&h.label, 300),
                h.created_at.min(now)
            ],
        )
        .map_err(sql)?;
    }
    Ok(added)
}

/// Brings the videos of a list together; the name and the order are those of
/// the one changed last. Whether the list was not here before.
fn merge_list(
    conn: &Connection,
    keys: &LinkKeys,
    list: &Playlist,
    now: i64,
) -> Result<bool, String> {
    let sql = |e: rusqlite::Error| e.to_string();
    let is_later = list.id == LATER;
    let mut is_new = false;
    let mut theirs_first = false;
    if !is_later {
        let is_id =
            (1..=64).contains(&list.id.len()) && list.id.chars().all(|c| c.is_ascii_alphanumeric());
        let Some(name) = valid_name(&list.name).ok().filter(|_| is_id) else {
            return Ok(false);
        };
        let changed = list.updated_at.min(now);
        let here: Option<i64> = conn
            .query_row(
                "SELECT updated_at FROM playlists WHERE id=?1",
                [&list.id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)?;
        is_new = here.is_none();
        theirs_first = here.is_none_or(|at| changed > at);
        if is_new {
            conn.execute(
                "INSERT INTO playlists(id,name,created_at,updated_at,place)
                 SELECT ?1,?2,?3,?4,COALESCE(MAX(place),0)+1 FROM playlists",
                params![list.id, name, list.created_at.min(now), changed],
            )
            .map_err(sql)?;
        } else if theirs_first {
            conn.execute(
                "UPDATE playlists SET name=?2, updated_at=?3 WHERE id=?1",
                params![list.id, name, changed],
            )
            .map_err(sql)?;
        }
    }

    let mine: Vec<String> = conn
        .prepare("SELECT link FROM playlist_items WHERE playlist=?1 ORDER BY place")
        .and_then(|mut s| s.query_map([&list.id], |r| r.get(0))?.collect())
        .map_err(sql)?;
    let theirs: Vec<(String, &Listed)> = list
        .videos
        .iter()
        .filter(|v| is_uri(&v.uri) && is_source(&v.source_id))
        .map(|v| (key(keys, v.uri.trim()), v))
        .collect();
    let mut put = conn
        .prepare(
            "INSERT INTO playlist_items(playlist,link,uri,source_id,title,thumbnail,duration,media_kind,details,added_at,place)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,0) ON CONFLICT(playlist,link) DO NOTHING",
        )
        .map_err(sql)?;
    for (link_key, v) in &theirs {
        put.execute(params![
            list.id,
            link_key,
            v.uri.trim(),
            v.source_id,
            short(&v.title, 300),
            link(&v.thumbnail),
            v.duration.max(0.0),
            kind(&v.media_kind),
            valid_details(v.details.clone()),
            v.added_at.min(now)
        ])
        .map_err(sql)?;
    }
    let theirs = theirs.into_iter().map(|(link_key, _)| link_key);
    let order: Vec<String> = if theirs_first {
        theirs.chain(mine).collect()
    } else {
        mine.into_iter().chain(theirs).collect()
    };
    let mut seen = HashSet::new();
    let mut place = conn
        .prepare("UPDATE playlist_items SET place=?3 WHERE playlist=?1 AND link=?2")
        .map_err(sql)?;
    for (i, link_key) in order.iter().filter(|l| seen.insert(*l)).enumerate() {
        place
            .execute(params![list.id, link_key, i as i64])
            .map_err(sql)?;
    }
    Ok(is_new)
}

#[cfg(test)]
mod tests {
    use super::super::collect;
    use super::*;

    fn db(sql: &str) -> Connection {
        let conn = crate::db::init_db_at(std::path::Path::new(":memory:")).unwrap();
        conn.execute_batch(sql).unwrap();
        conn
    }

    fn all(conn: &Connection, sql: &str) -> Vec<String> {
        conn.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .flatten()
            .collect()
    }

    fn list(id: &str, name: &str, at: i64, links: &[&str]) -> String {
        let mut sql = String::new();
        if id != LATER {
            sql = format!("INSERT INTO playlists(id,name,created_at,updated_at,place) SELECT '{id}','{name}',1,{at},COUNT(*) FROM playlists;");
        }
        for (i, l) in links.iter().enumerate() {
            sql += &format!("INSERT INTO playlist_items(playlist,link,uri,source_id,title,media_kind,added_at,place) VALUES('{id}','t.test/{l}','https://t.test/{l}','tube','{l}','video',1,{i});");
        }
        sql
    }

    const KEPT: &str = "
        INSERT INTO follows(link,url,source_id,kind,title,added_at,checked_at) VALUES('t.test/@a','https://t.test/@a','tube','channel','A',1,9);
        INSERT INTO progress VALUES('https://t.test/1',50,100,10), ('https://t.test/2',5,100,10);
        INSERT INTO history(path,watched_at,plays,short) VALUES('https://t.test/1',10,3,0), ('https://t.test/2',10,1,1);
        INSERT INTO media_meta(uri,source_id,title,description,updated_at) VALUES('D:\\v\\a.mp4','local','Named','note',10);
        INSERT INTO rec_hidden VALUES('channel','tube','spam','Spam',1);";

    #[test]
    fn everything_comes_back_into_an_empty_app() {
        let from = db(&(KEPT.to_string()
            + &list(LATER, "", 0, &["x", "y"])
            + &list("aa", "Mix", 5, &["2", "1"])
            + &list("bb", "Empty", 5, &[])));
        let backup = collect(&from, Vec::new(), 20).unwrap();
        let to = db("");
        let keys = LinkKeys::default();
        let added = merge(&to, &keys, &backup, 30).unwrap();
        let expected = Added {
            follows: 1,
            playlists: 2,
            watched: 2,
        };
        assert_eq!(added, expected);
        let again = collect(&to, Vec::new(), 20).unwrap();
        let json = |b: &Backup| serde_json::to_string(b).unwrap();
        assert_eq!(json(&again), json(&backup));
        // It is looked at anew: what is there then is not news.
        assert_eq!(
            all(&to, "SELECT url FROM follows WHERE checked_at IS NULL").len(),
            1
        );
        // A second time changes nothing.
        assert_eq!(merge(&to, &keys, &backup, 30).unwrap(), Added::default());
        assert_eq!(json(&collect(&to, Vec::new(), 20).unwrap()), json(&backup));
    }

    #[test]
    fn what_is_newer_stays_and_nothing_is_lost() {
        let from = db(&(KEPT.to_string()
            + &list(LATER, "", 0, &["x", "y"])
            + &list("aa", "Old name", 5, &["1", "2", "3"])
            + &list("bb", "New name", 50, &["1", "2", "3"])));
        let backup = collect(&from, Vec::new(), 60).unwrap();
        let to = db(&("INSERT INTO progress VALUES('https://t.test/1',90,100,40), ('https://t.test/2',1,100,2);
             INSERT INTO history(path,watched_at,plays,short) VALUES('https://t.test/1',40,2,0);
             INSERT INTO media_meta(uri,source_id,title,updated_at) VALUES('D:\\v\\a.mp4','local','Newer',40);"
            .to_string()
            + &list(LATER, "", 0, &["y", "z"])
            + &list("aa", "Kept name", 40, &["3", "4"])
            + &list("bb", "Before", 40, &["3", "4"])));
        merge(&to, &LinkKeys::default(), &backup, 60).unwrap();
        let of = |id: &str| {
            all(
                &to,
                &format!("SELECT title FROM playlist_items WHERE playlist='{id}' ORDER BY place"),
            )
            .concat()
        };
        assert_eq!(of(LATER), "yzx");
        assert_eq!(of("aa"), "3412");
        assert_eq!(of("bb"), "1234");
        assert_eq!(
            all(&to, "SELECT name FROM playlists ORDER BY place"),
            ["Kept name", "New name"]
        );
        assert_eq!(
            all(&to, "SELECT CAST(pos AS TEXT) FROM progress ORDER BY path"),
            ["90.0", "5.0"]
        );
        assert_eq!(
            all(
                &to,
                "SELECT watched_at||'/'||plays FROM history ORDER BY path"
            ),
            ["40/3", "10/1"]
        );
        assert_eq!(all(&to, "SELECT title FROM media_meta"), ["Newer"]);
    }

    #[test]
    fn what_the_newer_one_lacks_is_kept() {
        let meta = "INSERT INTO media_meta(uri,source_id,title,subtitle_path,duration,updated_at,description,tags)";
        let from = db(&format!(
            "{meta} VALUES('https://t.test/1','tube','',NULL,0,9,NULL,NULL);"
        ));
        let to = db(&format!(
            "{meta} VALUES('https://t.test/1','tube','A','D:\\a.srt',60,1,'My notes','x');"
        ));
        let backup = collect(&from, Vec::new(), 20).unwrap();
        merge(&to, &LinkKeys::default(), &backup, 20).unwrap();
        assert_eq!(
            all(&to, "SELECT title||subtitle_path||CAST(duration AS INTEGER)||updated_at||description||tags FROM media_meta"),
            ["AD:\\a.srt609My notesx"]
        );
        // The other way round too: the older one has the notes.
        let backup = collect(&to, Vec::new(), 20).unwrap();
        merge(&from, &LinkKeys::default(), &backup, 20).unwrap();
        assert_eq!(
            all(
                &from,
                "SELECT title||description||tags||updated_at FROM media_meta"
            ),
            ["AMy notesx9"]
        );
    }

    #[test]
    fn a_changed_file_gets_nothing_strange_in() {
        let backup: Backup = serde_json::from_value(serde_json::json!({
            "follows": [
                { "url": "javascript:x", "source_id": "tube", "kind": "channel", "title": "", "added_at": 1 },
                { "url": "https://t.test/a", "source_id": "../x", "kind": "channel", "title": "", "added_at": 1 },
                { "url": "https://t.test/b", "source_id": "tube", "kind": "virus", "title": "", "added_at": 1 }
            ],
            "playlists": [{ "id": "a'; --", "name": "x", "created_at": 1, "updated_at": 1, "videos": [] },
                          { "id": "ok", "name": "  ", "created_at": 1, "updated_at": 1, "videos": [] }],
            "progress": [{ "path": "https://t.test/a", "pos": 1.0, "dur": 2.0, "updated_at": i64::MAX }]
        }))
        .unwrap();
        let to = db("");
        let added = merge(&to, &LinkKeys::default(), &backup, 60).unwrap();
        assert_eq!(added, Added::default());
        // Else it could never be changed again.
        assert_eq!(
            all(&to, "SELECT CAST(updated_at AS TEXT) FROM progress"),
            ["60"]
        );
    }
}
