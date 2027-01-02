use super::engine_cmd;
use super::registry::{fill_id_template, ChannelRule, YtdlpOptions};
use super::{
    classify_media_kind, details, PluginCapabilities, PluginContext, PluginInfo, RemoteVideoItem,
    ShortMarkers, SourcePlugin,
};
use crate::utils::{is_web_link, run_output_with_timeout};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// Settings key for the most yt-dlp searches that may run at once.
/// Empty or "0" means no limit.
pub const SEARCH_LIMIT_KEY: &str = "ytdlp_max_parallel";
/// The lowest limit Settings offers: one page of recommendations needs
/// several searches, and below this it takes too long to load.
const MIN_SEARCH_LIMIT: usize = 2;

/// Each search is its own yt-dlp process (100-150 MB), and one page of
/// recommendations starts one per seed query, so while loading more the app
/// can briefly hold 300+ MB in them. Limiting it lowers that peak, but pages
/// load more slowly (about 3 s with no limit, 8-10 s with 2, measured).
static SEARCH_LIMIT: AtomicUsize = AtomicUsize::new(0);
static RUNNING: Mutex<usize> = Mutex::new(0);
static FREED: Condvar = Condvar::new();

/// Parses the stored setting: 0 for no limit, otherwise at least the minimum.
pub fn parse_search_limit(value: &str) -> usize {
    match value.trim().parse::<usize>() {
        Ok(0) | Err(_) => 0,
        Ok(n) => n.max(MIN_SEARCH_LIMIT),
    }
}

pub fn set_search_limit(value: &str) {
    SEARCH_LIMIT.store(parse_search_limit(value), Ordering::SeqCst);
    // Searches waiting under a lower limit may start now.
    FREED.notify_all();
}

/// Holds one search slot until dropped.
struct SearchSlot;

impl SearchSlot {
    fn acquire() -> Self {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let limit = SEARCH_LIMIT.load(Ordering::SeqCst);
            if limit == 0 || *running < limit {
                break;
            }
            running = FREED.wait(running).unwrap_or_else(|e| e.into_inner());
        }
        *running += 1;
        SearchSlot
    }
}

impl Drop for SearchSlot {
    fn drop(&mut self) {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        *running = running.saturating_sub(1);
        FREED.notify_one();
    }
}

/// The source a list is made for, and how its extension reads one.
pub struct ListSource<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub opts: &'a YtdlpOptions,
    pub channel_rules: &'a [ChannelRule],
    pub markers: ShortMarkers,
    /// Read a page as one, for what it says of itself besides its entries.
    pub whole: bool,
}

/// Whether a source's `locale_extractor_args` value made a listing fail
/// while the same listing without it worked (an unknown language, say);
/// `remember` records that it did, for the rest of the session.
fn refused_locale_args(plugin_id: &str, args: &str, remember: bool) -> bool {
    static REFUSED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    let Ok(mut refused) = REFUSED.lock() else {
        return false;
    };
    let known = refused.iter().any(|(p, a)| p == plugin_id && a == args);
    if remember && !known {
        refused.push((plugin_id.to_string(), args.to_string()));
    }
    known
}

/// The errors yt-dlp printed, without its warnings; all of it if none is
/// marked as one.
fn errors_in(stderr: &str) -> String {
    let errors: Vec<&str> = stderr
        .lines()
        .filter(|l| l.trim_start().starts_with("ERROR"))
        .collect();
    if errors.is_empty() {
        stderr.trim().to_string()
    } else {
        errors.join("\n")
    }
}

/// A page's name as yt-dlp gives it, which for a hashtag's is as in its link.
fn page_name(raw: &str) -> String {
    percent_encoding::percent_decode_str(raw)
        .decode_utf8_lossy()
        .into_owned()
}

