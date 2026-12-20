//! Search, the recommended feed and related videos, gathered from every source turned on.

use super::*;

/// An enabled online source and what the search and recommendation commands
/// need to know about it.
pub(super) struct EnabledSource {
    pub(super) adapter: Box<dyn SourcePlugin>,
    pub(super) cookies: String,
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
                cookies: get_plugin_cookies_browser(db, &info.id),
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
) -> Result<Vec<RemoteVideoItem>, String> {
    let q = query.trim().to_string();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let count = limit.unwrap_or(18).clamp(1, 30);
    let start_offset = offset.unwrap_or(0).min(400);
    let enabled_adapters = enabled_sources(&app, &db, |c| c.search);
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
                let ctx = PluginContext {
                    app: &app,
                    ytdlp_bin: bin.clone(),
                    cookies_browser: src.cookies.clone(),
                    extra_args: Vec::new(),
                    want: WantKind::Any,
                    locale: current_locale(),
                };
                handles.push(s.spawn(move || adapter.search(&ctx, q_ref, count, start_offset)));
                if shorts {
                    let sctx = PluginContext {
                        app: &app,
                        ytdlp_bin: bin.clone(),
                        cookies_browser: src.cookies.clone(),
                        extra_args: Vec::new(),
                        want: WantKind::Short,
                        locale: current_locale(),
                    };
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
        Ok(interleave_buckets(buckets, (count as usize + 12) * 2))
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

/// Whether a source's own recommendations can be had: it has some, and they
/// need no sign-in or the user signed in (browser cookies are set for it).
pub(super) fn own_feed_ready(caps: &PluginCapabilities, cookies: &str) -> bool {
    caps.feed && (!caps.feed_login || !cookies.trim().is_empty())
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

/// The recommended feed, in two tiers, for each source:
/// 1. its own recommendations, when it has some and what they need is there
///    (the user signed in, for a source whose feed needs it);
/// 2. otherwise, or when they run out, what the app hands it from the
///    history (`RecRequest`): topics to search, an explore topic, and the
///    videos it played that the user really watched, to list more like.
///
/// What the page shows is counted, and what of it the user opens lifts what
/// found it next time (see `bandit`). Videos the user hid or watched are
/// left out throughout.
#[tauri::command]
pub async fn plugin_recommendations(
    app: AppHandle,
    db: State<'_, DbState>,
    limit: Option<u32>,
    kind: Option<String>,
    offset: Option<u32>,
    seed: Option<u32>,
) -> Result<Vec<RemoteVideoItem>, String> {
    let count = limit.unwrap_or(16).clamp(2, 30);
    let start_offset = offset.unwrap_or(0).min(1000);
    let target_kind = kind.unwrap_or_else(|| "all".into());
    // The seed picks which topics and result pages a feed starts from, so a
    // refresh with a new seed brings different videos, while loading more with
    // the same seed carries on from the same mix.
    let seed = seed.unwrap_or(0);
    let page_idx = start_offset / RECS_PAGE_STEP + seed % 997;
    let mut enabled_adapters = enabled_sources(&app, &db, |c| c.recommend || c.feed);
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
    let (watched, hidden, arms) =
        db.0.lock()
            .map(|conn| {
                (
                    watched_videos(&conn, now),
                    Hidden::read(&conn, keys),
                    bandit::Arms::read(&conn, now),
                )
            })
            .unwrap_or_default();
    let mut draws = bandit::Draws::new(arms, page_random(seed ^ DRAW_SEED, page_idx as usize));
    let queries = pick_page_queries(
        &history_topics(&watched, &hidden),
        &explore_topics(&current_locale()),
        page_idx,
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
            let feed = own_feed_ready(caps, &src.cookies)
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
        let buckets: Vec<Vec<RemoteVideoItem>> = std::thread::scope(|s| {
            let handles: Vec<_> = asks
                .iter()
                .map(|(i, want, feed, req)| {
                    let src = &enabled_adapters[*i];
                    let id = &infos[*i].id;
                    let bin = bin.clone();
                    let app = &app;
                    s.spawn(move || {
                        let ctx = PluginContext {
                            app,
                            ytdlp_bin: bin,
                            cookies_browser: src.cookies.clone(),
                            extra_args: Vec::new(),
                            want: *want,
                            locale: current_locale(),
                        };
                        let mut items = Vec::new();
                        if let Some(cursor) = feed {
                            let page = src
                                .adapter
                                .feed(&ctx, req.limit, cursor.as_deref())
                                .unwrap_or_default();
                            if let Some(next) = page.cursor {
                                keep_feed_cursor(
                                    (
                                        seed,
                                        id.clone(),
                                        want.as_str().to_string(),
                                        start_offset + RECS_PAGE_STEP,
                                    ),
                                    next,
                                );
                            }
                            items = tagged(page.items, RecOrigin::Feed);
                        }
                        // No feed of its own, or not now: the app's picks.
                        if items.is_empty() && (!req.queries.is_empty() || !req.follow.is_empty()) {
                            items = src.adapter.recommend(&ctx, req).unwrap_or_default();
                        }
                        // What was asked apart for Shorts brings only Shorts:
                        // a long video it finds is not what this source's own
                        // feed chose for the rest of the page.
                        if *want == WantKind::Short {
                            items.retain(|it| it.media_kind == "short");
                        }
                        items
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok())
                .filter(|items| !items.is_empty())
                .collect()
        });
        let fresh: Vec<RemoteVideoItem> = interleave_buckets(buckets, (count as usize + 24) * 3)
            .into_iter()
            .filter(|item| !hidden.leaves_out(item))
            .collect();
        let merged = diversify_items(fresh, 2);
        let filtered: Vec<RemoteVideoItem> = match target_kind.as_str() {
            "short" => merged
                .into_iter()
                .filter(|x| x.media_kind == "short")
                .take(count as usize)
                .collect(),
            "video" => merged
                .into_iter()
                .filter(|x| x.media_kind != "short")
                .take(count as usize)
                .collect(),
            _ => {
                // A block of about three rows of videos and a full Shorts shelf.
                let mut vids = Vec::with_capacity(count as usize);
                let mut shorts = Vec::with_capacity(14);
                for item in merged {
                    if item.media_kind == "short" {
                        if shorts.len() < 14 {
                            shorts.push(item);
                        }
                    } else if vids.len() < count as usize {
                        vids.push(item);
                    }
                }
                vids.extend(shorts);
                vids
            }
        };
        filtered
    })
    .await
    .map_err(|e| e.to_string())?;

    let shown: Vec<(String, Vec<String>)> = picked
        .iter()
        .map(|it| (it.webpage_url.clone(), bandit::arms_of(it)))
        .collect();
    if let Ok(conn) = db.0.lock() {
        bandit::record_shown(&conn, &shown, now);
    }
    Ok(picked)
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
                let found = plugin
                    .search(ctx, &q.text, per_query, q.offset)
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

pub(super) fn diversify_items(
    items: Vec<RemoteVideoItem>,
    max_per_uploader: usize,
) -> Vec<RemoteVideoItem> {
    let mut out = Vec::with_capacity(items.len());
    let mut uploader_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut kept: Vec<titles::TitleKey> = Vec::new();

    for item in items {
        let title = titles::TitleKey::new(&item.title);
        if kept.iter().any(|k| k.same_video(&title)) {
            continue;
        }
        if let Some(ref up) = item.uploader {
            let key = up.trim().to_lowercase();
            if !key.is_empty() {
                let c = uploader_counts.entry(key).or_insert(0);
                if *c >= max_per_uploader {
                    continue;
                }
                *c += 1;
            }
        }
        kept.push(title);
        out.push(item);
    }
    out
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
    Ok(plugin
        .search(ctx, &q, limit.saturating_add(2), 0)?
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
    let cookies = get_plugin_cookies_browser(&db, &info.id);
    let limit = limit.unwrap_or(12).clamp(1, 30);
    let title = title.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let ctx = PluginContext {
            app: &app,
            ytdlp_bin: ytdlp_path(&app),
            cookies_browser: cookies,
            extra_args: Vec::new(),
            want: WantKind::Any,
            locale: current_locale(),
        };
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
    }

    #[test]
    fn diversify_items_caps_uploaders_and_dedupes_similar_titles() {
        let mk = |id: &str, title: &str, uploader: &str| RemoteVideoItem {
            id: id.into(),
            plugin_id: "youtube".into(),
            plugin_name: "YouTube".into(),
            title: title.into(),
            webpage_url: format!("https://youtube.com/watch?v={id}"),
            thumbnail: None,
            duration: 120.0,
            uploader: Some(uploader.into()),
            media_kind: "video".into(),
            tags: vec![],
            score: 1.0,
            collection_kind: None,
            item_count: None,
            episode: None,
            origin: None,
            details: Default::default(),
        };
        let input = vec![
            mk("1", "Red Bull x Music Festival 2026 Part 1", "Channel A"),
            mk("2", "Red Bull x Music Festival 2026 Part 2", "Channel B"),
            mk("3", "Acoustic Guitar Session Live", "Channel A"),
            mk("4", "Another Unique Video From A", "Channel A"), // exceeds max_per_uploader=2
            mk("5", "Space Science Documentary 4K", "Channel C"),
        ];
        let out = diversify_items(input, 2);
        let ids: Vec<&str> = out.iter().map(|x| x.id.as_str()).collect();
        // "Part 2" is another video; Channel A already has two.
        assert_eq!(ids, vec!["1", "2", "3", "5"]);
        let again = diversify_items(
            vec![
                mk("6", "Space Science Documentary (Official)", "Channel D"),
                mk("7", "SPACE SCIENCE DOCUMENTARY 4K [HD]", "Channel E"),
            ],
            2,
        );
        assert_eq!(again.len(), 1, "a re-upload is the same video");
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
