//! Resolving a link to something the player can play.

use super::*;
use std::collections::HashMap;

/// Which source each link the app was shown came from, so that a video
/// opens, downloads and goes on with the source that found it even when
/// another enabled extension claims the same domain.
static SOURCE_OF: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
const SOURCES_KEPT: usize = 20_000;

fn remember_link(map: &mut HashMap<String, String>, url: &str, source: &str) {
    if !url.is_empty() && !source.is_empty() {
        map.insert(url.to_string(), source.to_string());
    }
}

/// Notes the source of every video, list and channel link in `items`.
pub(super) fn remember_sources(items: &[RemoteVideoItem]) {
    let Ok(mut guard) = SOURCE_OF.lock() else {
        return;
    };
    let map = guard.get_or_insert_with(HashMap::new);
    if map.len() + items.len() * 2 > SOURCES_KEPT {
        map.clear();
    }
    for it in items {
        remember_link(map, &it.webpage_url, &it.plugin_id);
        if let Some(channel) = &it.details.channel_url {
            remember_link(map, channel, &it.plugin_id);
        }
    }
}

/// Notes the source of each (link, source).
pub(super) fn remember_links(links: impl Iterator<Item = (String, String)>) {
    if let Ok(mut guard) = SOURCE_OF.lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        for (url, source) in links {
            remember_link(map, &url, &source);
        }
    }
}

fn remember_stream(info: &RemoteStreamInfo, opened: &str) {
    if let Ok(mut guard) = SOURCE_OF.lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        for url in [
            Some(opened),
            Some(info.webpage_url.as_str()),
            info.details.channel_url.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            remember_link(map, url, &info.plugin_id);
        }
    }
}

/// The source `url` came from: one the app was shown it by in this run, or
/// the one a video or list was saved with.
fn known_source(db: &DbState, url: &str) -> Option<String> {
    let remembered = SOURCE_OF
        .lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(url).cloned()));
    remembered.or_else(|| {
        let conn = db.0.lock().ok()?;
        conn.query_row(
            "SELECT source_id FROM media_meta WHERE uri=?1
             UNION ALL SELECT source_id FROM playlist_items WHERE uri=?1
             UNION ALL SELECT source_id FROM follows WHERE url=?1 LIMIT 1",
            rusqlite::params![url],
            |r| r.get::<_, String>(0),
        )
        .ok()
    })
}

/// The enabled source that handles `url`: the one it came from when that is
/// known and still enabled and claims it, otherwise the first one, by name,
/// that claims it.
pub(super) fn find_enabled_adapter(
    app: &AppHandle,
    db: &DbState,
    url: &str,
) -> Option<Box<dyn SourcePlugin>> {
    let mut usable: Vec<Box<dyn SourcePlugin>> = all_adapters(app)
        .into_iter()
        .filter(|a| {
            let info = a.info();
            get_plugin_enabled(db, &info.id, info.enabled) && a.matches_url(url)
        })
        .collect();
    let pick = pick_source(
        &usable.iter().map(|a| a.info().id).collect::<Vec<_>>(),
        known_source(db, url).as_deref(),
    )?;
    Some(usable.swap_remove(pick))
}

/// Of the sources that may handle a link (in name order), the one it came
/// from if it is among them, otherwise the first.
fn pick_source(candidates: &[String], came_from: Option<&str>) -> Option<usize> {
    if candidates.is_empty() {
        return None;
    }
    Some(
        came_from
            .and_then(|id| candidates.iter().position(|c| c == id))
            .unwrap_or(0),
    )
}