/// The entries in what yt-dlp printed, a line each or inside the page they are
/// of, and that page (null for a line each).
fn entries_in(printed: &str) -> (Vec<Value>, Value) {
    let mut entries = Vec::new();
    let mut page = Value::Null;
    for line in printed.lines() {
        let Ok(mut v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(Value::Array(inside)) = v.get_mut("entries").map(Value::take) else {
            if v.is_object() {
                entries.push(v);
            }
            continue;
        };
        for mut entry in inside.into_iter().filter(Value::is_object) {
            // As on a line of its own.
            entry["playlist_title"] = v["title"].clone();
            entry["playlist_channel"] = v["channel"].clone();
            entries.push(entry);
        }
        page = v;
    }
    (entries, page)
}

/// The link of an entry's page. In one yt-dlp has already opened (a link that
/// leads straight to a video), `url` is its stream, which stops working.
fn entry_link(entry: &Value) -> Option<&str> {
    let mut links = [&entry["url"], &entry["webpage_url"]];
    if entry["formats"].is_array() {
        links.reverse();
    }
    links
        .into_iter()
        .filter_map(|u| u.as_str())
        .find(|u| is_web_link(u))
}

/// The picture of a page: a square one, as a channel's own is, before a
/// banner or a video's.
fn page_picture(page: &Value) -> Option<String> {
    let pictures = page["thumbnails"].as_array()?;
    let square = |t: &&Value| t["width"].is_u64() && t["width"] == t["height"];
    pictures
        .iter()
        .find(square)
        .or(pictures.last())
        .and_then(|t| t["url"].as_str())
        .map(String::from)
}

/// What yt-dlp listed.
pub struct Listing {
    pub items: Vec<RemoteVideoItem>,
    /// The page's name (a playlist's or channel's title), when it has one.
    pub title: Option<String>,
    /// The channel the page belongs to, when it tells.
    pub channel: Option<String>,
    /// The link of the channel it is of or by, what it says of itself and its
    /// picture; only from a `whole` page.
    pub channel_url: Option<String>,
    pub description: Option<String>,
    pub picture: Option<String>,
    /// How many entries it had, those left out of `items` too.
    pub listed: usize,
}

/// Lists what yt-dlp reads in `targets` (searches like `ytsearch20:cats`, or
/// page links) one after another in a single yt-dlp, `limit` from each:
/// starting it takes seconds on some computers, each page about one. The name
/// it gives is the first page's. `short_only`: every result is a Short (a
/// Shorts-only source or page).
pub fn ytdlp_list(
    ctx: &PluginContext<'_>,
    source: &ListSource<'_>,
    targets: &[&str],
    limit: u32,
    offset: u32,
    short_only: bool,
) -> Result<Listing, String> {
    let ListSource {
        id: plugin_id,
        name: plugin_name,
        opts,
        channel_rules,
        markers,
        whole,
    } = source;
    let start = offset.saturating_add(1);
    let end = offset.saturating_add(limit);
    let run = |locale_args: Option<&str>| {
        let (mut cmd, _temp) = engine_cmd(&ctx.ytdlp_bin);
        cmd.args([
            if *whole {
                "--dump-single-json"
            } else {
                "--dump-json"
            },
            "--flat-playlist",
            "--ignore-errors",
            // A list only names its videos: one that gives no stream now (with
            // some accounts none do) still belongs in it.
            "--ignore-no-formats-error",
            "--playlist-start",
            &start.to_string(),
            "--playlist-end",
            &end.to_string(),
        ]);
        // With an account they may say why a list comes back empty.
        if !ctx.cookies.any() {
            cmd.arg("--no-warnings");
        }
        let _cookies = ctx.cookies.apply(ctx.app, &mut cmd);
        for args in [locale_args, opts.list_extractor_args.as_deref()]
            .into_iter()
            .flatten()
        {
            cmd.args(["--extractor-args", args]);
        }
        // Options go before this: everything after it is read as a link.
        cmd.arg("--").args(targets);
        // Waits before the process starts, so the wait does not use up its timeout.
        let _slot = SearchSlot::acquire();
        run_output_with_timeout(cmd, Duration::from_secs(20))
            .map_err(|e| err!("search.failed", source = plugin_name, e = e))
    };
    let failed = |o: &std::process::Output| !o.status.success() && o.stdout.is_empty();

    let locale_args = opts
        .locale_extractor_args(&ctx.locale)
        .filter(|a| !refused_locale_args(plugin_id, a, false));
    let mut out = run(locale_args.as_deref())?;
    if let Some(args) = locale_args.filter(|_| failed(&out)) {
        // The site may not know the user's language (yt-dlp then fails the
        // whole listing): list without it, and from now on when it fails again.
        let plain = run(None)?;
        if !failed(&plain) {
            refused_locale_args(plugin_id, &args, true);
        }
        out = plain;
    }

    if failed(&out)
        && ctx
            .cookies
            .failed_to_read(&String::from_utf8_lossy(&out.stderr))
    {
        out = run(None)?;
    }
    if failed(&out) {
        let err = errors_in(&String::from_utf8_lossy(&out.stderr));
        super::logs::error(plugin_id, &format!("yt-dlp {}: {err}", targets.join(" ")));
        return Err(if err.is_empty() {
            err!("search.failedEngine", source = plugin_name)
        } else {
            err.chars().take(240).collect()
        });
    }

    let mut results = Vec::new();
    let mut page_title: Option<String> = None;
    let mut page_channel: Option<String> = None;
    let mut listed = 0;
    let (entries, page) = entries_in(&String::from_utf8_lossy(&out.stdout));
    for (idx, v) in entries.into_iter().enumerate() {
        listed += 1;
        if page_channel.is_none() {
            page_channel = v["playlist_channel"].as_str().map(String::from);
        }
        if page_title.is_none() {
            page_title = v["playlist_title"]
                .as_str()
                .or_else(|| v["playlist"].as_str())
                .filter(|t| !t.trim().is_empty())
                .map(page_name);
        }
        let id = v["id"].as_str().unwrap_or_default().to_string();
        let uploader = v["uploader"]
            .as_str()
            .or_else(|| v["channel"].as_str())
            .map(String::from);
        // Pages like a hashtag's Shorts list give no title; the playlist's
        // name (e.g. "lofi - Shorts") stands in until the video is played.
        let raw_title = v["title"]
            .as_str()
            .filter(|t| !t.trim().is_empty())
            .map(String::from)
            .or_else(|| {
                v["playlist_title"]
                    .as_str()
                    .filter(|t| !t.trim().is_empty())
                    .map(page_name)
            })
            .unwrap_or_else(|| "Video".into());
        let title = details::clean_title(&raw_title, uploader.as_deref());
        let Some(webpage_url) = entry_link(&v).map(String::from).or_else(|| {
            opts.watch_url_template
                .as_deref()
                .and_then(|t| fill_id_template(t, &id))
        }) else {
            continue;
        };
        let ie_key = v["ie_key"].as_str().unwrap_or("");
        let lower_url = webpage_url.to_lowercase();
        if opts
            .skip_extractors
            .iter()
            .any(|e| e.eq_ignore_ascii_case(ie_key))
            || opts
                .skip_url_contains
                .iter()
                .any(|p| lower_url.contains(&p.to_lowercase()))
        {
            continue;
        }
        let thumbnail = v["thumbnail"]
            .as_str()
            .map(String::from)
            .or_else(|| {
                v["thumbnails"]
                    .as_array()
                    .and_then(|arr| arr.last())
                    .and_then(|t| t["url"].as_str())
                    .map(String::from)
            })
            .or_else(|| {
                opts.thumbnail_template
                    .as_deref()
                    .and_then(|t| fill_id_template(t, &id))
            });
        let duration = v["duration"].as_f64().unwrap_or(0.0);

        let media_kind = classify_media_kind(&webpage_url, &title, duration, short_only, markers);
        results.push(RemoteVideoItem {
            id,
            plugin_id: plugin_id.to_string(),
            plugin_name: plugin_name.to_string(),
            title,
            webpage_url,
            thumbnail,
            duration,
            uploader,
            media_kind,
            tags: vec![plugin_id.to_string()],
            score: 1.0 - (idx as f32 * 0.01),
            collection_kind: None,
            item_count: v["playlist_count"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok()),
            episode: v["episode_number"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok()),
            origin: None,
            details: details::from_ytdlp(&v, details::SNIPPET_CHARS, channel_rules),
        });
    }
    if listed == 0 && offset == 0 && ctx.cookies.any() {
        // A site that no longer takes the sign-in often just lists nothing.
        let said = String::from_utf8_lossy(&out.stderr);
        super::logs::error(
            plugin_id,
            &format!(
                "yt-dlp {}: nothing listed for the account. {}",
                targets.join(" "),
                said.trim()
            ),
        );
    }
    Ok(Listing {
        items: results,
        title: page_title,
        channel: page_channel,
        channel_url: details::from_ytdlp(&page, 0, channel_rules).channel_url,
        description: page["description"]
            .as_str()
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty()),
        picture: page_picture(&page),
        listed,
    })
}

