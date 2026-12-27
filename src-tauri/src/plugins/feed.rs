//! Search, the recommended feed and related videos, gathered from every source turned on.

use super::*;
use std::collections::HashSet;

/// An enabled online source and what the search and recommendation commands
/// need to know about it.
pub(super) struct EnabledSource {
    pub(super) adapter: Box<dyn SourcePlugin>,
    pub(super) cookies: Cookies,
    pub(super) supports_shorts: bool,
    /// Has its own way to search for Shorts (see `PluginCapabilities::shorts`).
    pub(super) shorts_search: bool,
    pub(super) needs_engine: bool,
}

pub(super) fn enabled_sources(
    app: &AppHandle,
    db: &DbState,
    wanted: impl Fn(&PluginCapabilities) -> bool,
) -> Vec<EnabledSource> {
    all_adapters(app)
        .into_iter()
        .filter_map(|adapter| {
            let info = adapter.info();
            if info.id == "local"
                || !wanted(&info.capabilities)
                || !get_plugin_enabled(db, &info.id, info.enabled)
            {
                return None;
            }
            let supports_shorts = info.media_types.iter().any(|m| m == "short");
            Some(EnabledSource {
                cookies: get_plugin_cookies(db, &info),
                shorts_search: supports_shorts && info.capabilities.shorts,
                supports_shorts,
                needs_engine: info.needs_engine,
                adapter,
            })
        })
        .collect()
}

#[tauri::command]
pub async fn plugin_search(
    app: AppHandle,
    db: State<'_, DbState>,
    query: String,
    limit: Option<u32>,
    offset: Option<u32>,
    source: Option<String>,
) -> Result<Vec<RemoteVideoItem>, String> {
    let items = search_found(app, db, query, limit, offset, source).await?;
    remember_sources(&items);
    Ok(items)
}

