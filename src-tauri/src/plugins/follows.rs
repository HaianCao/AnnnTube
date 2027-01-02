//! Channels, playlists and series the user follows, and the videos that turned
//! up in them since. Followed in the app, not on the site: no account is needed.

use super::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicUsize;

/// How many can be followed: each is asked for again every few hours.
pub(crate) const MAX_FOLLOWS: i64 = 300;
/// How many entries of one are read at a time.
const PAGE: u32 = 24;
/// Entries kept of each, besides those its page has now.
const KEPT: i64 = 60;
/// Entries shown of all of them together.
const SHOWN: usize = 400;
/// How many are asked at once.
const AT_ONCE: usize = 3;

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
/// When one is asked again: by itself, after a failure, and when the user asks.
const EVERY: i64 = 3 * 60 * MINUTE;
const AFTER_FAILURE: i64 = 30 * MINUTE;
const BY_HAND: i64 = MINUTE;

/// When the user last looked at what is new, in the settings table.
const SEEN_AT: &str = "follows_seen_at";

#[derive(Serialize, Debug)]
pub struct Follow {
    pub url: String,
    pub source_id: String,
    /// "channel", "playlist" or "series".
    pub kind: String,
    pub title: String,
    pub thumbnail: Option<String>,
    /// Its source is installed and on.
    pub available: bool,
    /// The last look at it failed.
    pub failed: bool,
    /// Videos of it that are new to the user.
    pub fresh: u32,
}

#[derive(Serialize, Debug, Default)]
pub struct FollowFeed {
    /// When it was read, to say what has been seen (`mark_follows_seen`).
    pub as_of: i64,
    pub follows: Vec<Follow>,
    /// Their videos, the newest first, as the source listed them; `is_new` on
    /// those that turned up since the user last looked.
    pub items: Vec<Value>,
}

/// Where a look at what is followed stands (event `follows://update`).
#[derive(Serialize, Clone)]
struct FollowProgress {
    done: usize,
    total: usize,
    /// There is something else to show.
    changed: bool,
}

/// The start of the day after `date` (`YYYY-MM-DD`), in ms; none when it is
/// less exact than that.
fn day_after(conn: &Connection, date: Option<&str>) -> Option<i64> {
    let date = date.filter(|d| d.len() == 10)?;
    conn.query_row("SELECT strftime('%s', ?1)", [date], |r| {
        r.get::<_, Option<String>>(0)
    })
    .ok()
    .flatten()?
    .parse::<i64>()
    .ok()
    .map(|s| s * 1000 + DAY)
}

/// Which entries of a page were added since the last look, given which were
/// known. An entry that is only listed because another one went is not new:
/// a channel has its new ones on top, before one that was known. Other lists may
/// have them at the end, which counts when `to_end` says the page reaches it.
fn added(known: &[bool], newest_first: bool, to_end: bool) -> Vec<bool> {
    let first = known.iter().position(|k| *k);
    let last = known.iter().rposition(|k| *k);
    let (Some(first), Some(last)) = (first, last) else {
        return vec![true; known.len()];
    };
    known
        .iter()
        .enumerate()
        .map(|(i, k)| {
            !k && if newest_first {
                i < last
            } else {
                i < first || (to_end && i > last)
            }
        })
        .collect()
}

/// What a look at a followed list found.
struct Page {
    title: String,
    thumbnail: Option<String>,
    items: Vec<RemoteVideoItem>,
    /// `items` has the end of the list.
    to_end: bool,
}