pub struct LocalPlugin;

impl SourcePlugin for LocalPlugin {
    fn info(&self) -> PluginInfo {
        PluginInfo {
            schema_version: 1,
            settings: Vec::new(),
            min_app_version: "0.1.0".into(),
            id: "local".into(),
            name: "Thư viện trong máy (Local)".into(),
            version: "1.0.0".into(),
            author: "AnnnTube".into(),
            license: "GPL-3.0".into(),
            homepage: None,
            kind: "source".into(),
            description:
                "Nguồn video gốc trên máy: quét thư mục, nhập kèm mô tả/tags, phụ đề rời và nén AV1"
                    .into(),
            description_i18n: Default::default(),
            tags: vec!["local".into(), "av1".into(), "subtitles".into()],
            media_types: vec!["video".into(), "short".into(), "audio".into()],
            color_scheme: None,
            domains: vec![],
            login_url: None,
            login_cookie: None,
            icon_svg: None,
            readme: None,
            changelog: None,
            theme_vars: None,
            decor: None,
            subtitle_style: None,
            locale_code: None,
            locale_name: None,
            locale_dict: None,
            enabled: true,
            runtime: "builtin".into(),
            needs_engine: false,
            permissions: vec![],
            hosts: vec![],
            card_thumbnail_rules: vec![],
            short_search_suffix: None,
            short_url_contains: vec![],
            short_title_contains: vec![],
            channel_url_contains: vec![],
            playlist_url_contains: vec![],
            series_url_contains: vec![],
            short_max_seconds: None,
            canonical_url_rules: vec![],
            capabilities: PluginCapabilities {
                search: true,
                recommend: true,
                resolve: true,
                download: false,
                shorts: false,
                related: false,
                collections: false,
                collection_search: false,
                feed: false,
                feed_login: false,
                own_related: false,
                suggest: false,
            },
        }
    }