async fn search_found(
    app: AppHandle,
    db: State<'_, DbState>,
    query: String,
    limit: Option<u32>,
    offset: Option<u32>,
    source: Option<String>,
) -> Result<Vec<RemoteVideoItem>, String> {
    let q = query.trim().to_string();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let count = limit.unwrap_or(18).clamp(1, 30);
    let start_offset = offset.unwrap_or(0).min(400);
    let mut enabled_adapters = enabled_sources(&app, &db, |c| c.search);
    if let Some(id) = source {
        enabled_adapters.retain(|a| a.adapter.info().id == id);
    }
    if enabled_adapters.is_empty() {
        return Ok(Vec::new());
    }
    if enabled_adapters.iter().any(|a| a.needs_engine) {
        ensure_engine(&app).await?;
    }
    // A second, smaller search for each source's Shorts, when its extension
    // can search for them on their own.
    let short_search: Vec<bool> = enabled_adapters.iter().map(|a| a.shorts_search).collect();

    tauri::async_runtime::spawn_blocking(move || {
        let bin = ytdlp_path(&app);
        let mut buckets: Vec<Vec<RemoteVideoItem>> = Vec::new();
        let mut first_err: Option<String> = None;

        let q_ref = q.as_str();
        let shorts_offset = (start_offset / count) * 10;

        let results: Vec<Result<Vec<RemoteVideoItem>, String>> = std::thread::scope(|s| {
            let mut handles = Vec::new();
            for (src, &shorts) in enabled_adapters.iter().zip(&short_search) {
                let adapter = &src.adapter;
                let ctx = PluginContext::new(&app, bin.clone(), src.cookies.clone());
                handles.push(s.spawn(move || adapter.search(&ctx, q_ref, count, start_offset)));
                if shorts {
                    let sctx = PluginContext::new(&app, bin.clone(), src.cookies.clone())
                        .wanting(WantKind::Short);
                    handles.push(s.spawn(move || adapter.search(&sctx, q_ref, 10, shorts_offset)));
                }
            }
            handles
                .into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|_| Err("Plugin thread panicked".into()))
                })
                .collect()
        });

        for res in results {
            match res {
                Ok(items) if !items.is_empty() => buckets.push(items),
                Ok(_) => {}
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }

        if buckets.is_empty() {
            if let Some(err) = first_err {
                return Err(err);
            }
            return Ok(Vec::new());
        }
        // All of them: the next page goes on after what each source gave here.
        Ok(interleave_buckets(buckets, usize::MAX))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Where each source's own feed goes on: a page of the feed shown at
/// `offset` keeps, under `offset + RECS_PAGE_STEP`, the cursor of the next
/// one. Keyed by (feed seed, source, what is wanted, offset).
type CursorKey = (u32, String, String, u32);
static FEED_CURSORS: std::sync::Mutex<Option<std::collections::HashMap<CursorKey, String>>> =
    std::sync::Mutex::new(None);

/// The cursor a source's feed starts from at `key`: none at the start, and
/// `None` when it has ended (or is not known, for an older feed).
fn feed_cursor(key: &CursorKey) -> Option<Option<String>> {
    if key.3 == 0 {
        return Some(None);
    }
    let cursors = FEED_CURSORS.lock().ok()?;
    cursors.as_ref()?.get(key).cloned().map(Some)
}

fn keep_feed_cursor(key: CursorKey, cursor: String) {
    if let Ok(mut cursors) = FEED_CURSORS.lock() {
        let map = cursors.get_or_insert_with(Default::default);
        // Feeds left behind by a refresh are not needed again.
        if map.len() > 400 {
            map.clear();
        }
        map.insert(key, cursor);
    }
}

/// The last first page of each source's own feed: what the shelf of playlists
/// takes its topics from.
type FeedStarts = std::collections::HashMap<String, Vec<RemoteVideoItem>>;
static FEED_STARTS: std::sync::Mutex<Option<FeedStarts>> = std::sync::Mutex::new(None);

fn keep_feed_start(id: &str, items: Vec<RemoteVideoItem>) {
    if let Ok(mut starts) = FEED_STARTS.lock() {
        starts
            .get_or_insert_with(Default::default)
            .insert(id.to_string(), items);
    }
}

/// Forgets what a source recommended, for an account signed out.
pub(super) fn forget_feed_start(id: &str) {
    if let Ok(mut starts) = FEED_STARTS.lock() {
        if let Some(map) = starts.as_mut() {
            map.remove(id);
        }
    }
}

/// What a source's own feed last started with. The first time there is none
/// yet, as Home asks for the feed and the shelf at once: it then waits up to
/// `patience`. Empty when the feed had nothing or did not come.
pub(super) fn feed_start(id: &str, patience: std::time::Duration) -> Vec<RemoteVideoItem> {
    let until = std::time::Instant::now() + patience;
    loop {
        if let Ok(starts) = FEED_STARTS.lock() {
            if let Some(items) = starts.as_ref().and_then(|m| m.get(id)) {
                return items.clone();
            }
        }
        if std::time::Instant::now() >= until {
            return Vec::new();
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

/// Runs a search the app makes on its own, first without the user's account,
/// so that it does not enter the search history the site keeps of them. With
/// it only when the site refuses otherwise.
pub(super) fn search_apart<T>(
    ctx: &PluginContext<'_>,
    search: impl Fn(&PluginContext<'_>) -> Result<T, String>,
) -> Result<T, String> {
    if !ctx.cookies.any() {
        return search(ctx);
    }
    let mut apart = ctx.clone();
    apart.cookies = Cookies::None;
    search(&apart).or_else(|_| search(ctx))
}

/// Whether a source's own recommendations can be had: it has some, and they
/// need no sign-in or the user signed in: for a script in the app, as it cannot
/// have a browser's cookies (see `Cookies::account`).
pub(super) fn own_feed_ready(info: &PluginInfo, cookies: &Cookies) -> bool {
    let signed_in = match cookies {
        Cookies::Session(_) => true,
        _ => info.runtime != "js" && cookies.any(),
    };
    info.capabilities.feed && (!info.capabilities.feed_login || signed_in)
}

/// Marks where a list of recommendations came from.
fn tagged(items: Vec<RemoteVideoItem>, origin: RecOrigin) -> Vec<RemoteVideoItem> {
    items
        .into_iter()
        .map(|mut it| {
            it.origin = Some(origin.clone());
            it
        })
        .collect()
}

/// Each video with its place among those found the same way, in the order
/// they came.
fn with_ranks(items: Vec<RemoteVideoItem>) -> Vec<(RemoteVideoItem, usize)> {
    let mut counts: std::collections::HashMap<Option<RecOrigin>, usize> = Default::default();
    items
        .into_iter()
        .map(|it| {
            let n = counts.entry(it.origin.clone()).or_default();
            *n += 1;
            (it, *n - 1)
        })
        .collect()
}

/// How many more than a page needs a source's own feed is asked for: videos
/// watched or hidden are left out, and the page should still be full.
const FEED_SPARE: u32 = 4;

/// What one source is asked for a page of the feed.
struct FeedAsk {
    id: String,
    want: WantKind,
    /// Where its own feed goes on; `None`: it is not to be asked.
    feed: Option<Option<String>>,
    req: RecRequest,
    seed: u32,
    offset: u32,
}

impl FeedAsk {
    fn run(&self, app: &AppHandle, bin: PathBuf, src: &EnabledSource) -> Vec<RemoteVideoItem> {
        let ctx = PluginContext::new(app, bin, src.cookies.clone()).wanting(self.want);
        let mut items = Vec::new();
        if let Some(cursor) = &self.feed {
            let page = src
                .adapter
                .feed(&ctx, self.req.limit + FEED_SPARE, cursor.as_deref())
                .unwrap_or_default();
            if let Some(next) = page.cursor {
                keep_feed_cursor(
                    (
                        self.seed,
                        self.id.clone(),
                        self.want.as_str().to_string(),
                        self.offset + RECS_PAGE_STEP,
                    ),
                    next,
                );
            }
            if self.offset == 0 && self.want != WantKind::Short {
                keep_feed_start(&self.id, page.items.clone());
            }
            items = tagged(page.items, RecOrigin::Feed);
        }
        // No feed of its own, or not now: the app's picks.
        if items.is_empty() && (!self.req.queries.is_empty() || !self.req.follow.is_empty()) {
            items = src.adapter.recommend(&ctx, &self.req).unwrap_or_default();
        }
        // What was asked apart for Shorts brings only Shorts: a long video it
        // finds is not what this source's own feed chose for the rest of the
        // page.
        if self.want == WantKind::Short {
            items.retain(|it| it.media_kind == "short");
        }
        items
    }
}

/// How long a page whose videos are there waits for its Shorts. They can take
/// four times as long: a source may try several pages, one after another.
const SHORTS_GRACE: Duration = Duration::from_millis(700);

/// The answers a page is made of: all `main` ones, and of the `shorts` asked
/// apart those that come before or within `grace` of the last main one. Also
/// whether every answer has come.
fn answers_in_time<T>(
    rx: &std::sync::mpsc::Receiver<(bool, T)>,
    mut main: usize,
    mut shorts: usize,
    grace: Duration,
) -> (Vec<T>, bool) {
    let mut came = Vec::new();
    let mut until = None;
    while main + shorts > 0 {
        let answer = if main > 0 {
            rx.recv().ok()
        } else {
            let until = *until.get_or_insert_with(|| std::time::Instant::now() + grace);
            let left = until.saturating_duration_since(std::time::Instant::now());
            match rx.recv_timeout(left) {
                Ok(answer) => Some(answer),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return (came, false),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => None,
            }
        };
        let Some((extra, items)) = answer else {
            break;
        };
        if extra {
            shorts -= 1;
        } else {
            main -= 1;
        }
        came.push(items);
    }
    (came, true)
}

/// Shorts that came too late for their page, by the feed's seed: the next page
/// of that feed shows them.
type LateShorts = std::collections::HashMap<u32, Vec<Vec<RemoteVideoItem>>>;
static LATE_SHORTS: std::sync::Mutex<Option<LateShorts>> = std::sync::Mutex::new(None);

fn keep_late_shorts(seed: u32, items: Vec<RemoteVideoItem>) {
    if items.is_empty() {
        return;
    }
    if let Ok(mut late) = LATE_SHORTS.lock() {
        let map = late.get_or_insert_with(Default::default);
        // Feeds left behind by a refresh are not needed again.
        if map.len() > 8 && !map.contains_key(&seed) {
            map.clear();
        }
        map.entry(seed).or_default().push(items);
    }
}

fn take_late_shorts(seed: u32) -> Vec<Vec<RemoteVideoItem>> {
    LATE_SHORTS
        .lock()
        .ok()
        .and_then(|mut late| late.as_mut()?.remove(&seed))
        .unwrap_or_default()
}

/// The feeds whose Shorts are still being looked for. A page asks for more
/// only once they are in: piled up they would slow every page down.
static SHORTS_UNDER_WAY: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// Marks the Shorts of a feed as being looked for until dropped; `None` when
/// they already are.
struct ShortsUnderWay(u32);

impl ShortsUnderWay {
    fn start(seed: u32) -> Option<Self> {
        let mut seeds = SHORTS_UNDER_WAY.lock().ok()?;
        if seeds.contains(&seed) {
            return None;
        }
        seeds.push(seed);
        Some(ShortsUnderWay(seed))
    }
}

impl Drop for ShortsUnderWay {
    fn drop(&mut self) {
        if let Ok(mut seeds) = SHORTS_UNDER_WAY.lock() {
            seeds.retain(|s| *s != self.0);
        }
    }
}

/// The recommended feed, in two tiers, for each source:
/// 1. its own recommendations, when it has some and what they need is there
///    (the user signed in, for a source whose feed needs it);
/// 2. otherwise, or when they run out, what the app hands it from the
///    history (`RecRequest`): topics to search, an explore topic, and the
///    videos it played that the user really watched, to list more like.
///
/// Every video found, from every source, is then scored on one scale and the
/// page filled best first while kept varied (see `rank`). What the page shows
/// is counted, and what of it the user opens lifts what found it next time
/// (see `bandit`). Videos the user hid or watched are left out throughout.
#[tauri::command]
pub async fn plugin_recommendations(
    app: AppHandle,
    db: State<'_, DbState>,
    limit: Option<u32>,
    kind: Option<String>,
    offset: Option<u32>,
    seed: Option<u32>,
    source: Option<String>,
) -> Result<Vec<RemoteVideoItem>, String> {
    let items = recommendations_found(app, db, limit, kind, offset, seed, source).await?;
    remember_sources(&items);
    Ok(items)
}

async fn recommendations_found(
    app: AppHandle,
    db: State<'_, DbState>,
    limit: Option<u32>,
    kind: Option<String>,
    offset: Option<u32>,
    seed: Option<u32>,
    // The one source to ask; all of them without it.
    source: Option<String>,
) -> Result<Vec<RemoteVideoItem>, String> {
    let count = limit.unwrap_or(16).clamp(2, 30);
    let start_offset = offset.unwrap_or(0).min(1000);
    let target_kind = kind.unwrap_or_else(|| "all".into());
    // The seed picks which topics and result pages a feed starts from, so a
    // refresh with a new seed brings different videos, while loading more with
    // the same seed carries on from the same mix.
    let seed = seed.unwrap_or(0);
    let page = start_offset / RECS_PAGE_STEP;
    let page_idx = seeded_page(page, seed);
    let mut enabled_adapters = enabled_sources(&app, &db, |c| c.recommend || c.feed);
    if let Some(id) = &source {
        enabled_adapters.retain(|a| a.adapter.info().id == *id);
    }
    if target_kind == "short" {
        // The Shorts feed asks only sources that have Shorts.
        enabled_adapters.retain(|a| a.supports_shorts);
    }
    if enabled_adapters.is_empty() {
        return Ok(Vec::new());
    }
    let infos: Vec<PluginInfo> = enabled_adapters.iter().map(|s| s.adapter.info()).collect();
    let now = now_ms();
    let keys = hidden::LinkKeys::of(&infos);
    bandit::remember_link_keys(&keys);
    // On the first page only: the next ones would have the same again.
    let followed_on: HashSet<String> = if start_offset == 0 {
        enabled_sources(&app, &db, |c| c.collections)
            .iter()
            .map(|s| s.adapter.info().id)
            .filter(|id| source.as_ref().is_none_or(|one| one == id))
            .collect()
    } else {
        HashSet::new()
    };
    let (followed, watched, hidden, arms) =
        db.0.lock()
            .map(|conn| {
                (
                    follows::news(&conn, &followed_on, now),
                    watched_videos(&conn, now),
                    Hidden::read(&conn, keys),
                    bandit::Arms::read(&conn, now),
                )
            })
            .unwrap_or_default();
    let topics = history_topics(&watched, &hidden);
    let has_history = !topics.is_empty();
    let source_ids: Vec<String> = infos.iter().map(|i| i.id.clone()).collect();
    let profile = rank::Profile::new(&topics, &watched, &source_ids);
    let mut draws = bandit::Draws::new(arms, page_random(seed ^ DRAW_SEED, page_idx as usize));
    let queries = pick_page_queries(
        &topics,
        &explore_topics(&current_locale()),
        page,
        seed,
        &mut |arm| draws.of(arm),
    );

    // Each source is asked for what the feed shows; on Home ("all") a source
    // that can search for Shorts on its own is also asked for them apart.
    let main_want = match target_kind.as_str() {
        "short" => WantKind::Short,
        "video" => WantKind::Video,
        _ => WantKind::Any,
    };
    let follow = videos_to_follow(&watched);
    let mut random = page_random(seed ^ 0x5EED, page_idx as usize);
    // For each source and each thing wanted of it: where its own feed goes
    // on (`None`: not to be asked), and what to hand it otherwise.
    let mut asks: Vec<(usize, WantKind, Option<Option<String>>, RecRequest)> = Vec::new();
    for (i, (src, info)) in enabled_adapters.iter().zip(&infos).enumerate() {
        let caps = &info.capabilities;
        // Two of the six videos most worth following on this source, a
        // different two from page to page.
        let mut like = Vec::new();
        if caps.own_related {
            let mut mine: Vec<_> = follow
                .iter()
                .filter(|w| src.adapter.matches_url(&w.path))
                .take(6)
                .collect();
            while like.len() < 2 && !mine.is_empty() {
                let w = mine.remove((random() * mine.len() as f64) as usize % mine.len());
                like.push((w.path.clone(), w.title.clone()));
            }
        }
        let mut wants = vec![(main_want, count)];
        if main_want == WantKind::Any && src.shorts_search {
            wants.push((WantKind::Short, 14));
        }
        for (want, limit) in wants {
            let feed = own_feed_ready(info, &src.cookies)
                .then(|| {
                    feed_cursor(&(
                        seed,
                        info.id.clone(),
                        want.as_str().to_string(),
                        start_offset,
                    ))
                })
                .flatten();
            let req = RecRequest {
                queries: if caps.recommend {
                    queries.clone()
                } else {
                    Vec::new()
                },
                // Videos like a long one are no Shorts.
                follow: if want == WantKind::Short {
                    Vec::new()
                } else {
                    like.clone()
                },
                limit,
            };
            asks.push((i, want, feed, req));
        }
    }

    if enabled_adapters.iter().any(|a| a.needs_engine) {
        ensure_engine(&app).await?;
    }

    let picked = tauri::async_runtime::spawn_blocking(move || {
        let bin = ytdlp_path(&app);
        let sources = std::sync::Arc::new(enabled_adapters);
        let (tx, rx) = std::sync::mpsc::channel();
        let (mut main_asks, mut shorts_asks) = (0, 0);
        let under_way = asks
            .iter()
            .any(|(_, want, _, _)| *want != main_want)
            .then(|| ShortsUnderWay::start(seed))
            .flatten();
        for (i, want, feed, req) in asks {
            // Asked apart from the rest of the page.
            let extra = want != main_want;
            if extra && under_way.is_none() {
                continue;
            }
            if extra {
                shorts_asks += 1;
            } else {
                main_asks += 1;
            }
            let ask = FeedAsk {
                id: infos[i].id.clone(),
                want,
                feed,
                req,
                seed,
                offset: start_offset,
            };
            let (app, bin, sources, tx) = (app.clone(), bin.clone(), sources.clone(), tx.clone());
            std::thread::spawn(move || {
                let items = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    ask.run(&app, bin, &sources[i])
                }));
                let _ = tx.send((extra, items.unwrap_or_default()));
            });
        }
        drop(tx);
        let (mut answers, all_in) = answers_in_time(&rx, main_asks, shorts_asks, SHORTS_GRACE);
        if target_kind == "all" {
            answers.extend(take_late_shorts(seed));
        }
        if !all_in {
            std::thread::spawn(move || {
                let _under_way = under_way;
                for (_, items) in rx {
                    keep_late_shorts(seed, items);
                }
            });
        }
        answers.push(followed);
        let found: Vec<(RemoteVideoItem, usize)> = answers
            .into_iter()
            .flat_map(with_ranks)
            .filter(|(it, _)| !hidden.leaves_out(it))
            .collect();
        let today = now / 86_400_000;
        let scored = rank::best_per_link(
            rank::score(found, &profile, &mut |arm| draws.of(arm), today),
            |url| hidden.link(url),
        );
        let share = if has_history {
            rank::EXPLORE_SHARE
        } else {
            0.0
        };
        let (shorts, videos): (Vec<_>, Vec<_>) = scored
            .into_iter()
            .partition(|s| s.item.media_kind == "short");
        let page: Vec<rank::Scored> = match target_kind.as_str() {
            "short" => rank::select(shorts, count as usize, share),
            "video" => rank::select(videos, count as usize, share),
            // A block of about three rows of videos and a full Shorts shelf.
            _ => {
                let mut page = rank::select(videos, count as usize, share);
                page.extend(rank::select(shorts, 14, share));
                page
            }
        };
        page
    })
    .await
    .map_err(|e| e.to_string())?;

    let shown: Vec<(String, Vec<String>)> = picked
        .iter()
        .map(|s| (s.item.webpage_url.clone(), s.arms.clone()))
        .collect();
    if let Ok(conn) = db.0.lock() {
        bandit::record_shown(&conn, &shown, now);
    }
    Ok(picked.into_iter().map(|s| s.item).collect())
}

/// What a source recommends when it does not choose itself: a search for
/// each query, and its related videos for each video to follow, all at once.
pub fn default_recommend<P: SourcePlugin + ?Sized>(
    plugin: &P,
    ctx: &PluginContext<'_>,
    req: &RecRequest,
) -> Result<Vec<RemoteVideoItem>, String> {
    // More than the page needs, so that ranking has a choice.
    let per_query = (req.limit * 2 / 3).max(4);
    let parts: Vec<Vec<RemoteVideoItem>> = std::thread::scope(|s| {
        let mut handles = Vec::new();
        for q in &req.queries {
            handles.push(s.spawn(move || {
                let origin = if q.explore {
                    RecOrigin::Explore(q.text.clone())
                } else {
                    RecOrigin::Topic(q.text.clone())
                };
                let found =
                    search_apart(ctx, |ctx| plugin.search(ctx, &q.text, per_query, q.offset))
                        .unwrap_or_default();
                tagged(found, origin)
            }));
        }
        for (url, title) in &req.follow {
            handles.push(s.spawn(move || {
                let found = plugin.related(ctx, url, title, 5).unwrap_or_default();
                tagged(without_page(url, found), RecOrigin::Follow(url.clone()))
            }));
        }
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_default())
            .collect()
    });
    Ok(parts.concat())
}

pub(super) fn interleave_buckets(
    mut buckets: Vec<Vec<RemoteVideoItem>>,
    max_items: usize,
) -> Vec<RemoteVideoItem> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut idx = 0usize;
    while out.len() < max_items {
        let mut progressed = false;
        for b in &mut buckets {
            if idx < b.len() {
                let item = b[idx].clone();
                if seen.insert(item.webpage_url.clone()) {
                    out.push(item);
                }
                progressed = true;
                if out.len() >= max_items {
                    break;
                }
            }
        }
        if !progressed {
            break;
        }
        idx += 1;
    }
    out
}

