pub mod details;

pub mod headers;

pub mod js;

pub mod providers;

pub mod registry;

mod download;
mod engine;
mod feed;
mod manage;
mod topics;
mod ytdlp;

pub use download::*;
pub use engine::*;
pub use feed::*;
pub use manage::*;
use topics::*;
pub use ytdlp::*;

use crate::db::DbState;

use crate::utils::{ffmpeg_path, now_ms, run_output_with_timeout, silent_cmd};

use rusqlite::params;

use serde::{Deserialize, Serialize};

use std::io::{BufRead, BufReader};

use std::path::{Path, PathBuf};

use std::process::Stdio;

use std::sync::atomic::{AtomicBool, Ordering};

use std::sync::Mutex;

use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PluginCapabilities {
    pub search: bool,
    pub recommend: bool,
    pub resolve: bool,
    pub download: bool,
    /// Can search for Shorts on their own (`WantKind::Short`), so the app asks
    /// it separately instead of picking Shorts out of a normal search.
    #[serde(default)]
    pub shorts: bool,
    /// Lists videos to watch next. Sources that can search get this too: the
    /// app then searches the video's title (see `default_related`).
    #[serde(default)]
    pub related: bool,
    /// Opens channel and playlist pages (`SourcePlugin::collection`).
    #[serde(default)]
    pub collections: bool,
    /// Finds channels, playlists or series by name (`SourcePlugin::search_collections`).
    #[serde(default)]
    pub collection_search: bool,
}

/// What a list of media is. The app only uses it for labels and for what it
/// asks the source; what is inside, and in which order, is the source's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectionKind {
    /// Everything one uploader put up.
    Channel,
    /// Videos someone put together, in their order.
    Playlist,
    /// Episodes of one show, film series or course; may hold seasons, which
    /// are collections themselves.
    Series,
}

impl CollectionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            CollectionKind::Channel => "channel",
            CollectionKind::Playlist => "playlist",
            CollectionKind::Series => "series",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "channel" => Some(CollectionKind::Channel),
            "playlist" => Some(CollectionKind::Playlist),
            "series" => Some(CollectionKind::Series),
            _ => None,
        }
    }
}

/// One page of a collection: a channel's, playlist's or series' entries. An
/// entry is a video, or a collection itself (a series' seasons, a channel's
/// playlists), marked with `media_kind: "collection"`.
#[derive(Serialize, Clone, Debug, Default)]
pub struct RemoteCollection {
    pub plugin_id: String,
    pub plugin_name: String,
    /// "channel", "playlist" or "series".
    pub kind: String,
    pub url: String,
    /// Its name; empty when the source gives none.
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    /// How many entries it has in all, when the source knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_count: Option<u32>,
    pub items: Vec<RemoteVideoItem>,
}

/// What kind of media the app is asking a source for. The source decides what
/// fits and marks each result's `media_kind`; the app trusts that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WantKind {
    #[default]
    Any,
    Video,
    Short,
}