/// Saves what a look found. The first look only tells what was there already.
/// Whether there is something else to show.
fn store_page(
    conn: &Connection,
    keys: &hidden::LinkKeys,
    follow: &str,
    page: &Page,
    now: i64,
) -> Result<bool, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let found: Option<(String, bool)> = tx
        .query_row(
            "SELECT kind, checked_at IS NULL FROM follows WHERE link=?1",
            [follow],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    // Unfollowed meanwhile.
    let Some((kind, first_look)) = found else {
        return Ok(false);
    };
    let known: HashSet<String> = tx
        .prepare("SELECT link FROM follow_items WHERE follow=?1")
        .and_then(|mut s| {
            s.query_map([follow], |r| r.get(0))
                .map(|rows| rows.flatten().collect())
        })
        .map_err(|e| e.to_string())?;
    let mut seen = HashSet::new();
    let items: Vec<(String, &RemoteVideoItem)> = page
        .items
        .iter()
        .map(|i| (keys.key(&i.webpage_url), i))
        .filter(|(k, _)| seen.insert(k.clone()))
        .collect();
    let flags: Vec<bool> = items.iter().map(|(k, _)| known.contains(k)).collect();
    let news = added(&flags, kind == "channel", page.to_end);
    let mut changed = first_look;
    for (pos, (link, item)) in items.iter().enumerate() {
        let place = pos as i64;
        let is_known = flags[pos];
        let is_new = !first_look && news[pos];
        changed |= !is_known;
        // Without a date, new ones came now and the others are taken to be a
        // day apart, which only decides the order they are shown in.
        let at = match day_after(&tx, item.details.upload_date.as_deref()) {
            Some(t) => t.min(now) - place,
            None if is_new => now - place,
            None => now - (place + 1) * DAY,
        };
        let mut kept = (*item).clone();
        kept.details.description = None;
        let json = serde_json::to_string(&kept).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO follow_items(follow,link,item,at,found_at,old,listed_at)
             VALUES(?1,?2,?3,?4,?5,?6,?5)
             ON CONFLICT(follow,link) DO UPDATE SET item=?3, listed_at=?5",
            params![follow, link, json, at, now, !is_new],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.execute(
        "DELETE FROM follow_items WHERE follow=?1 AND listed_at<>?2 AND link NOT IN (
            SELECT link FROM follow_items WHERE follow=?1 ORDER BY at DESC LIMIT ?3)",
        params![follow, now, KEPT],
    )
    .map_err(|e| e.to_string())?;
    let title: String = page.title.trim().chars().take(200).collect();
    tx.execute(
        "UPDATE follows SET checked_at=?2, tried_at=?2, failed=0,
            title=CASE WHEN ?3<>'' THEN ?3 ELSE title END, thumbnail=COALESCE(?4,thumbnail)
         WHERE link=?1",
        params![follow, now, title, page.thumbnail],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(changed)
}

fn seen_at(conn: &Connection) -> i64 {
    crate::db::setting(conn, SEEN_AT)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// What is followed and its videos. `available`: the sources that are on.
fn read_feed(conn: &Connection, available: &HashSet<String>) -> Result<FollowFeed, String> {
    let seen_at = seen_at(conn);
    let mut follows: Vec<(String, Follow)> = conn
        .prepare(
            "SELECT link, url, source_id, kind, title, thumbnail, failed FROM follows
             ORDER BY title COLLATE NOCASE",
        )
        .and_then(|mut s| {
            s.query_map([], |r| {
                let source_id: String = r.get(2)?;
                Ok((
                    r.get(0)?,
                    Follow {
                        url: r.get(1)?,
                        available: available.contains(&source_id),
                        source_id,
                        kind: r.get(3)?,
                        title: r.get(4)?,
                        thumbnail: r.get(5)?,
                        failed: r.get(6)?,
                        fresh: 0,
                    },
                ))
            })
            .map(|rows| rows.flatten().collect())
        })
        .map_err(|e| e.to_string())?;
    let places: HashMap<String, usize> = follows
        .iter()
        .enumerate()
        .filter(|(_, (_, f))| f.available)
        .map(|(i, (link, _))| (link.clone(), i))
        .collect();
    let mut stmt = conn
        .prepare(
            "SELECT follow, link, item, old=0 AND found_at>?1 FROM follow_items ORDER BY at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([seen_at], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut items = Vec::new();
    // A video of two lists is shown once.
    let mut shown = HashSet::new();
    for (follow, link, json, is_new) in rows.flatten() {
        let Some(&place) = places.get(&follow) else {
            continue;
        };
        if !shown.insert(link) {
            continue;
        }
        if is_new {
            follows[place].1.fresh += 1;
        }
        if items.len() < SHOWN {
            if let Ok(Value::Object(mut item)) = serde_json::from_str(&json) {
                item.insert("is_new".into(), is_new.into());
                items.push(Value::Object(item));
            }
        }
    }
    Ok(FollowFeed {
        as_of: now_ms(),
        follows: follows.into_iter().map(|(_, f)| f).collect(),
        items,
    })
}

/// For how long a video of what is followed is news on Home, how many each list
/// may have there and how many all of them.
const NEWS: i64 = 14 * DAY;
const NEWS_OF_EACH: usize = 2;
const NEWS_OF_ALL: usize = 12;

/// The newest videos of what is followed on `sources`, for Home. Those whose
/// source tells no date count once they turn up after the first look: what was
/// there already may be of any age.
pub(super) fn news(conn: &Connection, sources: &HashSet<String>, now: i64) -> Vec<RemoteVideoItem> {
    let rows: Vec<(String, String, bool)> = conn
        .prepare(
            "SELECT i.follow, i.item, i.old FROM follow_items i JOIN follows f ON f.link=i.follow
             WHERE i.at>=?1 ORDER BY i.at DESC",
        )
        .and_then(|mut s| {
            s.query_map([now - NEWS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map(|rows| rows.flatten().collect())
        })
        .unwrap_or_default();
    let mut of_each: HashMap<String, usize> = HashMap::new();
    let mut news = Vec::new();
    for (follow, json, old) in rows {
        let Ok(mut item) = serde_json::from_str::<RemoteVideoItem>(&json) else {
            continue;
        };
        let undated = item.details.upload_date.is_none();
        let had = of_each.entry(follow).or_default();
        if (old && undated) || *had == NEWS_OF_EACH || !sources.contains(&item.plugin_id) {
            continue;
        }
        *had += 1;
        item.origin = Some(RecOrigin::Followed);
        news.push(item);
        if news.len() == NEWS_OF_ALL {
            break;
        }
    }
    news
}

/// The followed lists to look at now: (link, url, source, kind).
fn due(conn: &Connection, by_hand: bool, now: i64) -> Vec<(String, String, String, String)> {
    let wait = if by_hand { BY_HAND } else { EVERY };
    conn.prepare(
        "SELECT link, url, source_id, kind FROM follows
         WHERE tried_at IS NULL OR tried_at > ?1
            OR tried_at <= ?1 - CASE WHEN failed=1 THEN MIN(?2,?3) ELSE ?2 END
         ORDER BY tried_at",
    )
    .and_then(|mut s| {
        s.query_map([now, wait, AFTER_FAILURE], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .map(|rows| rows.flatten().collect())
    })
    .unwrap_or_default()
}

/// Reads the page of a followed list where its new entries are.
fn look(
    ctx: &PluginContext<'_>,
    source: &EnabledSource,
    url: &str,
    kind: CollectionKind,
) -> Result<Page, String> {
    search_apart(ctx, |ctx| {
        let adapter = source.adapter.as_ref();
        let c = list_collection(adapter, ctx, url, kind, PAGE, 0)?;
        let mut items = c.items;
        let count = c.item_count.unwrap_or(0);
        let mut to_end = c.listed < PAGE as usize && count <= PAGE;
        // Entries may be added at the end of a list that is not a channel.
        if kind != CollectionKind::Channel && count > PAGE {
            let last = list_collection(adapter, ctx, url, kind, PAGE, (count - PAGE).max(PAGE))?;
            items.extend(last.items);
            to_end = true;
        }
        let mut items = without_page(url, items);
        mark_collections(&adapter.info(), &mut items);
        items.retain(|i| i.media_kind != "collection");
        Ok(Page {
            title: c.title,
            thumbnail: c.thumbnail.filter(|t| crate::utils::is_web_link(t)),
            items,
            to_end,
        })
    })
}

/// How links are compared, with the rules of every source installed.
pub fn all_link_keys(app: &AppHandle) -> hidden::LinkKeys {
    let infos: Vec<PluginInfo> = all_adapters(app).iter().map(|a| a.info()).collect();
    hidden::LinkKeys::of(&infos)
}

/// Whether `link` may be followed: not past the limit, except for one that is
/// followed already, which changes nothing.
fn check_room(conn: &Connection, link: &str) -> Result<(), String> {
    let others: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM follows WHERE link <> ?1",
            [link],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if others >= MAX_FOLLOWS {
        return Err(err!("follow.tooMany", n = MAX_FOLLOWS));
    }
    Ok(())
}

/// Follows a list the app can open.
// Off the UI thread, as those below: reads the sources' files.
#[tauri::command(async)]
pub fn follow_collection(
    app: AppHandle,
    db: State<'_, DbState>,
    url: String,
    kind: Option<String>,
    title: String,
    thumbnail: Option<String>,
) -> Result<(), String> {
    let url = url.trim().to_string();
    if url.len() > 2048 {
        return Err(err!("link.noSource"));
    }
    let info = find_enabled_adapter(&app, &db, &url)
        .ok_or_else(|| err!("link.noSource"))?
        .info();
    if !info.capabilities.collections {
        return Err(err!("collections.unsupported", source = info.name));
    }
    let kind = kind
        .as_deref()
        .and_then(CollectionKind::parse)
        .or_else(|| link_kind(&info, &url))
        .unwrap_or(CollectionKind::Playlist);
    let title: String = title.trim().chars().take(200).collect();
    let thumbnail = thumbnail.filter(|t| crate::utils::is_web_link(t));
    let link = all_link_keys(&app).key(&url);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    check_room(&conn, &link)?;
    conn.execute(
        "INSERT INTO follows(link,url,source_id,kind,title,thumbnail,added_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(link) DO NOTHING",
        params![
            link,
            url,
            info.id,
            kind.as_str(),
            title,
            thumbnail,
            now_ms()
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command(async)]
pub fn unfollow_collection(
    app: AppHandle,
    db: State<'_, DbState>,
    url: String,
) -> Result<(), String> {
    let link = all_link_keys(&app).key(&url);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    forget_follow(&conn, &link, &url)
}

/// By its address too: the rules that made `link` may have changed since.
fn forget_follow(conn: &Connection, link: &str, url: &str) -> Result<(), String> {
    for sql in [
        "DELETE FROM follow_items WHERE follow IN (SELECT link FROM follows WHERE link=?1 OR url=?2)",
        "DELETE FROM follows WHERE link=?1 OR url=?2",
    ] {
        conn.execute(sql, params![link, url])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn list_follows(app: AppHandle, db: State<'_, DbState>) -> Result<FollowFeed, String> {
    let available: HashSet<String> = enabled_sources(&app, &db, |c| c.collections)
        .iter()
        .map(|s| s.adapter.info().id)
        .collect();
    let feed = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        read_feed(&conn, &available)?
    };
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
    remember_links(
        feed.items
            .iter()
            .map(|i| (text(i, "webpage_url"), text(i, "plugin_id")))
            .chain(
                feed.follows
                    .iter()
                    .map(|f| (f.url.clone(), f.source_id.clone())),
            ),
    );
    Ok(feed)
}

/// The user has seen what was new at `as_of` (`FollowFeed::as_of`).
#[tauri::command]
pub fn mark_follows_seen(db: State<'_, DbState>, as_of: i64) -> Result<(), String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    mark_seen(&conn, as_of.min(now_ms()))
}

fn mark_seen(conn: &Connection, now: i64) -> Result<(), String> {
    crate::db::write_setting(conn, SEEN_AT, &now.to_string())
}

/// Lets the next look begin once this one ended, however it did.
struct Looking;
static LOOKING: AtomicBool = AtomicBool::new(false);
impl Drop for Looking {
    fn drop(&mut self) {
        LOOKING.store(false, Ordering::SeqCst);
    }
}

/// Looks for new videos in what is followed: what has not been looked at for a
/// few hours, or, asked by the user, all of it. False when a look is under way
/// already, which takes in what was followed since it began.
#[tauri::command]
pub async fn check_follows(
    app: AppHandle,
    db: State<'_, DbState>,
    by_hand: bool,
) -> Result<bool, String> {
    if LOOKING.swap(true, Ordering::SeqCst) {
        return Ok(false);
    }
    let _looking = Looking;
    let mut by_hand_now = by_hand;
    let mut looked: HashSet<String> = HashSet::new();
    loop {
        let sources = enabled_sources(&app, &db, |c| c.collections);
        let mut work = {
            let conn = db.0.lock().map_err(|e| e.to_string())?;
            due(&conn, by_hand_now, now_ms())
        };
        by_hand_now = false;
        work.retain(|(link, _, source, _)| {
            !looked.contains(link) && sources.iter().any(|s| &s.adapter.info().id == source)
        });
        if work.is_empty() {
            return Ok(true);
        }
        looked.extend(work.iter().map(|w| w.0.clone()));
        let engine = work.iter().any(|(_, _, id, _)| {
            sources
                .iter()
                .any(|s| &s.adapter.info().id == id && uses_engine(&s.adapter.info()))
        });
        if engine {
            ensure_engine(&app).await?;
        }
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || look_at_all(&app, &sources, &work))
            .await
            .map_err(|e| e.to_string())?;
    }
}

fn look_at_all(
    app: &AppHandle,
    sources: &[EnabledSource],
    work: &[(String, String, String, String)],
) {
    let bin = ytdlp_path(app);
    let keys = all_link_keys(app);
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let total = work.len();
    std::thread::scope(|s| {
        for _ in 0..AT_ONCE.min(total) {
            s.spawn(|| {
                while let Some((link, url, id, kind)) =
                    work.get(next.fetch_add(1, Ordering::SeqCst))
                {
                    let Some(source) = sources.iter().find(|s| &s.adapter.info().id == id) else {
                        continue;
                    };
                    let ctx = PluginContext::new(app, bin.clone(), source.cookies.clone());
                    let kind = CollectionKind::parse(kind).unwrap_or(CollectionKind::Playlist);
                    let page = look(&ctx, source, url, kind);
                    let changed = match app.state::<DbState>().0.lock() {
                        Ok(conn) => match page {
                            Ok(page) => {
                                store_page(&conn, &keys, link, &page, now_ms()).unwrap_or(false)
                            }
                            Err(_) => conn
                                .execute(
                                    "UPDATE follows SET tried_at=?2, failed=1 WHERE link=?1",
                                    params![link, now_ms()],
                                )
                                .is_ok(),
                        },
                        Err(_) => false,
                    };
                    let done = done.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = app.emit(
                        "follows://update",
                        FollowProgress {
                            done,
                            total,
                            changed,
                        },
                    );
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = crate::db::init_db_at(Path::new(":memory:")).unwrap();
        for (link, kind) in [("c", "channel"), ("p", "playlist")] {
            conn.execute(
                "INSERT INTO follows(link,url,source_id,kind,title,added_at) VALUES(?1,?1,'s',?2,?1,1)",
                [link, kind],
            )
            .unwrap();
        }
        conn
    }

    fn page(links: &[&str]) -> Page {
        Page {
            title: "Name".into(),
            thumbnail: None,
            items: links
                .iter()
                .map(|l| RemoteVideoItem {
                    webpage_url: format!("https://x.test/{l}"),
                    title: (*l).into(),
                    ..Default::default()
                })
                .collect(),
            to_end: true,
        }
    }

    fn look_found(conn: &Connection, follow: &str, links: &[&str], now: i64) -> bool {
        store_page(
            conn,
            &hidden::LinkKeys::default(),
            follow,
            &page(links),
            now,
        )
        .unwrap()
    }

    fn feed(conn: &Connection) -> FollowFeed {
        read_feed(conn, &HashSet::from(["s".to_string()])).unwrap()
    }

    fn titles(feed: &FollowFeed, only_new: bool) -> Vec<String> {
        feed.items
            .iter()
            .filter(|i| !only_new || i["is_new"] == true)
            .map(|i| i["title"].as_str().unwrap().to_string())
            .collect()
    }

    const NOW: i64 = 1_796_720_439_000;

    #[test]
    fn at_the_limit_only_what_is_followed_already_may_be_followed() {
        let conn = db();
        for n in 2..MAX_FOLLOWS {
            assert!(check_room(&conn, "new").is_ok());
            conn.execute(
                "INSERT INTO follows(link,url,source_id,kind,title,added_at) VALUES(?1,?1,'s','channel','x',1)",
                [format!("more{n}")],
            )
            .unwrap();
        }
        assert!(check_room(&conn, "new").is_err());
        assert!(check_room(&conn, "c").is_ok());
    }

    #[test]
    fn only_what_turns_up_after_the_first_look_is_new() {
        let conn = db();
        assert!(look_found(&conn, "c", &["b", "a"], NOW));
        assert_eq!(titles(&feed(&conn), false), ["b", "a"]);
        assert!(titles(&feed(&conn), true).is_empty());
        assert!(!look_found(&conn, "c", &["b", "a"], NOW + 1), "the same");
        assert!(look_found(&conn, "c", &["d", "c", "b", "a"], NOW + 2));
        let f = feed(&conn);
        assert_eq!(titles(&f, false), ["d", "c", "b", "a"]);
        assert_eq!(titles(&f, true), ["d", "c"]);
        assert_eq!(f.follows[0].title, "Name");
        assert_eq!(f.follows[0].fresh, 2);
        mark_seen(&conn, NOW + 3).unwrap();
        assert!(titles(&feed(&conn), true).is_empty());
    }

    #[test]
    fn an_old_video_listed_as_another_went_is_not_new() {
        let conn = db();
        look_found(&conn, "c", &["c", "b"], NOW);
        look_found(&conn, "c", &["c", "a"], NOW + 1);
        assert!(titles(&feed(&conn), true).is_empty());
        assert_eq!(
            added(&[false, true, false], true, true),
            [true, false, false]
        );
        assert_eq!(
            added(&[false, true, false], false, true),
            [true, false, true]
        );
        assert_eq!(added(&[true, false], false, false), [false, false]);
        assert_eq!(added(&[true, false, true], false, true), [false; 3]);
        assert_eq!(added(&[false, false], true, false), [true, true]);
    }

    #[test]
    fn dates_decide_the_order_and_a_video_is_shown_once() {
        let conn = db();
        let keys = hidden::LinkKeys::default();
        let mut p = page(&["x", "y"]);
        p.items[0].details.upload_date = Some("2020-01-01".into());
        p.items[1].details.upload_date = Some("2026-12-07".into());
        store_page(&conn, &keys, "p", &p, NOW).unwrap();
        look_found(&conn, "c", &["x"], NOW);
        assert_eq!(titles(&feed(&conn), false), ["y", "x"]);
        assert!(
            read_feed(&conn, &HashSet::new()).unwrap().items.is_empty(),
            "nothing of a source that is off"
        );
    }

    #[test]
    fn home_gets_the_newest_of_what_is_followed() {
        let conn = db();
        let now = 1_797_984_000_000; // 2026-12-23
        let mut dated = page(&["a", "b", "c", "last year"]);
        for (item, date) in dated.items.iter_mut().zip(["22", "21", "20"]) {
            item.details.upload_date = Some(format!("2026-12-{date}"));
        }
        dated.items[3].details.upload_date = Some("2025-12-22".into());
        for item in &mut dated.items {
            item.plugin_id = "s".into();
        }
        store_page(&conn, &Default::default(), "c", &dated, now).unwrap();
        // Nothing tells how old what this one had at first is.
        let mut undated = page(&["x"]);
        undated.items[0].plugin_id = "s".into();
        store_page(&conn, &Default::default(), "p", &undated, now).unwrap();
        let on = |id: &str| HashSet::from([id.to_string()]);
        let found = |on: &HashSet<String>, now: i64| -> Vec<String> {
            let news = news(&conn, on, now);
            assert!(news.iter().all(|i| i.origin == Some(RecOrigin::Followed)));
            news.into_iter().map(|i| i.title).collect()
        };
        assert_eq!(found(&on("s"), now), ["a", "b"], "two of each at most");
        assert!(found(&on("other"), now).is_empty(), "its source is off");
        assert!(found(&on("s"), now + 30 * DAY).is_empty());
        let mut later = page(&["new", "x"]);
        later.items[0].plugin_id = "s".into();
        store_page(&conn, &Default::default(), "p", &later, now + DAY).unwrap();
        assert_eq!(found(&on("s"), now + DAY)[0], "new");
    }

    #[test]
    fn unfollowing_forgets_its_videos() {
        let conn = db();
        look_found(&conn, "c", &["a"], NOW);
        forget_follow(&conn, "other", "c").unwrap();
        assert!(feed(&conn).items.is_empty());
        assert!(!look_found(&conn, "c", &["a", "b"], NOW), "too late");
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM follow_items", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn each_is_looked_at_again_after_a_while() {
        let conn = db();
        let links = |by_hand, now| -> Vec<String> {
            due(&conn, by_hand, now).into_iter().map(|d| d.0).collect()
        };
        assert_eq!(links(false, NOW).len(), 2, "never looked at");
        look_found(&conn, "c", &["a"], NOW);
        conn.execute(
            "UPDATE follows SET tried_at=?1, failed=1 WHERE link='p'",
            [NOW],
        )
        .unwrap();
        assert!(links(true, NOW + 1).is_empty());
        assert_eq!(links(true, NOW + BY_HAND).len(), 2);
        assert_eq!(links(false, NOW + AFTER_FAILURE), ["p"]);
        assert_eq!(links(false, NOW + EVERY).len(), 2);
        assert_eq!(links(false, NOW - DAY).len(), 2, "the clock was set back");
    }
}