    fn matches_url(&self, url: &str) -> bool {
        let lower = url.trim().to_lowercase();
        !is_web_link(&lower)
    }
}

pub fn builtin_adapters() -> Vec<Box<dyn SourcePlugin>> {
    vec![Box::new(LocalPlugin)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_is_told_without_the_warnings_before_it() {
        let said = "WARNING: old\nERROR: no\n";
        assert_eq!(errors_in(said), "ERROR: no");
        assert_eq!(errors_in(" odd \n"), "odd");
    }

    #[test]
    fn entries_are_read_from_lines_or_from_the_page_they_are_in() {
        let (lines, page) = entries_in("{\"id\":\"a\"}\nnot json\nnull\n{\"id\":\"b\"}\n");
        assert_eq!((lines.len(), page), (2, Value::Null));

        let whole = serde_json::json!({
            "title": "Me - Videos", "channel": "Me", "description": "About",
            "entries": [{ "id": "a" }, null, { "id": "b" }],
            "thumbnails": [
                { "url": "https://a.test/banner", "width": 1060, "height": 175 },
                { "url": "https://a.test/me", "width": 900, "height": 900 },
                { "url": "https://a.test/full" },
            ],
        });
        let (entries, page) = entries_in(&whole.to_string());
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1]["playlist_title"], "Me - Videos");
        assert_eq!(entries[1]["playlist_channel"], "Me");
        assert_eq!(page["description"], "About");
        assert_eq!(page_picture(&page).as_deref(), Some("https://a.test/me"));
        assert_eq!(page_picture(&Value::Null), None);
    }

    #[test]
    fn an_opened_entry_keeps_its_page_not_its_stream() {
        let mut entry = serde_json::json!({ "url": "https://a.test/v/1", "webpage_url": "https://a.test/list" });
        assert_eq!(entry_link(&entry), Some("https://a.test/v/1"));
        entry = serde_json::json!({ "url": "https://cdn.test/x.m3u8", "webpage_url": "https://a.test/v/1", "formats": [] });
        assert_eq!(entry_link(&entry), Some("https://a.test/v/1"));
        assert_eq!(entry_link(&serde_json::json!({ "url": "abc" })), None);
    }

    #[test]
    fn search_limit_setting_is_parsed() {
        assert_eq!(parse_search_limit(""), 0);
        assert_eq!(parse_search_limit("0"), 0);
        assert_eq!(parse_search_limit("abc"), 0);
        assert_eq!(parse_search_limit("1"), MIN_SEARCH_LIMIT);
        assert_eq!(parse_search_limit(" 3 "), 3);
    }

    #[test]
    fn search_slots_respect_the_limit() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;
        let run = |limit: &str| {
            set_search_limit(limit);
            let peak = Arc::new(AtomicUsize::new(0));
            let now = Arc::new(AtomicUsize::new(0));
            std::thread::scope(|s| {
                for _ in 0..8 {
                    let (peak, now) = (peak.clone(), now.clone());
                    s.spawn(move || {
                        let _slot = SearchSlot::acquire();
                        let cur = now.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(cur, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(40));
                        now.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            });
            peak.load(Ordering::SeqCst)
        };
        assert!(run("2") <= 2);
        assert!(run("") > 2, "no limit should let them run together");
        set_search_limit("");
    }
}