impl WantKind {
    pub fn as_str(self) -> &'static str {
        match self {
            WantKind::Any => "all",
            WantKind::Video => "video",
            WantKind::Short => "short",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PluginInfo {
    pub schema_version: u32,
    pub min_app_version: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub license: String,
    pub homepage: Option<String>,
    pub kind: String,
    pub description: String,
    pub tags: Vec<String>,
    pub media_types: Vec<String>,
    pub color_scheme: Option<String>,
    pub domains: Vec<String>,
    pub login_url: Option<String>,
    pub icon_svg: Option<String>,
    pub readme: Option<String>,
    pub changelog: Option<String>,
    pub theme_vars: Option<std::collections::HashMap<String, String>>,
    pub locale_code: Option<String>,
    pub locale_name: Option<String>,
    pub locale_dict: Option<std::collections::HashMap<String, String>>,
    pub enabled: bool,
    /// `builtin`, `ytdlp`, `js` or `none` (themes, languages).
    pub runtime: String,
    /// Needs the yt-dlp engine for playback/download.
    pub needs_engine: bool,
    pub permissions: Vec<String>,
    pub hosts: Vec<String>,
    /// See `registry::ThumbnailRule`.
    pub card_thumbnail_rules: Vec<registry::ThumbnailRule>,
    /// See the fields of the same name in `registry::PluginManifest`.
    pub short_search_suffix: Option<String>,
    pub short_url_contains: Vec<String>,
    pub short_title_contains: Vec<String>,
    /// A link containing one of these is a channel / a playlist page, which
    /// the app opens as a list instead of playing (see `link_kind`).
    pub channel_url_contains: Vec<String>,
    pub playlist_url_contains: Vec<String>,
    #[serde(default)]
    pub series_url_contains: Vec<String>,
    /// How long a Short may be on this source (see `short_max_seconds`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_max_seconds: Option<u32>,
    pub capabilities: PluginCapabilities,
}

#[derive(Serialize, Clone, Debug)]
pub struct EngineStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub path: String,
}

/// Unified media item returned by any source adapter (ready for UI & future AI ranking).
#[derive(Serialize, Clone, Debug)]
pub struct RemoteVideoItem {
    pub id: String,
    pub plugin_id: String,
    pub plugin_name: String,
    pub title: String,
    pub webpage_url: String,
    pub thumbnail: Option<String>,
    pub duration: f64,
    pub uploader: Option<String>,
    /// "video", "short", or "collection" for a channel, playlist or series
    /// that opens as a list (`collection_kind` says which).
    pub media_kind: String,
    pub tags: Vec<String>,
    pub score: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection_kind: Option<String>,
    /// A collection's number of entries, when the source knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_count: Option<u32>,
    /// An episode's number in its series or season.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode: Option<u32>,
    #[serde(flatten)]
    pub details: details::MediaDetails,
}

/// How a source marks its Shorts, from its extension.
#[derive(Clone, Debug)]
pub struct ShortMarkers {
    pub url_contains: Vec<String>,
    pub title_contains: Vec<String>,
    /// Anything up to this long counts as a Short; 0 for none by length.
    pub max_seconds: f64,
}

/// How long a Short may be when the extension does not say.
pub const DEFAULT_SHORT_MAX_SECONDS: u32 = 62;

impl Default for ShortMarkers {
    fn default() -> Self {
        ShortMarkers {
            url_contains: Vec::new(),
            title_contains: Vec::new(),
            max_seconds: DEFAULT_SHORT_MAX_SECONDS as f64,
        }
    }
}

impl ShortMarkers {
    pub fn of(info: &PluginInfo) -> Self {
        ShortMarkers {
            url_contains: info.short_url_contains.clone(),
            title_contains: info.short_title_contains.clone(),
            max_seconds: short_max_seconds(&info.media_types, info.short_max_seconds),
        }
    }
}

/// A source that says what media it has but leaves Shorts out has none: a
/// short film or trailer there is still a video. Otherwise its own limit, or
/// the usual 62 s.
pub fn short_max_seconds(media_types: &[String], declared: Option<u32>) -> f64 {
    if !media_types.is_empty() && !media_types.iter().any(|m| m == "short") {
        return 0.0;
    }
    declared.unwrap_or(DEFAULT_SHORT_MAX_SECONDS) as f64
}

/// Each installed source's Shorts rules: (Shorts only, markers), by id.
pub fn short_rules(app: &AppHandle) -> std::collections::HashMap<String, (bool, ShortMarkers)> {
    all_adapters(app)
        .iter()
        .map(|a| {
            let info = a.info();
            let short_only =
                !info.media_types.is_empty() && info.media_types.iter().all(|m| m == "short");
            (info.id.clone(), (short_only, ShortMarkers::of(&info)))
        })
        .collect()
}

/// `classify_media_kind` with the rules of the source `source_id`, or only the
/// duration when that source is not installed.
pub fn classify_for_source(
    rules: &std::collections::HashMap<String, (bool, ShortMarkers)>,
    source_id: &str,
    url: &str,
    title: &str,
    duration: f64,
) -> String {
    let none = (false, ShortMarkers::default());
    let (short_only, markers) = rules.get(source_id).unwrap_or(&none);
    classify_media_kind(url, title, duration, *short_only, markers)
}

/// A Short is anything from a Shorts-only source, anything up to the source's
/// Short length (62 s unless it says otherwise), or what its extension marks.
pub fn classify_media_kind(
    url: &str,
    title: &str,
    duration: f64,
    short_only: bool,
    markers: &ShortMarkers,
) -> String {
    let u = url.to_lowercase();
    let t = title.to_lowercase();
    let has = |text: &str, list: &[String]| {
        list.iter()
            .any(|m| !m.trim().is_empty() && text.contains(&m.to_lowercase()))
    };
    if short_only
        || (duration > 0.0 && duration <= markers.max_seconds)
        || has(&u, &markers.url_contains)
        || has(&t, &markers.title_contains)
    {
        "short".into()
    } else {
        "video".into()
    }
}

pub fn is_newer_version(installed: &str, remote: &str) -> bool {
    let parse = |s: &str| -> (u32, u32, u32) {
        let clean = s.trim().trim_start_matches('v');
        let mut parts = clean.split('.').map(|p| {
            p.split('-')
                .next()
                .unwrap_or("0")
                .parse::<u32>()
                .unwrap_or(0)
        });
        (
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        )
    };
    parse(remote) > parse(installed)
}

#[derive(Serialize, Clone, Debug)]
pub struct RemoteSubtitle {
    pub lang: String,
    pub label: String,
    pub url: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct RemoteStreamInfo {
    pub plugin_id: String,
    /// "video" or "short", set by `plugin_resolve` from the source's extension.
    #[serde(default)]
    pub media_kind: String,
    pub title: String,
    pub stream_url: String,
    pub audio_url: Option<String>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub subtitles: Vec<RemoteSubtitle>,
    pub webpage_url: String,
    pub thumbnail: Option<String>,
    pub duration: f64,
    pub uploader: Option<String>,
    pub tags: Vec<String>,
    #[serde(flatten)]
    pub details: details::MediaDetails,
    /// Extra headers the streams need, already checked (see `headers`). They
    /// stay in the app: `plugin_resolve` hands them to the proxy as a session.
    #[serde(skip)]
    pub stream_headers: Vec<(String, String)>,
    /// The proxy session carrying `stream_headers`; pass it to `remote_proxy_url`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_session: Option<String>,
}

pub struct PluginContext<'a> {
    pub app: &'a AppHandle,
    pub ytdlp_bin: PathBuf,
    pub cookies_browser: String,
    /// Extra yt-dlp options for this attempt (see `ResolvePolicy`).
    pub extra_args: Vec<String>,
    /// What a search or recommendation is for.
    pub want: WantKind,
    /// The user's language and region, for sources that tailor results to
    /// them (see `current_locale`).
    pub locale: crate::platform::Locale,
}

/// Settings key of the language the user picked for the app.
pub const UI_LANG_KEY: &str = "annntube_lang";

static UI_LANG: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Remembers the language the user picked for the app ("" for none), read
/// at start-up and whenever it is changed.
pub fn set_ui_language(lang: &str) {
    if let Ok(mut l) = UI_LANG.write() {
        *l = lang.trim().to_string();
    }
}

/// The user's language and region: the language they picked for the app,
/// else the system's, else English; the region is always the system's.
pub fn current_locale() -> crate::platform::Locale {
    let system = crate::platform::system_locale();
    let picked = UI_LANG
        .read()
        .map(|l| crate::platform::Locale::parse(&l).lang)
        .unwrap_or_default();
    let lang = [picked, system.lang.clone()]
        .into_iter()
        .find(|l| !l.is_empty())
        .unwrap_or_else(|| "en".into());
    crate::platform::Locale {
        lang,
        region: system.region.clone(),
    }
}

/// How a source wants a link resolved again when the site refuses it.
#[derive(Clone, Debug, Default)]
pub struct ResolvePolicy {
    /// Attempts in all; 1 takes the first answer without checking it.
    pub attempts: u32,
    /// Options added on every other attempt.
    pub retry_args: Vec<String>,
}

/// The host of an http(s) link, lower-case and without brackets for IPv6
/// (`[::1]` gives `::1`). A link with a backslash or white space gives none:
/// parsers disagree on where such a host ends (`https://a.com\@b.com` is
/// `a.com` to a browser and `b.com` to others), so it is not routed anywhere.
fn extract_url_host(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.contains(|c: char| c == '\\' || c.is_whitespace()) {
        return None;
    }
    let parsed = reqwest::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed
        .host_str()?
        .trim_start_matches('[')
        .trim_end_matches(']');
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Common adapter contract every source plugin must implement.
pub trait SourcePlugin: Send + Sync {
    fn info(&self) -> PluginInfo;

    fn matches_url(&self, url: &str) -> bool {
        let Some(host) = extract_url_host(url) else {
            return false;
        };
        self.info().domains.iter().any(|d| {
            let dl = d.trim().to_lowercase();
            host == dl || host.ends_with(&format!(".{dl}"))
        })
    }

    fn search(
        &self,
        _ctx: &PluginContext<'_>,
        _query: &str,
        _limit: u32,
        _offset: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        Ok(Vec::new())
    }

    fn recommend(
        &self,
        ctx: &PluginContext<'_>,
        seed_queries: &[String],
        limit: u32,
        offset: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        if seed_queries.is_empty() {
            return Ok(Vec::new());
        }
        let per_seed = (limit / seed_queries.len().max(1) as u32).max(3);
        let parts: Vec<Vec<RemoteVideoItem>> = std::thread::scope(|s| {
            let handles: Vec<_> = seed_queries
                .iter()
                .map(|q| s.spawn(move || self.search(ctx, q, per_seed, offset).unwrap_or_default()))
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_default())
                .collect()
        });
        let mut out = Vec::new();
        for p in parts {
            out.extend(p);
        }
        Ok(out)
    }

    fn resolve(&self, ctx: &PluginContext<'_>, url: &str) -> Result<RemoteStreamInfo, String> {
        default_ytdlp_resolve(ctx, &self.info().id, url, None)
    }

    /// Videos to watch after the one at `url`. By default a search for its title.
    fn related(
        &self,
        ctx: &PluginContext<'_>,
        url: &str,
        title: &str,
        limit: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        default_related(self, ctx, url, title, limit)
    }

    /// The videos of a channel or playlist page, `limit` from `offset`.
    fn collection(
        &self,
        _ctx: &PluginContext<'_>,
        _url: &str,
        _kind: CollectionKind,
        _limit: u32,
        _offset: u32,
    ) -> Result<RemoteCollection, String> {
        Err(err!("collections.unsupportedHere"))
    }

    /// Channels, playlists or series matching `query`, as items with
    /// `media_kind: "collection"`.
    fn search_collections(
        &self,
        _ctx: &PluginContext<'_>,
        _query: &str,
        _limit: u32,
        _offset: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        Ok(Vec::new())
    }

    /// Plain sources take the first link yt-dlp gives.
    fn resolve_policy(&self) -> ResolvePolicy {
        ResolvePolicy {
            attempts: 1,
            retry_args: Vec::new(),
        }
    }

    fn download(
        &self,
        ctx: &PluginContext<'_>,
        url: &str,
        dest_dir: &Path,
        title: Option<&str>,
    ) -> Result<String, String> {
        default_ytdlp_download(ctx, url, dest_dir, title)
    }
}

fn all_adapters(app: &AppHandle) -> Vec<Box<dyn SourcePlugin>> {
    let mut list = providers::builtin_adapters();
    let dir = registry::plugins_dir(app);
    for manifest in registry::load_installed_manifests_from(&dir) {
        list.extend(registry::load_adapter(&dir, manifest));
    }
    list
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    let u = url.trim();
    if !u.starts_with("https://")
        || u.len() > 300
        || u.chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"')
    {
        return Err(err!("login.badUrl"));
    }
    crate::platform::open_url(&app, u)
}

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

fn find_enabled_adapter(app: &AppHandle, db: &DbState, url: &str) -> Option<Box<dyn SourcePlugin>> {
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
fn stream_is_forbidden(info: &RemoteStreamInfo) -> bool {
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
#[tauri::command]
pub fn plugin_link_kind(app: AppHandle, db: State<'_, DbState>, url: String) -> Option<String> {
    let adapter = find_enabled_adapter(&app, &db, &url)?;
    let info = adapter.info();
    if !info.capabilities.collections {
        return None;
    }
    link_kind(&info, &url).map(|k| k.as_str().to_string())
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
    let cookies = get_plugin_cookies_browser(&db, &info.id);
    let limit = limit.unwrap_or(24).clamp(1, 60);
    let offset = offset.unwrap_or(0).min(5000);
    tauri::async_runtime::spawn_blocking(move || {
        let ctx = PluginContext {
            app: &app,
            ytdlp_bin: ytdlp_path(&app),
            cookies_browser: cookies,
            extra_args: Vec::new(),
            want: WantKind::Any,
            locale: current_locale(),
        };
        let mut c = adapter.collection(&ctx, &url, kind, limit, offset)?;
        c.items = without_page(&url, std::mem::take(&mut c.items));
        c.items.truncate(limit as usize);
        mark_collections(&info, &mut c.items);
        c.description = c
            .description
            .map(|d| d.chars().take(details::SNIPPET_CHARS).collect());
        c.thumbnail = c
            .thumbnail
            .filter(|t| t.starts_with("https://") || t.starts_with("http://"));
        c.plugin_id = info.id.clone();
        c.plugin_name = info.name.clone();
        c.kind = kind.as_str().into();
        c.url = url.clone();
        c.title = c.title.chars().take(200).collect();
        Ok(c)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Channels, playlists and series from every enabled source that can find
/// them: `query`'s, or the feed's topics (picked by `seed`, as on Home) when
/// `query` is empty.
#[tauri::command]
pub async fn plugin_search_collections(
    app: AppHandle,
    db: State<'_, DbState>,
    query: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
    seed: Option<u32>,
) -> Result<Vec<RemoteVideoItem>, String> {
    let count = limit.unwrap_or(12).clamp(1, 30);
    let offset = offset.unwrap_or(0).min(400);
    let queries: Vec<String> = match query.map(|q| q.trim().to_string()) {
        Some(q) if !q.is_empty() => vec![q],
        _ => {
            let seed = seed.unwrap_or(0);
            let (user, explore) = build_seed_queries(&db, offset / 6 + seed % 997, seed);
            user.into_iter()
                .take(2)
                .chain(std::iter::once(explore))
                .filter(|q| !q.trim().is_empty())
                .collect()
        }
    };
    if queries.is_empty() {
        return Ok(Vec::new());
    }
    let sources = enabled_sources(&app, &db, |c| c.collection_search);
    if sources.is_empty() {
        return Ok(Vec::new());
    }
    if sources.iter().any(|a| a.needs_engine) {
        ensure_engine(&app).await?;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let bin = ytdlp_path(&app);
        let per = (count / queries.len() as u32).max(3);
        let results: Vec<Vec<RemoteVideoItem>> = std::thread::scope(|s| {
            let mut handles = Vec::new();
            for src in &sources {
                for q in &queries {
                    let ctx = PluginContext {
                        app: &app,
                        ytdlp_bin: bin.clone(),
                        cookies_browser: src.cookies.clone(),
                        extra_args: Vec::new(),
                        want: WantKind::Any,
                        locale: current_locale(),
                    };
                    let adapter = &src.adapter;
                    handles.push(s.spawn(move || {
                        let info = adapter.info();
                        let mut items = adapter
                            .search_collections(&ctx, q, per, offset)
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
    fn adapters_match_urls_respecting_default_enabled_state() {
        let builtins = providers::builtin_adapters();
        assert_eq!(builtins.len(), 1);
        assert_eq!(builtins[0].info().id, "local");
        assert!(builtins[0].matches_url("D:\\videos\\ep1.mp4"));
        assert!(!builtins[0].matches_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));

        let sample = registry::DynamicYtdlpAdapter {
            manifest: registry::PluginManifest {
                schema_version: 1,
                min_app_version: "0.1.0".into(),
                id: "sample".into(),
                name: "Sample".into(),
                version: "1.0.0".into(),
                author: "Test".into(),
                license: "GPL-3.0".into(),
                homepage: None,
                kind: "source".into(),
                description: "Sample source".into(),
                tags: vec![],
                media_types: vec!["video".into()],
                color_scheme: None,
                domains: vec!["youtube.com".into(), "youtu.be".into()],
                search_prefix: Some("ytsearch".into()),
                login_url: None,
                icon_svg: None,
                readme: None,
                changelog: None,
                theme_vars: None,
                locale_code: None,
                locale_name: None,
                locale_dict: None,
                main_url: None,
                main_sha256: None,
                permissions: vec![],
                hosts: vec![],
                platforms: vec![],
                ytdlp: None,
                card_thumbnail_rules: vec![],
                short_search_suffix: None,
                short_url_contains: vec![],
                short_title_contains: vec![],
                channel_url_contains: vec![],
                playlist_url_contains: vec![],
                series_url_contains: vec![],
                short_max_seconds: None,
                stream_headers: Default::default(),
            },
        };
        assert!(sample.matches_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));
        assert!(sample.matches_url("https://youtu.be/dQw4w9WgXcQ"));
        assert!(!sample.matches_url("https://evil.com/?r=youtube.com"));
        assert!(!sample.matches_url("https://my-youtube.com/watch?v=1"));
        assert!(!sample.matches_url("D:\\videos\\ep1.mp4"));
    }

    #[test]
    fn manifest_validation_and_disk_roundtrip_work_safely() {
        let bad = registry::PluginManifest {
            schema_version: 1,
            min_app_version: "0.1.0".into(),
            id: "local".into(),
            name: "Bad".into(),
            version: "1.0.0".into(),
            author: "x".into(),
            license: "GPL-3.0".into(),
            homepage: None,
            kind: "source".into(),
            description: "desc".into(),
            tags: vec![],
            media_types: vec!["video".into()],
            color_scheme: None,
            domains: vec!["bad.com".into()],
            search_prefix: None,
            login_url: None,
            icon_svg: None,
            readme: None,
            changelog: None,
            theme_vars: None,
            locale_code: None,
            locale_name: None,
            locale_dict: None,
            main_url: None,
            main_sha256: None,
            permissions: vec![],
            hosts: vec![],
            platforms: vec![],
            ytdlp: None,
            card_thumbnail_rules: vec![],
            short_search_suffix: None,
            short_url_contains: vec![],
            short_title_contains: vec![],
            channel_url_contains: vec![],
            playlist_url_contains: vec![],
            series_url_contains: vec![],
            short_max_seconds: None,
            stream_headers: Default::default(),
        };
        assert!(registry::validate_manifest(&bad).is_err());

        let bad_prefix = registry::PluginManifest {
            schema_version: 1,
            min_app_version: "0.1.0".into(),
            id: "custom".into(),
            name: "BadPrefix".into(),
            version: "1.0.0".into(),
            author: "x".into(),
            license: "GPL-3.0".into(),
            homepage: None,
            kind: "source".into(),
            description: "desc".into(),
            tags: vec![],
            media_types: vec!["video".into()],
            color_scheme: None,
            domains: vec!["example.com".into()],
            search_prefix: Some("yt; rm -rf".into()),
            login_url: None,
            icon_svg: None,
            readme: None,
            changelog: None,
            theme_vars: None,
            locale_code: None,
            locale_name: None,
            locale_dict: None,
            main_url: None,
            main_sha256: None,
            permissions: vec![],
            hosts: vec![],
            platforms: vec![],
            ytdlp: None,
            card_thumbnail_rules: vec![],
            short_search_suffix: None,
            short_url_contains: vec![],
            short_title_contains: vec![],
            channel_url_contains: vec![],
            playlist_url_contains: vec![],
            series_url_contains: vec![],
            short_max_seconds: None,
            stream_headers: Default::default(),
        };
        assert!(registry::validate_manifest(&bad_prefix).is_err());

        let dir = std::env::temp_dir().join(format!("annntube_ext_test_{}", now_ms()));
        let good = registry::PluginManifest {
            schema_version: 1,
            min_app_version: "0.1.0".into(),
            id: "twitch".into(),
            name: "Twitch".into(),
            version: "1.0.0".into(),
            author: "Test".into(),
            license: "GPL-3.0".into(),
            homepage: None,
            kind: "source".into(),
            description: "Twitch clips".into(),
            tags: vec![],
            media_types: vec!["video".into()],
            color_scheme: None,
            domains: vec!["twitch.tv".into()],
            search_prefix: None,
            login_url: Some("https://www.twitch.tv/login".into()),
            icon_svg: None,
            readme: None,
            changelog: None,
            theme_vars: None,
            locale_code: None,
            locale_name: None,
            locale_dict: None,
            main_url: None,
            main_sha256: None,
            permissions: vec![],
            hosts: vec![],
            platforms: vec![],
            ytdlp: None,
            card_thumbnail_rules: vec![],
            short_search_suffix: None,
            short_url_contains: vec![],
            short_title_contains: vec![],
            channel_url_contains: vec![],
            playlist_url_contains: vec![],
            series_url_contains: vec![],
            short_max_seconds: None,
            stream_headers: Default::default(),
        };
        registry::save_manifest_to(&dir, &good).unwrap();
        let loaded = registry::load_installed_manifests_from(&dir);
        assert_eq!(loaded, vec![good]);
        registry::remove_manifest_from(&dir, "twitch").unwrap();
        assert!(registry::remove_manifest_from(&dir, "../evil").is_err());
        assert!(registry::load_installed_manifests_from(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn source_manifest(ytdlp: serde_json::Value) -> registry::PluginManifest {
        serde_json::from_value(serde_json::json!({
            "id": "demo",
            "name": "Demo",
            "version": "1.0.0",
            "author": "me",
            "description": "demo source",
            "domains": ["example.com"],
            "search_prefix": "demosearch",
            "ytdlp": ytdlp,
        }))
        .unwrap()
    }

    #[test]
    fn shorts_by_length_follow_the_source() {
        let s = |types: &[&str], max: Option<u32>| {
            let types: Vec<String> = types.iter().map(|t| t.to_string()).collect();
            short_max_seconds(&types, max)
        };
        assert_eq!(s(&["video", "short"], None), 62.0);
        assert_eq!(s(&[], None), 62.0);
        assert_eq!(s(&["video", "short"], Some(180)), 180.0);
        // A film site without Shorts: a 50 s trailer stays a video.
        assert_eq!(s(&["video"], Some(180)), 0.0);
        let film = ShortMarkers {
            max_seconds: s(&["video"], None),
            ..Default::default()
        };
        assert_eq!(
            classify_media_kind("https://f.example/t", "Trailer", 50.0, false, &film),
            "video"
        );
        assert_eq!(
            classify_media_kind(
                "https://f.example/t",
                "Clip",
                50.0,
                false,
                &ShortMarkers::default()
            ),
            "short"
        );
    }

    #[test]
    fn installed_manifests_are_read_again_when_a_file_changes() {
        let dir = std::env::temp_dir().join(format!("annntube_manifest_cache_{}", now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let mut m: registry::PluginManifest = serde_json::from_value(serde_json::json!({
            "id": "twitch", "name": "Twitch", "version": "1.0.0", "author": "me",
            "description": "x", "domains": ["twitch.tv"], "search_prefix": "ytsearch",
            "media_types": ["video"],
        }))
        .unwrap();
        registry::save_manifest_to(&dir, &m).unwrap();
        assert_eq!(
            registry::load_installed_manifests_from(&dir)[0].name,
            m.name
        );
        // Changed by hand, as an author testing a manifest would.
        m.name = "Twitch, renamed".into();
        std::fs::write(dir.join("twitch.json"), serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(
            registry::load_installed_manifests_from(&dir)[0].name,
            "Twitch, renamed"
        );
        std::fs::remove_file(dir.join("twitch.json")).unwrap();
        assert!(registry::load_installed_manifests_from(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn theme_values_cannot_load_anything() {
        use super::registry::is_safe_theme_value;
        for ok in [
            "#1a1a2e",
            "rgba(0, 0, 0, 0.5)",
            "linear-gradient(90deg, #000, var(--accent))",
            "'Inter', sans-serif",
            "color-mix(in srgb, red 40%, blue)",
        ] {
            assert!(is_safe_theme_value(ok), "{ok}");
        }
        for bad in [
            "url(https://evil.com/x.png)",
            "URL (https://evil.com/x.png)",
            "image-set('https://evil.com/a.png' 1x)",
            "-webkit-image-set(url(a) 1x)",
            "linear-gradient(red, blue), url(x)",
            "\\75 rl(https://evil.com)",
            "red; background: red",
            "",
        ] {
            assert!(!is_safe_theme_value(bad), "{bad}");
        }
    }

    #[test]
    fn link_hosts_are_read_like_a_browser_would() {
        let host = |u: &str| extract_url_host(u);
        assert_eq!(
            host("https://www.YouTube.com/watch?v=1").as_deref(),
            Some("www.youtube.com")
        );
        assert_eq!(host("http://[::1]:8080/x").as_deref(), Some("::1"));
        assert_eq!(
            host("https://[2001:db8::1]/").as_deref(),
            Some("2001:db8::1")
        );
        assert_eq!(
            host("https://user:pw@evil.com/").as_deref(),
            Some("evil.com")
        );
        assert_eq!(
            host("https://youtube.com@evil.com/").as_deref(),
            Some("evil.com")
        );
        assert_eq!(
            host("https://example.com:443/").as_deref(),
            Some("example.com")
        );
        for bad in [
            "https://evil.com\\@youtube.com/",
            "https://evil.com /youtube.com",
            "ftp://youtube.com/",
            "javascript:alert(1)",
            "youtube.com/watch",
            "",
        ] {
            assert_eq!(host(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_picked_language_comes_before_the_systems() {
        let system = crate::platform::system_locale().clone();
        set_ui_language("vi");
        assert_eq!(current_locale().lang, "vi");
        assert_eq!(current_locale().region, system.region);
        set_ui_language("");
        let fallback = if system.lang.is_empty() {
            "en"
        } else {
            &system.lang
        };
        assert_eq!(current_locale().lang, fallback);
    }

    #[test]
    fn sources_get_the_users_locale() {
        use crate::platform::Locale;
        let vi = Locale {
            lang: "vi".into(),
            region: "VN".into(),
        };
        let opts = |t: &str| registry::YtdlpOptions {
            locale_extractor_args: Some(t.into()),
            ..Default::default()
        };
        assert_eq!(
            opts("youtube:lang={lang}")
                .locale_extractor_args(&vi)
                .as_deref(),
            Some("youtube:lang=vi")
        );
        assert_eq!(
            opts("site:lang={lang};country={region}")
                .locale_extractor_args(&vi)
                .as_deref(),
            Some("site:lang=vi;country=VN")
        );
        // A value it needs is unknown: no option at all.
        let no_region = Locale {
            lang: "vi".into(),
            region: String::new(),
        };
        assert_eq!(
            opts("site:country={region}").locale_extractor_args(&no_region),
            None
        );
        assert_eq!(
            registry::YtdlpOptions::default().locale_extractor_args(&vi),
            None
        );

        for ok in ["youtube:lang={lang}", "site:lang={lang};country={region}"] {
            assert!(registry::validate_locale_extractor_args(ok).is_ok(), "{ok}");
        }
        for bad in [
            "youtube:lang=vi",
            "--exec rm {lang}",
            "youtube lang={lang}",
            ":lang={lang}",
            "youtube:{lang}",
            "youtube:lang={lang}/../x",
            "youtube:lang={lang} --exec",
        ] {
            assert!(
                registry::validate_locale_extractor_args(bad).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn extensions_can_name_a_shorts_page() {
        let t = "https://www.youtube.com/hashtag/{hashtag}/shorts";
        assert_eq!(
            registry::shorts_page_links(t, "Lofi Hip-Hop!", 1),
            vec!["https://www.youtube.com/hashtag/lofihiphop/shorts"]
        );
        assert_eq!(
            registry::shorts_page_links(t, "Sơn Tùng", 1),
            vec!["https://www.youtube.com/hashtag/s%C6%A1nt%C3%B9ng/shorts"]
        );
        assert!(registry::shorts_page_links(t, " !! ", 3).is_empty());
        assert_eq!(
            registry::shorts_page_links("https://x.org/s?q={query}", "a b&c", 4),
            vec!["https://x.org/s?q=a%20b%26c"]
        );
        // Whole topic, neighbouring pairs, then long single words (no plain numbers).
        assert_eq!(
            registry::hashtag_candidates("ban jaiti dulhaniya", 6),
            vec![
                "banjaitidulhaniya",
                "banjaiti",
                "jaitidulhaniya",
                "dulhaniya",
                "jaiti",
                "ban"
            ]
        );
        assert_eq!(
            registry::hashtag_candidates("top hits 2026", 6),
            vec!["tophits2026", "tophits", "hits2026", "hits", "top"]
        );
        assert_eq!(
            registry::hashtag_candidates("alan walker greatest", 2).len(),
            2
        );
        let manifest = |extra: serde_json::Value| -> registry::PluginManifest {
            let mut v = serde_json::json!({
                "id": "tube", "name": "Tube", "version": "1.0.0", "author": "me",
                "description": "x", "domains": ["youtube.com"], "search_prefix": "ytsearch",
                "media_types": ["video", "short"],
            });
            for (k, val) in extra.as_object().unwrap() {
                v[k] = val.clone();
            }
            serde_json::from_value(v).unwrap()
        };
        let good = manifest(
            serde_json::json!({ "ytdlp": { "shorts_url_template": t, "shorts_hashtag_tries": 4, "channel_url_suffix": "/videos" }, "channel_url_contains": ["/@"], "playlist_url_contains": ["/playlist?"] }),
        );
        assert!(registry::validate_manifest(&good).is_ok());
        assert!(registry::manifest_info(&good).capabilities.shorts);
        assert!(
            !registry::manifest_info(&good)
                .capabilities
                .collection_search
        );
        let lists = manifest(serde_json::json!({
            "series_url_contains": ["/show/"], "short_max_seconds": 90,
            "ytdlp": { "collection_search": [{ "kind": "playlist", "url_template": "https://www.youtube.com/results?search_query={query}&sp=EgIQAw%253D%253D" }] }
        }));
        assert!(registry::validate_manifest(&lists).is_ok());
        assert!(
            registry::manifest_info(&lists)
                .capabilities
                .collection_search
        );
        assert_eq!(registry::short_markers(&lists).max_seconds, 90.0);
        for bad in [
            serde_json::json!({ "short_max_seconds": 0 }),
            serde_json::json!({ "short_max_seconds": 601 }),
            serde_json::json!({ "series_url_contains": [""] }),
        ] {
            assert!(
                registry::validate_manifest(&manifest(bad.clone())).is_err(),
                "{bad}"
            );
        }
        assert!(
            !registry::manifest_info(&manifest(serde_json::json!({})))
                .capabilities
                .shorts
        );
        for bad in [
            "https://evil.com/hashtag/{hashtag}",
            "http://www.youtube.com/hashtag/{hashtag}",
            "https://www.youtube.com/shorts",
            "https://www.youtube.com/{id}/{hashtag}",
        ] {
            let m = manifest(serde_json::json!({ "ytdlp": { "shorts_url_template": bad } }));
            assert!(registry::validate_manifest(&m).is_err(), "{bad}");
        }
        for bad in [
            serde_json::json!({ "shorts_url_template": t, "shorts_hashtag_tries": 0 }),
            serde_json::json!({ "shorts_url_template": t, "shorts_hashtag_tries": 9 }),
            serde_json::json!({ "shorts_url_template": "https://www.youtube.com/s?q={query}", "shorts_hashtag_tries": 2 }),
            serde_json::json!({ "shorts_hashtag_tries": 2 }),
            serde_json::json!({ "channel_url_suffix": "videos" }),
            serde_json::json!({ "channel_url_suffix": "/vid eos" }),
            serde_json::json!({ "collection_search": [{ "kind": "album", "url_template": "https://www.youtube.com/r?q={query}" }] }),
            serde_json::json!({ "collection_search": [{ "kind": "playlist", "url_template": "https://evil.com/r?q={query}" }] }),
            serde_json::json!({ "collection_search": [{ "kind": "playlist", "url_template": "https://www.youtube.com/hashtag/{hashtag}" }] }),
            serde_json::json!({ "collection_search": [{ "kind": "playlist", "url_template": "https://www.youtube.com/results" }] }),
        ] {
            let m = manifest(serde_json::json!({ "ytdlp": bad.clone() }));
            assert!(registry::validate_manifest(&m).is_err(), "{bad}");
        }
    }

    #[test]
    fn saved_media_is_classified_by_its_source_rules() {
        let mut rules = std::collections::HashMap::new();
        rules.insert("tok".to_string(), (true, ShortMarkers::default()));
        rules.insert(
            "tube".to_string(),
            (
                false,
                ShortMarkers {
                    url_contains: vec!["/shorts/".into()],
                    title_contains: vec![],
                    max_seconds: 62.0,
                },
            ),
        );
        let kind = |id: &str, url: &str, d: f64| classify_for_source(&rules, id, url, "t", d);
        assert_eq!(kind("tok", "https://tok.com/v/1", 300.0), "short");
        assert_eq!(kind("tube", "https://tube.com/shorts/1", 170.0), "short");
        assert_eq!(kind("tube", "https://tube.com/watch?v=1", 170.0), "video");
        assert_eq!(kind("gone", "https://x.com/shorts/1", 170.0), "video");
        assert_eq!(kind("gone", "https://x.com/1", 30.0), "short");
    }

    #[test]
    fn stream_headers_and_format_are_checked() {
        let base = serde_json::json!({
            "id": "hdr", "name": "Hdr", "version": "1.0.0", "author": "me",
            "description": "x", "domains": ["example.org"],
        });
        let with = |extra: serde_json::Value| -> registry::PluginManifest {
            let mut v = base.clone();
            for (k, val) in extra.as_object().unwrap() {
                v[k] = val.clone();
            }
            serde_json::from_value(v).unwrap()
        };
        let good = with(serde_json::json!({
            "stream_headers": { "Origin": "https://example.org", "X-Api-Key": "k" },
            "ytdlp": { "format": "bv*[height<=720]+ba/b" },
        }));
        assert!(registry::validate_manifest(&good).is_ok());
        for bad in [
            serde_json::json!({ "stream_headers": { "Host": "evil.com" } }),
            serde_json::json!({ "stream_headers": { "Cookie": "a=1\r\nX: y" } }),
            serde_json::json!({ "ytdlp": { "format": "best --exec calc" } }),
            serde_json::json!({ "ytdlp": { "format": "-o/tmp/x" } }),
            serde_json::json!({ "ytdlp": { "format": "b;rm" } }),
        ] {
            assert!(
                registry::validate_manifest(&with(bad.clone())).is_err(),
                "{bad}"
            );
        }
        // The manifest's headers come first; the stream's own win on a clash.
        let merged = registry::with_manifest_headers(
            &good,
            vec![("origin".into(), "https://cdn.example.org".into())],
        );
        assert!(merged.contains(&("origin".to_string(), "https://cdn.example.org".to_string())));
        assert!(merged.iter().any(|(k, _)| k == "X-Api-Key"));
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn source_options_come_from_the_manifest() {
        let plain: registry::PluginManifest = serde_json::from_value(serde_json::json!({
            "id": "plain", "name": "Plain", "version": "1.0.0", "author": "me",
            "description": "plain source", "domains": ["example.org"],
        }))
        .unwrap();
        assert!(registry::validate_manifest(&plain).is_ok());
        let policy = registry::DynamicYtdlpAdapter { manifest: plain }.resolve_policy();
        // A refused link is fetched once more even when the source says nothing.
        assert_eq!(policy.attempts, 2);
        assert!(policy.retry_args.is_empty());

        let m = source_manifest(serde_json::json!({
            "resolve_attempts": 5,
            "retry_args": ["--no-js-runtimes"],
            "watch_url_template": "https://www.example.com/watch?v={id}",
            "thumbnail_template": "https://img.example-cdn.com/{id}/hq.jpg",
            "skip_extractors": ["ExampleTab"],
            "skip_url_contains": ["/channel/"],
        }));
        assert!(registry::validate_manifest(&m).is_ok());
        let policy = registry::DynamicYtdlpAdapter { manifest: m }.resolve_policy();
        assert_eq!(policy.attempts, 5);
        assert_eq!(policy.retry_args, vec!["--no-js-runtimes".to_string()]);
    }

    #[test]
    fn unsafe_source_options_are_refused() {
        for bad in [
            serde_json::json!({ "retry_args": ["--exec", "calc"] }),
            serde_json::json!({ "retry_args": ["--output"] }),
            serde_json::json!({ "resolve_attempts": 9 }),
            serde_json::json!({ "watch_url_template": "https://evil.com/watch?v={id}" }),
            serde_json::json!({ "watch_url_template": "http://example.com/{id}" }),
            serde_json::json!({ "thumbnail_template": "https://cdn.example.com/x.jpg" }),
            serde_json::json!({ "thumbnail_template": "https://cdn.example.com/{id}/{name}.jpg" }),
            serde_json::json!({ "skip_extractors": ["Bad Tab"] }),
        ] {
            assert!(
                registry::validate_manifest(&source_manifest(bad.clone())).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn id_templates_only_take_plain_ids() {
        let t = "https://www.example.com/watch?v={id}";
        assert_eq!(
            registry::fill_id_template(t, "dQw4w9WgXcQ").as_deref(),
            Some("https://www.example.com/watch?v=dQw4w9WgXcQ")
        );
        assert_eq!(registry::fill_id_template(t, ""), None);
        assert_eq!(registry::fill_id_template(t, "a/../b"), None);
        assert_eq!(registry::fill_id_template(t, "a&x=1"), None);
    }

    #[test]
    fn registry_needs_https_off_this_machine() {
        let err = registry::fetch_remote_registry("http://example.com/registry.json").unwrap_err();
        assert!(err.contains("https"), "{err}");
    }
}
