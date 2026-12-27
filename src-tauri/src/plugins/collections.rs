//! Channels, playlists and series: telling a link's kind, opening one and finding them.

use super::*;

/// Whether `url` is a series, playlist or channel page of this source, by
/// its extension's lists.
pub fn link_kind(info: &PluginInfo, url: &str) -> Option<CollectionKind> {
    let lower = url.to_lowercase();
    let has = |list: &[String]| list.iter().any(|p| lower.contains(&p.to_lowercase()));
    if has(&info.series_url_contains) {
        Some(CollectionKind::Series)
    } else if has(&info.playlist_url_contains) {
        Some(CollectionKind::Playlist)
    } else if has(&info.channel_url_contains) {
        Some(CollectionKind::Channel)
    } else {
        None
    }
}

/// Marks entries that are collections: those the source already said are, and
/// links its extension declares as series, playlist or channel pages.
pub fn mark_collections(info: &PluginInfo, items: &mut [RemoteVideoItem]) {
    for it in items.iter_mut() {
        let declared = it
            .collection_kind
            .as_deref()
            .and_then(CollectionKind::parse)
            .filter(|_| it.media_kind == "collection");
        if let Some(kind) = declared.or_else(|| link_kind(info, &it.webpage_url)) {
            it.media_kind = "collection".into();
            it.collection_kind = Some(kind.as_str().into());
            it.duration = 0.0;
        } else if it.media_kind == "collection" {
            it.collection_kind = Some(CollectionKind::Playlist.as_str().into());
        }
    }
}

/// "channel", "playlist" or "series" when `url` is such a page of an enabled source, so
/// the app opens it as a list; null otherwise.
// Off the UI thread: reads the sources' files.
#[tauri::command(async)]
pub fn plugin_link_kind(app: AppHandle, db: State<'_, DbState>, url: String) -> Option<String> {
    let adapter = find_enabled_adapter(&app, &db, &url)?;
    let info = adapter.info();
    if !info.capabilities.collections {
        return None;
    }
    link_kind(&info, &url).map(|k| k.as_str().to_string())
}

/// The furthest a list is read.
const MAX_OFFSET: u32 = 5000;

/// Whether a list goes on after the page of `limit` entries at `offset`: that
/// page was full, before any entry was left out of it, or the source counts
/// more. One entry short is still full, as a source may leave out one itself.
fn more_after(listed: usize, item_count: Option<u32>, limit: u32, offset: u32) -> bool {
    let next = offset + limit;
    next <= MAX_OFFSET
        && (listed + 1 >= limit.max(2) as usize || item_count.is_some_and(|n| n > next))
}

/// A page of a list of `adapter`'s. A channel's videos are by that channel,
/// which its own page rarely says of each.
pub(super) fn list_collection(
    adapter: &dyn SourcePlugin,
    ctx: &PluginContext<'_>,
    url: &str,
    kind: CollectionKind,
    limit: u32,
    offset: u32,
) -> Result<RemoteCollection, String> {
    let mut c = adapter.collection(ctx, url, kind, limit, offset)?;
    if kind == CollectionKind::Channel {
        let link = c.channel_url.as_deref().unwrap_or(url);
        by_channel(&mut c.items, c.title.trim(), link);
    }
    Ok(c)
}

fn by_channel(items: &mut [RemoteVideoItem], name: &str, url: &str) {
    for it in items {
        if it.uploader.is_none() && !name.is_empty() {
            it.uploader = Some(name.to_string());
        }
        // One the channel shows of somebody else keeps no link to it.
        if it.details.channel_url.is_none() && it.uploader.as_deref() == Some(name) {
            it.details.channel_url = Some(url.to_string());
        }
    }
}