/// The words to search for videos like `title`: bracketed parts, hashtags and
/// symbols left out, at most six words.
pub fn related_query(title: &str) -> String {
    let mut plain = String::new();
    let mut depth = 0i32;
    for c in title.chars() {
        match c {
            '(' | '[' | '【' | '{' => depth += 1,
            ')' | ']' | '】' | '}' => depth = (depth - 1).max(0),
            _ if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    plain
        .split_whitespace()
        .filter(|w| !w.starts_with('#') && !w.starts_with('@'))
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .take(6)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Same page, whatever the scheme, `www.` or a trailing slash.
pub(super) fn same_link(a: &str, b: &str) -> bool {
    link_key(a) == link_key(b)
}

/// Related videos for sources without their own list: a search for the title.
pub fn default_related<P: SourcePlugin + ?Sized>(
    plugin: &P,
    ctx: &PluginContext<'_>,
    url: &str,
    title: &str,
    limit: u32,
) -> Result<Vec<RemoteVideoItem>, String> {
    let q = related_query(title);
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let same_title = |t: &str| t.trim().to_lowercase() == title.trim().to_lowercase();
    let found = search_apart(ctx, |ctx| {
        plugin.search(ctx, &q, limit.saturating_add(2), 0)
    })?;
    Ok(found
        .into_iter()
        // A copy under the same title is the same video to the viewer.
        .filter(|i| !same_link(&i.webpage_url, url) && !same_title(&i.title))
        .take(limit as usize)
        .collect())
}

/// Leaves out the page itself from a list of videos.
pub(super) fn without_page(url: &str, items: Vec<RemoteVideoItem>) -> Vec<RemoteVideoItem> {
    items
        .into_iter()
        .filter(|i| !same_link(&i.webpage_url, url))
        .collect()
}

pub(super) fn uses_engine(info: &PluginInfo) -> bool {
    info.needs_engine || info.runtime == "ytdlp"
}

/// Videos to watch after `url`, from the source that plays it.
#[tauri::command]
pub async fn plugin_related(
    app: AppHandle,
    db: State<'_, DbState>,
    url: String,
    title: Option<String>,
    limit: Option<u32>,
) -> Result<Vec<RemoteVideoItem>, String> {
    let items = related_found(app, db, url, title, limit).await?;
    remember_sources(&items);
    Ok(items)
}

async fn related_found(
    app: AppHandle,
    db: State<'_, DbState>,
    url: String,
    title: Option<String>,
    limit: Option<u32>,
) -> Result<Vec<RemoteVideoItem>, String> {
    let Some(adapter) = find_enabled_adapter(&app, &db, &url) else {
        return Ok(Vec::new());
    };
    let info = adapter.info();
    if !info.capabilities.related {
        return Ok(Vec::new());
    }
    if uses_engine(&info) {
        ensure_engine(&app).await?;
    }
    let cookies = get_plugin_cookies(&db, &info);
    let limit = limit.unwrap_or(12).clamp(1, 30);
    let title = title.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let ctx = PluginContext::new(&app, ytdlp_path(&app), cookies);
        let items = adapter.related(&ctx, &url, &title, limit)?;
        Ok(without_page(&url, items))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_feed_goes_on_from_where_its_last_page_ended() {
        let key = |offset: u32| (7u32, "src".to_string(), "all".to_string(), offset);
        assert_eq!(feed_cursor(&key(0)), Some(None), "from the start");
        assert_eq!(feed_cursor(&key(6)), None, "a page not reached");
        keep_feed_cursor(key(6), "next".into());
        assert_eq!(feed_cursor(&key(6)), Some(Some("next".into())));
        assert_eq!(
            feed_cursor(&(8, "src".into(), "all".into(), 6)),
            None,
            "another feed's"
        );
    }

    #[test]
    fn a_script_needs_the_account_signed_in_to_in_the_app() {
        let mut info = providers::builtin_adapters()[0].info();
        info.capabilities.feed = true;
        info.capabilities.feed_login = true;
        let browser = Cookies::Browser("opera".into());
        let session = Cookies::Session(std::sync::Arc::new(SignInSite {
            id: "tube".into(),
            login_cookie: "SID".into(),
            domains: vec!["tube.test".into()],
        }));
        info.runtime = "ytdlp".into();
        assert!(own_feed_ready(&info, &browser) && own_feed_ready(&info, &session));
        info.runtime = "js".into();
        assert!(!own_feed_ready(&info, &browser) && own_feed_ready(&info, &session));
        info.capabilities.feed_login = false;
        assert!(own_feed_ready(&info, &Cookies::None));
    }

    #[test]
    fn the_shelf_waits_only_for_the_first_feed() {
        let wait = std::time::Duration::from_secs(5);
        let item = |title: &str| RemoteVideoItem {
            title: title.into(),
            ..Default::default()
        };
        std::thread::scope(|s| {
            let shelf = s.spawn(|| feed_start("start-test", wait));
            std::thread::sleep(std::time::Duration::from_millis(200));
            keep_feed_start("start-test", vec![item("first")]);
            assert_eq!(shelf.join().unwrap()[0].title, "first");
        });
        let at_once = feed_start("start-test", std::time::Duration::ZERO);
        assert_eq!(at_once.len(), 1, "known from now on");
        forget_feed_start("start-test");
        assert!(feed_start("start-test", std::time::Duration::ZERO).is_empty());
    }

    #[test]
    fn a_page_does_not_wait_for_slow_shorts() {
        let grace = Duration::from_millis(100);
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send((true, "quick shorts")).unwrap();
        tx.send((false, "videos")).unwrap();
        let (came, all) = answers_in_time(&rx, 1, 2, grace);
        assert_eq!((came, all), (vec!["quick shorts", "videos"], false));
        tx.send((true, "slow shorts")).unwrap();
        assert_eq!(
            rx.recv().unwrap().1,
            "slow shorts",
            "left for the next page"
        );

        // Videos are always waited for, and an ask that broke ends the wait.
        let later = tx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            later.send((false, "slow videos")).unwrap();
        });
        assert_eq!(
            answers_in_time(&rx, 1, 0, grace),
            (vec!["slow videos"], true)
        );
        drop(tx);
        assert_eq!(answers_in_time(&rx, 1, 1, grace), (Vec::new(), true));

        let first = ShortsUnderWay::start(990_002);
        assert!(first.is_some());
        assert!(ShortsUnderWay::start(990_002).is_none(), "already asked");
        drop(first);
        assert!(ShortsUnderWay::start(990_002).is_some());

        let short = RemoteVideoItem::default();
        keep_late_shorts(990_001, vec![short]);
        keep_late_shorts(990_001, Vec::new());
        assert_eq!(take_late_shorts(990_001).len(), 1);
        assert!(take_late_shorts(990_001).is_empty(), "shown once");
    }

    #[test]
    fn classify_and_interleave_separate_shorts_and_balance_sources() {
        let none = ShortMarkers::default();
        let marked = ShortMarkers {
            url_contains: vec!["/shorts/".into()],
            title_contains: vec!["#Shorts".into()],
            max_seconds: 62.0,
        };
        let long = 600.0;
        // Up to 62 seconds is a Short on every source.
        assert_eq!(
            classify_media_kind("https://a.com/v/1", "Clip", 45.0, false, &none),
            "short"
        );
        // The link and title markers come from the extension only.
        assert_eq!(
            classify_media_kind("https://a.com/shorts/1", "Clip", long, false, &none),
            "video"
        );
        assert_eq!(
            classify_media_kind("https://a.com/shorts/1", "Clip", long, false, &marked),
            "short"
        );
        assert_eq!(
            classify_media_kind("https://a.com/v/1", "Fun #shorts", long, false, &marked),
            "short"
        );
        assert_eq!(
            classify_media_kind("https://a.com/v/1", "Full Ep", 1420.0, false, &marked),
            "video"
        );
        assert_eq!(
            classify_media_kind("https://b.com/@a/video/1", "Dance", long, true, &none),
            "short"
        );
        // An hour of video is none, even under the link of one.
        for short_only in [false, true] {
            assert_eq!(
                classify_media_kind(
                    "https://a.com/shorts/1",
                    "Live",
                    3600.0,
                    short_only,
                    &marked
                ),
                "video"
            );
        }
        assert!(is_newer_version("1.0.0", "1.1.0"));
        assert!(!is_newer_version("1.1.0", "1.0.0"));
        assert!(!is_newer_version("1.0.0", "1.0.0"));

        let make = |id: &str, url: &str| RemoteVideoItem {
            id: id.into(),
            plugin_id: id.into(),
            plugin_name: id.into(),
            title: id.into(),
            webpage_url: url.into(),
            thumbnail: None,
            duration: 120.0,
            uploader: None,
            media_kind: "video".into(),
            tags: vec![],
            score: 1.0,
            collection_kind: None,
            item_count: None,
            episode: None,
            origin: None,
            details: Default::default(),
        };
        let balanced = interleave_buckets(
            vec![
                vec![make("yt", "u1"), make("yt", "u2")],
                vec![make("bili", "u3"), make("bili", "u4")],
            ],
            4,
        );
        let ids: Vec<&str> = balanced.iter().map(|x| x.plugin_id.as_str()).collect();
        assert_eq!(ids, vec!["yt", "bili", "yt", "bili"]);

        // A search shows all that its sources gave, however many they are.
        let many: Vec<Vec<RemoteVideoItem>> = (0..6)
            .map(|s| {
                (0..16)
                    .map(|i| make(&format!("s{s}"), &format!("{s}/{i}")))
                    .collect()
            })
            .collect();
        assert_eq!(interleave_buckets(many, usize::MAX).len(), 6 * 16);
    }

    #[test]
    fn related_queries_and_collection_links() {
        assert_eq!(
            related_query("Sơn Tùng M-TP | Chúng Ta Của Tương Lai (Official MV) #shorts @sontung"),
            "Sơn Tùng M-TP Chúng Ta Của"
        );
        assert_eq!(related_query("[4K] 【MAD】 (live)"), "");
        assert!(same_link("https://www.a.com/v/1/", "http://a.com/v/1"));
        assert!(!same_link("https://a.com/v/1", "https://a.com/v/2"));

        let mut info = providers::LocalPlugin.info();
        info.channel_url_contains = vec!["/@".into(), "/channel/".into()];
        info.playlist_url_contains = vec!["/playlist?".into()];
        assert_eq!(
            link_kind(&info, "https://youtube.com/@abc"),
            Some(CollectionKind::Channel)
        );
        assert_eq!(
            link_kind(&info, "https://youtube.com/playlist?list=PL1"),
            Some(CollectionKind::Playlist)
        );
        assert_eq!(
            link_kind(&info, "https://youtube.com/watch?v=1&list=PL1"),
            None
        );
        assert_eq!(
            CollectionKind::parse("channel"),
            Some(CollectionKind::Channel)
        );
        assert_eq!(CollectionKind::parse("x"), None);

        // A series link is a series even where a playlist mark also fits.
        info.series_url_contains = vec!["/series/".into()];
        info.playlist_url_contains.push("list=".into());
        assert_eq!(
            link_kind(&info, "https://tv.example/series/7?list=1"),
            Some(CollectionKind::Series)
        );
        let item = |url: &str, kind: &str, ck: Option<&str>| RemoteVideoItem {
            id: url.into(),
            plugin_id: "x".into(),
            plugin_name: "X".into(),
            title: "t".into(),
            webpage_url: url.into(),
            thumbnail: None,
            duration: 30.0,
            uploader: None,
            media_kind: kind.into(),
            tags: vec![],
            score: 0.0,
            collection_kind: ck.map(String::from),
            item_count: None,
            episode: None,
            origin: None,
            details: Default::default(),
        };
        let mut items = vec![
            item("https://tv.example/series/7/season/2", "video", None),
            item("https://tv.example/@studio", "video", None),
            item("https://tv.example/watch?v=1", "video", None),
            item("https://tv.example/x", "collection", Some("series")),
            item("https://tv.example/y", "collection", Some("bogus")),
        ];
        mark_collections(&info, &mut items);
        let kinds: Vec<(&str, Option<&str>)> = items
            .iter()
            .map(|i| (i.media_kind.as_str(), i.collection_kind.as_deref()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ("collection", Some("series")),
                ("collection", Some("channel")),
                ("video", None),
                ("collection", Some("series")),
                ("collection", Some("playlist")),
            ]
        );
        assert_eq!(items[0].duration, 0.0, "a list has no length of its own");
    }
}