#[tauri::command]
pub async fn plugin_resolve(
    app: AppHandle,
    db: State<'_, DbState>,
    url: String,
) -> Result<RemoteStreamInfo, String> {
    let adapter = find_enabled_adapter(&app, &db, &url).ok_or_else(|| err!("link.noSource"))?;
    let info = adapter.info();
    let cookies = get_plugin_cookies(&db, &info);
    if info.needs_engine {
        ensure_engine(&app).await?;
    }
    let short_only = only_shorts(&info.media_types);
    let markers = ShortMarkers::of(&info);
    let own_hosts: Vec<String> = info.domains.iter().chain(&info.hosts).cloned().collect();
    // A JS source's failures are logged where its script is called.
    let log_as = uses_engine(&info).then(|| (info.id.clone(), url.clone()));

    tauri::async_runtime::spawn_blocking(move || {
        let policy = adapter.resolve_policy();
        let kind_of = |mut info: RemoteStreamInfo| {
            // Both links count: yt-dlp gives a Short's page as `watch?v=`, so
            // the link that was opened may be the only one marking it.
            let kind = |link: &str| {
                classify_media_kind(link, &info.title, info.duration, short_only, &markers)
            };
            // A kind the extension decided itself wins.
            info.media_kind = if matches!(info.media_kind.as_str(), "short" | "video") {
                info.media_kind.clone()
            } else if kind(&url) == "short" {
                "short".into()
            } else {
                kind(&info.webpage_url)
            };
            attach_stream_session(&mut info, &own_hosts);
            info
        };
        let mut ctx = PluginContext::new(&app, ytdlp_path(&app), cookies);
        let mut attempt = 1;
        loop {
            // Every other attempt adds the source's retry options, for sites
            // where one of two ways of reading them gives refused links.
            ctx.extra_args = if attempt % 2 == 0 {
                policy.retry_args.clone()
            } else {
                Vec::new()
            };
            let info = adapter.resolve(&ctx, &url)?;
            if policy.attempts <= 1 || !stream_is_forbidden(&info) {
                let info = kind_of(info);
                remember_stream(&info, &url);
                return Ok(info);
            }
            if attempt >= policy.attempts {
                return Err(err!("stream.forbidden"));
            }
            attempt += 1;
        }
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r)
    .inspect_err(|e| {
        if let Some((id, url)) = &log_as {
            super::logs::error(id, &format!("resolve {url}: {e}"));
        }
    })
}

/// Whether the site refuses the resolved links. Some sites refuse part of the
/// links yt-dlp returns, and resolving again usually gives a working one. Such
/// a link may still serve the first few MB and only answer 403 to a request
/// that reaches further, so a small range does not show it: the check asks for
/// the whole stream, as the player does, and closes the connection once the
/// status line is in. Network errors count as usable so an offline check never
/// blocks playback.
pub(super) fn stream_is_forbidden(info: &RemoteStreamInfo) -> bool {
    let probe = |u: &str, range: &str| {
        let mut req = crate::utils::http_client()
            .get(u)
            .header("Range", range)
            .timeout(Duration::from_secs(8));
        if let Some(ua) = &info.user_agent {
            req = req.header("User-Agent", ua.as_str());
        }
        if let Some(r) = &info.referer {
            req = req.header("Referer", r.as_str());
        }
        for (name, value) in &info.stream_headers {
            req = req.header(name.as_str(), value.as_str());
        }
        req.send().ok()
    };
    [Some(&info.stream_url), info.audio_url.as_ref()]
        .into_iter()
        .flatten()
        .filter(|u| crate::utils::is_web_link(u))
        .any(|u| {
            // Bounded ranges: some CDNs (Bilibili) refuse an open one outright.
            let Some(head) = probe(u, "bytes=0-1023") else {
                return false;
            };
            if head.status() == reqwest::StatusCode::FORBIDDEN {
                return true;
            }
            // Some refused YouTube links serve their first megabyte and then
            // nothing, so a later piece is checked too.
            let total = head
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit('/').next())
                .and_then(|t| t.trim().parse::<u64>().ok());
            match total {
                Some(t) if t > 4 * 1024 * 1024 => {
                    let at = t / 4 * 3;
                    probe(u, &format!("bytes={at}-{}", at + 1023))
                        .is_some_and(|r| r.status() == reqwest::StatusCode::FORBIDDEN)
                }
                _ => false,
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_goes_to_the_source_it_came_from() {
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let both = ids(&["a-tube", "b-tube"]);
        assert_eq!(pick_source(&both, Some("b-tube")), Some(1));
        assert_eq!(
            pick_source(&both, None),
            Some(0),
            "a pasted link: the first by name"
        );
        // Its source was turned off or no longer claims the link.
        assert_eq!(pick_source(&both, Some("gone")), Some(0));
        assert_eq!(pick_source(&[], Some("b-tube")), None);
    }

    #[test]
    fn a_saved_link_is_known_by_the_source_it_was_saved_with() {
        let conn = crate::db::init_db_at(std::path::Path::new(":memory:")).unwrap();
        conn.execute(
            "INSERT INTO playlist_items(playlist,link,uri,source_id,title,media_kind,added_at,place)
             VALUES('x','tube.test/saved','https://tube.test/saved','b-tube','t','video',1,1)",
            [],
        )
        .unwrap();
        let db = DbState(std::sync::Mutex::new(conn));
        let source = known_source(&db, "https://tube.test/saved");
        assert_eq!(source.as_deref(), Some("b-tube"));
    }

    #[test]
    fn the_sources_of_shown_links_are_remembered() {
        let mut item = RemoteVideoItem {
            id: "1".into(),
            plugin_id: "b-tube".into(),
            plugin_name: "B".into(),
            title: "t".into(),
            webpage_url: "https://tube.test/remember-me".into(),
            thumbnail: None,
            duration: 60.0,
            uploader: None,
            media_kind: "video".into(),
            tags: vec![],
            score: 0.0,
            collection_kind: None,
            item_count: None,
            episode: None,
            origin: None,
            details: Default::default(),
        };
        item.details.channel_url = Some("https://tube.test/@remember-me".into());
        remember_sources(&[item]);
        let map = SOURCE_OF.lock().unwrap();
        let map = map.as_ref().unwrap();
        assert_eq!(
            map.get("https://tube.test/remember-me").map(String::as_str),
            Some("b-tube")
        );
        assert_eq!(
            map.get("https://tube.test/@remember-me")
                .map(String::as_str),
            Some("b-tube")
        );
    }
}