/// One page of a channel's or playlist's videos. `kind` is "channel" when the
/// link came from a video's channel; otherwise it is read from the link.
#[tauri::command]
pub async fn plugin_collection(
    app: AppHandle,
    db: State<'_, DbState>,
    url: String,
    kind: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<RemoteCollection, String> {
    let adapter = find_enabled_adapter(&app, &db, &url).ok_or_else(|| err!("link.noSource"))?;
    let info = adapter.info();
    if !info.capabilities.collections {
        return Err(err!("collections.unsupported", source = info.name));
    }
    let kind = kind
        .as_deref()
        .and_then(CollectionKind::parse)
        .or_else(|| link_kind(&info, &url))
        .unwrap_or(CollectionKind::Playlist);
    if uses_engine(&info) {
        ensure_engine(&app).await?;
    }
    let cookies = get_plugin_cookies(&db, &info);
    let limit = limit.unwrap_or(24).clamp(1, 60);
    let offset = offset.unwrap_or(0).min(MAX_OFFSET);
    tauri::async_runtime::spawn_blocking(move || {
        let ctx = PluginContext::new(&app, ytdlp_path(&app), cookies);
        let mut c = list_collection(adapter.as_ref(), &ctx, &url, kind, limit, offset)?;
        c.has_more = more_after(c.listed, c.item_count, limit, offset);
        c.items = without_page(&url, std::mem::take(&mut c.items));
        c.items.truncate(limit as usize);
        mark_collections(&info, &mut c.items);
        c.description = c
            .description
            .map(|d| d.chars().take(details::SNIPPET_CHARS).collect());
        c.thumbnail = c.thumbnail.filter(|t| crate::utils::is_web_link(t));
        c.plugin_id = info.id.clone();
        c.plugin_name = info.name.clone();
        c.kind = kind.as_str().into();
        c.url = url.clone();
        c.title = c.title.chars().take(200).collect();
        remember_sources(&c.items);
        Ok(c)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Channels, playlists and series from every enabled source that can find
/// them: `query`'s, or for the Home of `seed` when `query` is empty. There a
/// source with recommendations of its own is searched for what those are
/// about, any other for the feed's topics.
#[tauri::command]
pub async fn plugin_search_collections(
    app: AppHandle,
    db: State<'_, DbState>,
    query: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
    seed: Option<u32>,
    source: Option<String>,
) -> Result<Vec<RemoteVideoItem>, String> {
    let items = collections_found(app, db, query, limit, offset, seed, source).await?;
    remember_sources(&items);
    Ok(items)
}

/// How long the shelf waits for a source's first own feed before it goes by the
/// app's topics instead.
const FEED_PATIENCE: std::time::Duration = std::time::Duration::from_secs(25);

async fn collections_found(
    app: AppHandle,
    db: State<'_, DbState>,
    query: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
    seed: Option<u32>,
    source: Option<String>,
) -> Result<Vec<RemoteVideoItem>, String> {
    let count = limit.unwrap_or(12).clamp(1, 30);
    let offset = offset.unwrap_or(0).min(400);
    let seed = seed.unwrap_or(0);
    let asked = query
        .map(|q| q.trim().to_string())
        .filter(|q| !q.is_empty());
    let queries: Vec<String> = match &asked {
        Some(q) => vec![q.clone()],
        None => build_seed_queries(&db, offset / RECS_PAGE_STEP, seed)
            .into_iter()
            .map(|q| q.text)
            .filter(|q| !q.trim().is_empty())
            .collect(),
    };
    if queries.is_empty() {
        return Ok(Vec::new());
    }
    let mut sources = enabled_sources(&app, &db, |c| c.collection_search);
    if let Some(id) = source {
        sources.retain(|a| a.adapter.info().id == id);
    }
    if sources.is_empty() {
        return Ok(Vec::new());
    }
    if sources.iter().any(|a| a.needs_engine) {
        ensure_engine(&app).await?;
    }
    let hidden =
        db.0.lock()
            .map(|conn| hidden::Hidden::read(&conn, hidden::LinkKeys::default()))
            .unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let bin = ytdlp_path(&app);
        let queries: Vec<Vec<String>> = std::thread::scope(|s| {
            let handles: Vec<_> = sources
                .iter()
                .map(|src| {
                    let (queries, hidden, asked) = (&queries, &hidden, &asked);
                    s.spawn(move || {
                        let info = src.adapter.info();
                        if asked.is_none() && own_feed_ready(&info, &src.cookies) {
                            let feed = feed_start(&info.id, FEED_PATIENCE);
                            let topics = feed_topics(&feed, hidden, seed);
                            if !topics.is_empty() {
                                return topics;
                            }
                        }
                        queries.clone()
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_default())
                .collect()
        });
        let results: Vec<Vec<RemoteVideoItem>> = std::thread::scope(|s| {
            let mut handles = Vec::new();
            for (src, queries) in sources.iter().zip(&queries) {
                let per = (count / queries.len().max(1) as u32).max(3);
                for q in queries {
                    let ctx = PluginContext::new(&app, bin.clone(), src.cookies.clone());
                    let adapter = &src.adapter;
                    let own_idea = asked.is_none();
                    handles.push(s.spawn(move || {
                        let info = adapter.info();
                        let search = |ctx: &PluginContext<'_>| {
                            adapter.search_collections(ctx, q, per, offset)
                        };
                        let mut items = if own_idea {
                            search_apart(&ctx, search)
                        } else {
                            search(&ctx)
                        }
                        .unwrap_or_default();
                        for it in items.iter_mut() {
                            it.plugin_id = info.id.clone();
                            it.plugin_name = info.name.clone();
                            if it.media_kind != "collection" {
                                it.media_kind = "collection".into();
                            }
                        }
                        mark_collections(&info, &mut items);
                        items
                    }));
                }
            }
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_default())
                .collect()
        });
        let buckets: Vec<Vec<RemoteVideoItem>> =
            results.into_iter().filter(|b| !b.is_empty()).collect();
        let mut seen = std::collections::HashSet::new();
        Ok(interleave_buckets(buckets, count as usize * 2)
            .into_iter()
            .filter(|i| seen.insert(i.webpage_url.clone()))
            .take(count as usize)
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channels_videos_are_known_as_its_own() {
        let by = |name: Option<&str>| RemoteVideoItem {
            uploader: name.map(String::from),
            ..Default::default()
        };
        let mut items = [by(None), by(Some("Me")), by(Some("Somebody else"))];
        by_channel(&mut items, "Me", "https://a.test/me");
        let links = items.each_ref().map(|i| i.details.channel_url.as_deref());
        assert_eq!(
            links,
            [Some("https://a.test/me"), Some("https://a.test/me"), None]
        );
        assert_eq!(items[0].uploader.as_deref(), Some("Me"));
    }

    #[test]
    fn a_list_goes_on_after_a_page_with_entries_left_out() {
        assert!(more_after(24, None, 24, 0));
        assert!(more_after(23, None, 24, 0));
        assert!(!more_after(10, None, 24, 48), "the last page");
        assert!(more_after(20, Some(200), 24, 0), "the source counts more");
        assert!(!more_after(20, Some(200), 24, 192));
        assert!(!more_after(0, None, 1, 0));
        assert!(!more_after(24, None, 24, MAX_OFFSET), "read no further");
    }
}
