//! Resolving a link to something the player can play.

use super::*;

pub(super) fn find_enabled_adapter(
    app: &AppHandle,
    db: &DbState,
    url: &str,
) -> Option<Box<dyn SourcePlugin>> {
    all_adapters(app).into_iter().find(|a| {
        let info = a.info();
        get_plugin_enabled(db, &info.id, info.enabled) && a.matches_url(url)
    })
}

#[tauri::command]
pub async fn plugin_resolve(
    app: AppHandle,
    db: State<'_, DbState>,
    url: String,
) -> Result<RemoteStreamInfo, String> {
    let adapter = find_enabled_adapter(&app, &db, &url).ok_or_else(|| err!("link.noSource"))?;
    let info = adapter.info();
    let cookies = get_plugin_cookies_browser(&db, &info.id);
    if info.needs_engine {
        ensure_engine(&app).await?;
    }
    let short_only = !info.media_types.is_empty() && info.media_types.iter().all(|m| m == "short");
    let markers = ShortMarkers::of(&info);
    let own_hosts: Vec<String> = info.domains.iter().chain(&info.hosts).cloned().collect();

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
        let mut ctx = PluginContext {
            app: &app,
            ytdlp_bin: ytdlp_path(&app),
            cookies_browser: cookies,
            extra_args: Vec::new(),
            want: WantKind::Any,
            locale: current_locale(),
        };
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
                return Ok(kind_of(info));
            }
            if attempt >= policy.attempts {
                return Err(err!("stream.forbidden"));
            }
            attempt += 1;
        }
    })
    .await
    .map_err(|e| e.to_string())?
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
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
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
