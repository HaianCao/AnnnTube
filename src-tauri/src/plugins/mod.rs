pub mod details;
pub mod headers;
pub mod js;
pub mod providers;
pub mod registry;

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

static DOWNLOAD_PID: Mutex<Option<u32>> = Mutex::new(None);
static DOWNLOAD_RUNNING: AtomicBool = AtomicBool::new(false);
static DOWNLOAD_CANCELLED: AtomicBool = AtomicBool::new(false);

struct DownloadRunningGuard;
impl Drop for DownloadRunningGuard {
    fn drop(&mut self) {
        DOWNLOAD_RUNNING.store(false, Ordering::SeqCst);
        if let Ok(mut g) = DOWNLOAD_PID.lock() {
            *g = None;
        }
    }
}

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
        Err("Nguồn này chưa mở được kênh hoặc playlist".into())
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

fn engine_bin_name() -> &'static str {
    #[cfg(windows)]
    {
        "yt-dlp.exe"
    }
    #[cfg(not(windows))]
    {
        "yt-dlp"
    }
}

fn app_engine_path(app: &AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("bin");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(engine_bin_name())
}

pub fn ytdlp_path(app: &AppHandle) -> PathBuf {
    let local = app_engine_path(app);
    if local.exists() {
        return local;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sidecar = dir.join(engine_bin_name());
            if sidecar.exists() {
                return sidecar;
            }
        }
    }
    PathBuf::from("yt-dlp")
}

fn get_plugin_enabled(db: &DbState, id: &str, default_val: bool) -> bool {
    let Ok(conn) = db.0.lock() else {
        return default_val;
    };
    let key = format!("plugin.{id}.enabled");
    conn.query_row(
        "SELECT value FROM settings WHERE key=?1",
        params![key],
        |r| r.get::<_, String>(0),
    )
    .map(|v| v == "1" || v == "true")
    .unwrap_or(default_val)
}

fn get_cookies_browser(db: &DbState) -> String {
    let Ok(conn) = db.0.lock() else {
        return String::new();
    };
    conn.query_row(
        "SELECT value FROM settings WHERE key='plugin.cookies_browser'",
        [],
        |r| r.get::<_, String>(0),
    )
    .unwrap_or_default()
}

fn get_plugin_cookies_browser(db: &DbState, id: &str) -> String {
    if let Ok(conn) = db.0.lock() {
        let key = format!("plugin.{id}.cookies_browser");
        if let Ok(val) = conn.query_row(
            "SELECT value FROM settings WHERE key=?1",
            params![key],
            |r| r.get::<_, String>(0),
        ) {
            let trimmed = val.trim();
            if !trimmed.is_empty() && trimmed != "default" {
                return trimmed.to_string();
            }
        }
    }
    get_cookies_browser(db)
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
        return Err("URL đăng nhập không hợp lệ".into());
    }
    crate::platform::open_url(&app, u)
}

pub fn is_allowed_cookies_browser(browser: &str) -> bool {
    matches!(
        browser.trim().to_lowercase().as_str(),
        "chrome" | "edge" | "firefox" | "brave" | "opera" | "vivaldi" | "safari"
    )
}

/// Whether this yt-dlp build lists `option` in its `--help`. Older builds fail
/// on options they do not know, so newer ones are only passed when listed. The
/// help text is read once per binary.
fn ytdlp_supports(ytdlp: &Path, option: &str) -> bool {
    static HELP: std::sync::Mutex<Vec<(PathBuf, String)>> = std::sync::Mutex::new(Vec::new());
    let Ok(mut cache) = HELP.lock() else {
        return false;
    };
    if !cache.iter().any(|(p, _)| p == ytdlp) {
        let text = silent_cmd(ytdlp)
            .arg("--help")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        cache.push((ytdlp.to_path_buf(), text));
    }
    cache
        .iter()
        .find(|(p, _)| p == ytdlp)
        .is_some_and(|(_, help)| help.contains(option))
}

/// Adds the attempt's extra options (see `ResolvePolicy`), leaving out any
/// this yt-dlp does not know so an older engine still runs.
pub fn apply_extra_args(cmd: &mut std::process::Command, ctx: &PluginContext<'_>) {
    for arg in &ctx.extra_args {
        if ytdlp_supports(&ctx.ytdlp_bin, arg) {
            cmd.arg(arg);
        }
    }
}

pub fn apply_cookies_arg(cmd: &mut std::process::Command, browser: &str) {
    let b = browser.trim().to_lowercase();
    if crate::platform::capabilities().browser_cookies && is_allowed_cookies_browser(&b) {
        cmd.args(["--cookies-from-browser", &b]);
    }
}

fn extract_stream_urls(v: &serde_json::Value) -> Option<(String, Option<String>)> {
    if let Some(req) = v["requested_formats"].as_array() {
        let mut video_url: Option<String> = None;
        let mut audio_url: Option<String> = None;
        for fmt in req {
            let Some(u) = fmt["url"].as_str() else {
                continue;
            };
            let vcodec = fmt["vcodec"].as_str().unwrap_or("none");
            let acodec = fmt["acodec"].as_str().unwrap_or("none");
            if vcodec != "none" && video_url.is_none() {
                video_url = Some(u.to_string());
            } else if (acodec != "none" || vcodec == "none") && audio_url.is_none() {
                // An audio-only format may not name its codec (Dailymotion HLS).
                audio_url = Some(u.to_string());
            }
        }
        if let Some(vu) = video_url {
            return Some((vu, audio_url));
        }
        if let Some(au) = audio_url {
            return Some((au, None));
        }
    }
    v["url"].as_str().map(|u| (u.to_string(), None))
}

fn parse_percent_line(line: &str) -> Option<f64> {
    let idx = line.find('%')?;
    let prefix = line[..idx].trim();
    let token = prefix.split_whitespace().last()?;
    token.parse::<f64>().ok().map(|p| p.clamp(0.0, 100.0))
}

/// Plain files first: they seek best. Sites that only serve HLS (Twitch VODs,
/// Dailymotion, Vimeo) come next, H.264 preferred, and play through the proxy,
/// which rewrites their playlists. One HLS variant is picked and the player
/// cannot step down on a slow line, so separate video is kept under ~6 Mbps
/// when it can be. Audio-only last, for podcasts and music.
const STREAM_FORMAT: &str = concat!(
    "bv*[height<=1080][ext=mp4][protocol!*=m3u8]+ba[ext=m4a][protocol!*=m3u8]",
    "/bv*[height<=1080][protocol!*=m3u8]+ba[protocol!*=m3u8]",
    "/b[ext=mp4][protocol!*=m3u8]/b[protocol!*=m3u8]",
    "/b[height<=1080][vcodec!=?none]",
    "/bv*[height<=1080][vcodec^=avc1][tbr<=?6000]+ba",
    "/bv*[height<=1080][vcodec^=avc1]+ba/bv*[height<=1080]+ba",
    "/ba[ext=m4a][protocol!*=m3u8]/ba[protocol!*=m3u8]/b",
);

const DRM_ERR: &str = "Video này được bảo vệ bản quyền (DRM) nên AnnnTube không phát được";

/// yt-dlp flags DRM it knows about; HLS playlists can still carry FairPlay or
/// Widevine keys it misses (Vimeo's player links), which no player here can
/// open, so the chosen playlist is read once to check.
fn is_drm_protected(
    v: &serde_json::Value,
    stream_url: &str,
    referer: Option<&str>,
    user_agent: Option<&str>,
) -> bool {
    let flagged = |f: &serde_json::Value| f["has_drm"].as_bool() == Some(true);
    if flagged(v)
        || v["requested_formats"]
            .as_array()
            .is_some_and(|a| a.iter().any(flagged))
    {
        return true;
    }
    let hls = |f: &serde_json::Value| f["protocol"].as_str().is_some_and(|p| p.contains("m3u8"));
    let path = stream_url.split(['?', '#']).next().unwrap_or(stream_url);
    let is_hls = path.to_ascii_lowercase().ends_with(".m3u8")
        || hls(v)
        || v["requested_formats"]
            .as_array()
            .is_some_and(|a| a.iter().any(hls));
    if !is_hls {
        return false;
    }
    let mut req = crate::utils::http_client()
        .get(stream_url)
        .timeout(Duration::from_secs(8));
    if let Some(r) = referer {
        req = req.header("Referer", r);
    }
    if let Some(ua) = user_agent {
        req = req.header("User-Agent", ua);
    }
    let Ok(resp) = req.send() else {
        return false;
    };
    let mut body = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::Read::take(resp, 1 << 20), &mut body);
    playlist_has_drm(&body)
}

fn playlist_has_drm(body: &str) -> bool {
    body.lines().any(|l| {
        let l = l.trim();
        (l.starts_with("#EXT-X-KEY") || l.starts_with("#EXT-X-SESSION-KEY"))
            && (l.contains("skd://")
                || l.contains("com.apple.streamingkeydelivery")
                || l.contains("urn:uuid:")
                || l.contains("com.widevine")
                || l.contains("com.microsoft.playready"))
    })
}

/// `format` replaces `STREAM_FORMAT` when a source's manifest sets `ytdlp.format`.
pub fn default_ytdlp_resolve(
    ctx: &PluginContext<'_>,
    plugin_id: &str,
    url: &str,
    format: Option<&str>,
) -> Result<RemoteStreamInfo, String> {
    let mut cmd = silent_cmd(&ctx.ytdlp_bin);
    cmd.args([
        "-f",
        format.unwrap_or(STREAM_FORMAT),
        "--no-playlist",
        "--no-warnings",
        "--dump-single-json",
    ]);
    apply_cookies_arg(&mut cmd, &ctx.cookies_browser);
    apply_extra_args(&mut cmd, ctx);
    // Last, after "--": a link can never be read as an option.
    cmd.args(["--", url]);
    let out = run_output_with_timeout(cmd, Duration::from_secs(25))
        .map_err(|e| format!("Không lấy được luồng phát ({e})"))?;

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let lower = err.to_lowercase();
        if lower.contains("no video formats found")
            || lower.contains("there is no video")
            || lower.contains("slideshow")
        {
            return Err(
                "Bài đăng này chỉ chứa hình ảnh, AnnnTube hiện chỉ hỗ trợ phát video và âm thanh."
                    .into(),
            );
        }
        return Err(if err.is_empty() {
            "Không lấy được luồng phát từ URL này".into()
        } else {
            err.chars().take(240).collect()
        });
    }

    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("Lỗi đọc metadata stream: {e}"))?;
    let (stream_url, audio_url) =
        extract_stream_urls(&v).ok_or_else(|| "Không tìm thấy stream URL trực tiếp".to_string())?;
    let thumbnail = v["thumbnail"].as_str().map(String::from);
    let duration = v["duration"].as_f64().unwrap_or(0.0);
    let uploader = v["uploader"]
        .as_str()
        .or_else(|| v["channel"].as_str())
        .map(String::from);
    let title = details::clean_title(
        v["title"].as_str().unwrap_or("Video trực tuyến"),
        uploader.as_deref(),
    );
    let tags = v["tags"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .take(12)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let webpage_url = v["webpage_url"].as_str().unwrap_or(url).to_string();
    let subtitles = extract_subtitles(&v);
    let (referer, user_agent) = extract_http_headers(&v);
    let stream_headers = extract_stream_headers(&v);
    if is_drm_protected(&v, &stream_url, referer.as_deref(), user_agent.as_deref()) {
        return Err(DRM_ERR.into());
    }

    Ok(RemoteStreamInfo {
        plugin_id: plugin_id.to_string(),
        media_kind: String::new(),
        title,
        stream_url,
        audio_url,
        referer,
        user_agent,
        subtitles,
        webpage_url,
        thumbnail,
        duration,
        uploader,
        tags,
        details: details::from_ytdlp(&v, details::DESCRIPTION_CHARS),
        stream_headers,
        stream_session: None,
    })
}

/// Hands `info.stream_headers` to the proxy as a session. Credentials may go
/// to `own_hosts` (the extension's domains and hosts) and the stream's hosts.
pub fn attach_stream_session(info: &mut RemoteStreamInfo, own_hosts: &[String]) {
    let mut hosts = own_hosts.to_vec();
    hosts.extend(
        [Some(&info.stream_url), info.audio_url.as_ref()]
            .into_iter()
            .flatten()
            .filter_map(|u| headers::host_of(u)),
    );
    info.stream_session =
        crate::server::register_stream_session(std::mem::take(&mut info.stream_headers), hosts);
}

/// Headers yt-dlp says a stream needs beyond Referer and User-Agent: `Origin`
/// and credentials. yt-dlp's browser-like `Accept…` defaults are left out.
fn extract_stream_headers(v: &serde_json::Value) -> Vec<(String, String)> {
    let mut maps: Vec<&serde_json::Map<String, serde_json::Value>> = v["requested_formats"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| f["http_headers"].as_object())
                .collect()
        })
        .unwrap_or_default();
    if let Some(m) = v["http_headers"].as_object() {
        maps.push(m);
    }
    headers::clean(maps.into_iter().flat_map(|m| {
        m.iter().filter_map(|(k, val)| {
            let wanted = k.eq_ignore_ascii_case("origin")
                || headers::kind(k) == Some(headers::Kind::Credential);
            match (wanted, val.as_str()) {
                (true, Some(x)) => Some((k.clone(), x.to_string())),
                _ => None,
            }
        })
    }))
}

fn extract_http_headers(v: &serde_json::Value) -> (Option<String>, Option<String>) {
    let hdrs = v["requested_formats"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|f| f["http_headers"].as_object())
        .or_else(|| v["http_headers"].as_object());
    let Some(map) = hdrs else {
        return (None, None);
    };
    let referer = map
        .get("Referer")
        .or_else(|| map.get("referer"))
        .and_then(|x| x.as_str())
        .map(String::from);
    let ua = map
        .get("User-Agent")
        .or_else(|| map.get("user-agent"))
        .and_then(|x| x.as_str())
        .map(String::from);
    (referer, ua)
}

fn extract_subtitles(v: &serde_json::Value) -> Vec<RemoteSubtitle> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let preferred = ["vi", "en", "ja", "zh-Hans", "zh-Hant", "ko"];

    for field in ["subtitles", "automatic_captions"] {
        let Some(obj) = v[field].as_object() else {
            continue;
        };
        let mut keys: Vec<&String> = obj.keys().collect();
        keys.sort_by_key(|k| {
            preferred
                .iter()
                .position(|p| *p == k.as_str())
                .unwrap_or(99)
        });
        for lang in keys {
            if !seen.insert(lang.clone()) {
                continue;
            }
            if let Some(arr) = obj[lang].as_array() {
                if let Some(vtt) = arr.iter().find(|item| item["ext"].as_str() == Some("vtt")) {
                    if let Some(url) = vtt["url"].as_str() {
                        let name = vtt["name"].as_str().unwrap_or(lang.as_str());
                        let suffix = if field == "automatic_captions" {
                            " (Auto)"
                        } else {
                            ""
                        };
                        out.push(RemoteSubtitle {
                            lang: lang.clone(),
                            label: format!("{name}{suffix}"),
                            url: url.to_string(),
                        });
                        if out.len() >= 8 {
                            return out;
                        }
                    }
                }
            }
        }
    }
    out
}

/// File name for a download: the cleaned title when we have one (yt-dlp's raw title
/// can carry counters, see `details::clean_title`), else yt-dlp's own. Escaped for
/// yt-dlp's output template and stripped of characters Windows forbids.
pub fn download_name_template(title: Option<&str>) -> String {
    let clean: String = title
        .unwrap_or_default()
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let clean = clean.trim_matches(|c| c == '.' || c == ' ');
    if clean.is_empty() {
        return "%(title).120B [%(id)s].%(ext)s".into();
    }
    let short: String = clean.chars().take(100).collect();
    format!("{} [%(id)s].%(ext)s", short.trim_end().replace('%', "%%"))
}

/// The largest finished media file in a download's own temp folder.
fn finished_file_in(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && !crate::platform::is_temp_file(p))
        .filter(|p| {
            // yt-dlp's unmerged parts look like `name.f137.mp4`.
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            !stem.rsplit('.').next().is_some_and(|x| {
                x.starts_with('f') && x[1..].chars().all(|c| c.is_ascii_digit()) && x.len() > 1
            })
        })
        .max_by_key(|p| p.metadata().map(|m| m.len()).unwrap_or(0))
}

fn remove_dir_with_retry(dir: &Path) {
    // Killed processes can hold their files for a moment on Windows.
    for _ in 0..10 {
        if std::fs::remove_dir_all(dir).is_ok() || !dir.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

pub fn default_ytdlp_download(
    ctx: &PluginContext<'_>,
    url: &str,
    dest_dir: &Path,
    title: Option<&str>,
) -> Result<String, String> {
    let job = DownloadJob::start(ctx.app, dest_dir, title.unwrap_or(url))?;
    let work_dir = job.work_dir.clone();
    let output_tpl = work_dir
        .join(download_name_template(title))
        .to_string_lossy()
        .to_string();
    let emit =
        |status: &str, progress: f64, extra: serde_json::Value| job.emit(status, progress, extra);

    let mut cmd = silent_cmd(&ctx.ytdlp_bin);
    cmd.args([
        "-f",
        "bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4]/bv*+ba/b",
        "--merge-output-format",
        "mp4",
        "--newline",
        // `--print` below makes yt-dlp quiet, which also hides progress lines;
        // this brings them back so the download bar moves.
        "--progress",
        "--no-playlist",
        "--no-warnings",
        // Keep the download time as the file date, so it shows up as recently added.
        "--no-mtime",
        // Without this the printed path uses the console code page and loses
        // Vietnamese letters, so the file could not be found.
        "--encoding",
        "utf-8",
        "-o",
        &output_tpl,
        "--print",
        "after_move:filepath",
    ]);
    apply_cookies_arg(&mut cmd, &ctx.cookies_browser);
    apply_extra_args(&mut cmd, ctx);
    let ff = ffmpeg_path();
    if let Some(dir) = ff.parent().filter(|p| !p.as_os_str().is_empty()) {
        cmd.args(["--ffmpeg-location"]).arg(dir);
    }
    // Last, after "--": a link can never be read as an option.
    cmd.args(["--", url]);

    let mut child = match cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => return job.finish(dest_dir, Err(format!("Không chạy được yt-dlp: {e}"))),
    };
    if let Ok(mut g) = DOWNLOAD_PID.lock() {
        *g = Some(child.id());
    }
    let err_lines = collect_stderr(&mut child);

    let mut final_path: Option<PathBuf> = None;
    if let Some(stdout) = child.stdout.take() {
        let mut reader = BufReader::new(stdout);
        let mut buf = Vec::new();
        // Read bytes, not `lines()`: one undecodable line must not stop the loop.
        while matches!(reader.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
            let line = String::from_utf8_lossy(&buf).into_owned();
            buf.clear();
            let t = line.trim();
            if let Some(pct) = parse_percent_line(t) {
                emit("running", pct, serde_json::json!({}));
            } else if !t.is_empty() && Path::new(t).is_file() {
                final_path = Some(PathBuf::from(t));
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string());
    if let Ok(mut g) = DOWNLOAD_PID.lock() {
        *g = None;
    }
    let ok = matches!(status, Ok(s) if s.success());
    let result = match (ok, final_path) {
        (true, Some(tmp)) => Ok(tmp),
        (true, None) => {
            finished_file_in(&work_dir).ok_or_else(|| "yt-dlp không báo file đầu ra".into())
        }
        (false, _) => Err(failure_message(&err_lines, |l| l.contains("ERROR"))),
    };
    job.finish(dest_dir, result)
}

/// The common part of every download: one at a time, a hidden work folder the
/// library scanner ignores (so a cancelled or failed download leaves nothing
/// behind), and progress events for the download dock.
struct DownloadJob<'a> {
    app: &'a AppHandle,
    id: String,
    label: String,
    work_dir: PathBuf,
    _guard: DownloadRunningGuard,
}

impl<'a> DownloadJob<'a> {
    fn start(app: &'a AppHandle, dest_dir: &Path, label: &str) -> Result<Self, String> {
        if DOWNLOAD_RUNNING.swap(true, Ordering::SeqCst) {
            return Err("Đang tải một video khác — hãy chờ tải xong hoặc bấm Hủy trước".into());
        }
        let guard = DownloadRunningGuard;
        // Only one download runs at a time, so any other temp folder is a
        // leftover from a download interrupted by closing the app.
        if let Ok(entries) = std::fs::read_dir(dest_dir) {
            for e in entries.flatten() {
                if e.file_name()
                    .to_string_lossy()
                    .starts_with(".annntube-tmp-dl-")
                    && e.path().is_dir()
                {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        let id = format!("dl-{}", now_ms());
        let work_dir = dest_dir.join(format!(".annntube-tmp-{id}"));
        std::fs::create_dir_all(&work_dir)
            .map_err(|e| format!("Không tạo được thư mục tải tạm: {e}"))?;
        DOWNLOAD_CANCELLED.store(false, Ordering::SeqCst);
        let job = DownloadJob {
            app,
            id,
            label: label.to_string(),
            work_dir,
            _guard: guard,
        };
        job.emit("running", 0.0, serde_json::json!({}));
        Ok(job)
    }

    fn emit(&self, status: &str, progress: f64, extra: serde_json::Value) {
        let mut payload = serde_json::json!({ "id": self.id, "title": self.label, "status": status, "progress": progress });
        if let (Some(p), Some(e)) = (payload.as_object_mut(), extra.as_object()) {
            p.extend(e.clone());
        }
        let _ = self.app.emit("download://update", payload);
    }

    /// Moves the finished file from the work folder into the library.
    fn finish(self, dest_dir: &Path, result: Result<PathBuf, String>) -> Result<String, String> {
        if let Ok(mut g) = DOWNLOAD_PID.lock() {
            *g = None;
        }
        if DOWNLOAD_CANCELLED.load(Ordering::SeqCst) {
            remove_dir_with_retry(&self.work_dir);
            self.emit("cancelled", 0.0, serde_json::json!({}));
            return Err("Đã hủy tải video".into());
        }
        let moved = result.and_then(|tmp| {
            let name = tmp
                .file_name()
                .map(|n| n.to_os_string())
                .unwrap_or_default();
            let dest = crate::scanner::unique_dest(dest_dir, &name);
            std::fs::rename(&tmp, &dest)
                .map(|_| dest)
                .map_err(|e| format!("Không chuyển được file đã tải vào thư viện: {e}"))
        });
        remove_dir_with_retry(&self.work_dir);
        match moved {
            Ok(dest) => {
                let path = dest.to_string_lossy().to_string();
                self.emit("done", 100.0, serde_json::json!({ "path": path }));
                Ok(path)
            }
            Err(e) => {
                self.emit("error", 0.0, serde_json::json!({ "error": e }));
                Err(e)
            }
        }
    }
}

/// "Tải video thất bại: <the most telling line of the tool's errors>".
fn failure_message(lines: &Mutex<Vec<String>>, telling: impl Fn(&str) -> bool) -> String {
    let tail = lines
        .lock()
        .ok()
        .and_then(|v| {
            v.iter()
                .rev()
                .find(|l| telling(l))
                .or_else(|| v.last())
                .cloned()
        })
        .unwrap_or_default();
    let tail: String = tail.trim().chars().take(240).collect();
    if tail.is_empty() {
        "Tải video thất bại".into()
    } else {
        format!("Tải video thất bại: {tail}")
    }
}

/// Keeps the last 50 lines a child writes to stderr.
fn collect_stderr(child: &mut std::process::Child) -> std::sync::Arc<Mutex<Vec<String>>> {
    let lines: std::sync::Arc<Mutex<Vec<String>>> = Default::default();
    if let Some(stderr) = child.stderr.take() {
        let buf = lines.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Ok(mut v) = buf.lock() {
                    v.push(line);
                    if v.len() > 50 {
                        v.remove(0);
                    }
                }
            }
        });
    }
    lines
}

/// Downloads what an extension's own `resolve()` found, for sources yt-dlp
/// cannot read. ffmpeg reads the streams through the app's proxy, which adds
/// the headers the source needs and handles HLS and picky CDNs the same way as
/// playback, then copies video and audio (no re-encoding) into one file.
pub fn download_resolved(
    ctx: &PluginContext<'_>,
    info: &RemoteStreamInfo,
    dest_dir: &Path,
    title: Option<&str>,
) -> Result<String, String> {
    let name = title
        .filter(|t| !t.trim().is_empty())
        .unwrap_or(&info.title);
    let job = DownloadJob::start(
        ctx.app,
        dest_dir,
        if name.is_empty() {
            &info.webpage_url
        } else {
            name
        },
    )?;
    let proxy = |u: &str| {
        crate::server::remote_proxy_url(
            u.to_string(),
            info.referer.clone(),
            info.user_agent.clone(),
            info.stream_session.clone(),
        )
    };
    let file_stem = plain_file_name(name).unwrap_or_else(|| "video".into());
    let run = |ext: &str| -> Result<PathBuf, String> {
        let out = job.work_dir.join(format!("{file_stem}.{ext}"));
        let mut cmd = silent_cmd(ffmpeg_path());
        cmd.args([
            "-hide_banner",
            "-nostdin",
            "-nostats",
            "-loglevel",
            "error",
            "-y",
        ]);
        cmd.args(["-progress", "pipe:1"]);
        cmd.arg("-i").arg(proxy(&info.stream_url));
        if let Some(a) = &info.audio_url {
            cmd.arg("-i").arg(proxy(a));
            cmd.args(["-map", "0:v:0", "-map", "1:a:0"]);
        }
        cmd.args(["-c", "copy"]);
        if ext == "mp4" {
            cmd.args(["-movflags", "+faststart"]);
        }
        cmd.arg(&out);
        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Không chạy được ffmpeg: {e}"))?;
        if let Ok(mut g) = DOWNLOAD_PID.lock() {
            *g = Some(child.id());
        }
        let err_lines = collect_stderr(&mut child);
        if let Some(stdout) = child.stdout.take() {
            let mut last = -1.0;
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(pct) = ffmpeg_progress(&line, info.duration) {
                    if pct - last >= 0.5 {
                        last = pct;
                        job.emit("running", pct, serde_json::json!({}));
                    }
                }
            }
        }
        let ok = matches!(child.wait(), Ok(s) if s.success());
        if ok && out.is_file() {
            Ok(out)
        } else {
            let _ = std::fs::remove_file(&out);
            Err(failure_message(&err_lines, |_| true))
        }
    };
    // MP4 plays everywhere; streams whose codecs MP4 cannot hold go into MKV.
    let result = match run("mp4") {
        Err(_) if !DOWNLOAD_CANCELLED.load(Ordering::SeqCst) => run("mkv"),
        r => r,
    };
    job.finish(dest_dir, result)
}

/// Percent done from one line of ffmpeg's `-progress` output.
fn ffmpeg_progress(line: &str, duration: f64) -> Option<f64> {
    let us: f64 = line
        .strip_prefix("out_time_us=")
        .or_else(|| line.strip_prefix("out_time_ms="))?
        .trim()
        .parse()
        .ok()?;
    if duration <= 0.0 || us < 0.0 {
        return None;
    }
    Some((us / 1_000_000.0 / duration * 100.0).clamp(0.0, 99.0))
}

/// A title made safe as a Windows file name, or None if nothing is left.
fn plain_file_name(title: &str) -> Option<String> {
    let clean: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let clean = clean.trim_matches(|c| c == '.' || c == ' ');
    let short: String = clean.chars().take(100).collect();
    let short = short.trim_end().to_string();
    (!short.is_empty()).then_some(short)
}

#[tauri::command]
pub fn cancel_download() -> Result<(), String> {
    DOWNLOAD_CANCELLED.store(true, Ordering::SeqCst);
    let pid = DOWNLOAD_PID.lock().ok().and_then(|mut g| g.take());
    if let Some(pid) = pid {
        #[cfg(windows)]
        let _ = silent_cmd("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        #[cfg(unix)]
        let _ = silent_cmd("kill")
            .args(["-9", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    Ok(())
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn list_plugins(app: AppHandle, db: State<'_, DbState>) -> Vec<PluginInfo> {
    all_adapters(&app)
        .into_iter()
        .map(|a| {
            let mut info = a.info();
            info.enabled = get_plugin_enabled(&db, &info.id, info.enabled);
            info
        })
        .collect()
}

fn registry_url(db: &DbState) -> Result<String, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    Ok(conn
        .query_row(
            "SELECT value FROM settings WHERE key=?1",
            params![REGISTRY_URL_KEY],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| registry::DEFAULT_REGISTRY_URL.to_string()))
}

/// Settings key of the registry the extension list and installs come from.
pub const REGISTRY_URL_KEY: &str = "plugin.registry_url";

/// Points the extension list at another registry (an empty `url` goes back to
/// the default). A registry decides which scripts get installed, so a change
/// away from the default is shown to the user in a system dialog, which a
/// script in the page cannot answer. Returns whether the change was made.
#[tauri::command]
pub async fn set_registry_url(
    app: AppHandle,
    db: State<'_, DbState>,
    url: String,
) -> Result<bool, String> {
    let url = url.trim().to_string();
    if url == registry_url(&db)? {
        return Ok(true);
    }
    if !url.is_empty() && url != registry::DEFAULT_REGISTRY_URL {
        let vietnamese = current_locale().lang == "vi";
        let (title, body, ok, cancel) = if vietnamese {
            (
                "Đổi nguồn extension",
                format!(
                    "Extension sẽ được tải và cài từ:\n\n{url}\n\nChỉ đồng ý nếu chính bạn vừa nhập địa chỉ này và tin nguồn đó: extension từ đây được chạy trong app."
                ),
                "Dùng nguồn này",
                "Hủy",
            )
        } else {
            (
                "Change extension source",
                format!(
                    "Extensions will be downloaded and installed from:\n\n{url}\n\nOnly agree if you typed this address yourself and trust it: extensions from it run inside the app."
                ),
                "Use this source",
                "Cancel",
            )
        };
        let handle = app.clone();
        let agreed = tauri::async_runtime::spawn_blocking(move || {
            use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
            let mut dialog = handle
                .dialog()
                .message(body)
                .title(title)
                .kind(MessageDialogKind::Warning)
                .buttons(MessageDialogButtons::OkCancelCustom(
                    ok.into(),
                    cancel.into(),
                ));
            if let Some(window) = handle.get_webview_window("main") {
                dialog = dialog.parent(&window);
            }
            dialog.blocking_show()
        })
        .await
        .map_err(|e| e.to_string())?;
        if !agreed {
            return Ok(false);
        }
    }
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    if url.is_empty() {
        conn.execute(
            "DELETE FROM settings WHERE key=?1",
            params![REGISTRY_URL_KEY],
        )
    } else {
        conn.execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2",
            params![REGISTRY_URL_KEY, url],
        )
    }
    .map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
pub async fn fetch_marketplace_extensions(
    app: AppHandle,
    db: State<'_, DbState>,
) -> Result<Vec<registry::MarketplaceItem>, String> {
    let reg_url = registry_url(&db)?;
    let installed_map: std::collections::HashMap<String, registry::PluginManifest> =
        registry::load_installed_manifests_from(&registry::plugins_dir(&app))
            .into_iter()
            .map(|m| (m.id.clone(), m))
            .collect();

    tauri::async_runtime::spawn_blocking(move || {
        let catalog = registry::fetch_remote_registry(&reg_url)?;
        Ok(catalog
            .into_iter()
            .map(|manifest| {
                let old = installed_map.get(&manifest.id);
                let has_update =
                    old.is_some_and(|o| is_newer_version(&o.version, &manifest.version));
                registry::MarketplaceItem {
                    compatible: manifest.supports_current_platform(),
                    update_needs_review: has_update
                        && old.is_some_and(|o| registry::widens_access(o, &manifest)),
                    installed: old.is_some(),
                    installed_version: old.map(|o| o.version.clone()),
                    has_update,
                    manifest,
                }
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Installs (or updates) the extension `id` as the configured registry lists
/// it and turns it on. Only the id comes from the page: the manifest, and so
/// the script's address and checksum, are read from the registry here, so a
/// page cannot have the app install a script of its choosing.
#[tauri::command]
pub async fn install_marketplace_extension(
    app: AppHandle,
    db: State<'_, DbState>,
    id: String,
) -> Result<(), String> {
    let reg_url = registry_url(&db)?;
    let catalog =
        tauri::async_runtime::spawn_blocking(move || registry::fetch_remote_registry(&reg_url))
            .await
            .map_err(|e| e.to_string())??;
    let manifest = catalog
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("Registry không có extension \"{id}\""))?;
    let manifest = install_manifest(&app, manifest).await?;
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let key = format!("plugin.{}.enabled", manifest.id);
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,'1') ON CONFLICT(key) DO UPDATE SET value='1'",
        params![key],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Downloads (for JS plugins) and saves an extension, showing its progress in
/// the corner. Leaves whether it is turned on to the caller.
async fn install_manifest(
    app: &AppHandle,
    manifest: registry::PluginManifest,
) -> Result<registry::PluginManifest, String> {
    registry::validate_manifest(&manifest)?;
    if !manifest.supports_current_platform() {
        return Err("Plugin này không hỗ trợ thiết bị hiện tại".into());
    }
    let app_version = app.package_info().version.to_string();
    if is_newer_version(&app_version, &manifest.min_app_version) {
        return Err(format!(
            "Extension này cần AnnnTube {} trở lên, hãy cập nhật app trước",
            manifest.min_app_version
        ));
    }
    let dir = registry::plugins_dir(app);
    // An installed one is being updated: the corner says so, with the version.
    let updating = registry::load_installed_manifests_from(&dir)
        .iter()
        .any(|m| m.id == manifest.id);
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (event, label) = if updating {
            (
                "extension-update",
                format!("{} v{}", manifest.name, manifest.version),
            )
        } else {
            ("extension-download", manifest.name.clone())
        };
        let mut progress = crate::utils::ProgressEmitter::new(&handle, event).with_label(&label);
        let result = if manifest.is_js() {
            registry::fetch_plugin_script(&manifest, &mut |got, total| progress.update(got, total))
                .and_then(|source| registry::save_js_plugin_to(&dir, &manifest, &source))
        } else {
            registry::save_manifest_to(&dir, &manifest)
        };
        progress.finish(result.as_ref().err());
        result.map(|()| manifest)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Settings key that turns automatic updates off for one extension ("0");
/// they are on by default.
pub fn auto_update_key(id: &str) -> String {
    format!("plugin.{id}.auto_update")
}

/// Which installed extensions to update from the registry: newer, made for
/// this app version and device, not reaching further than the installed
/// version (`registry::widens_access`), and not opted out of automatic updates.
fn pick_auto_updates(
    installed: &[registry::PluginManifest],
    catalog: Vec<registry::PluginManifest>,
    app_version: &str,
    auto_update_on: impl Fn(&str) -> bool,
) -> Vec<registry::PluginManifest> {
    catalog
        .into_iter()
        .filter(|m| {
            installed.iter().any(|i| {
                i.id == m.id
                    && is_newer_version(&i.version, &m.version)
                    && !registry::widens_access(i, m)
            }) && m.supports_current_platform()
                && !is_newer_version(app_version, &m.min_app_version)
                && auto_update_on(&m.id)
        })
        .collect()
}

/// Updates the installed extensions that have a newer version in the
/// registry, unless the user turned automatic updates off for them. Returns
/// the names of those updated. Whether each is turned on stays as it was.
#[tauri::command]
pub async fn auto_update_extensions(
    app: AppHandle,
    db: State<'_, DbState>,
) -> Result<Vec<String>, String> {
    let reg_url = registry_url(&db)?;
    let installed = registry::load_installed_manifests_from(&registry::plugins_dir(&app));
    if installed.is_empty() {
        return Ok(Vec::new());
    }
    let off: std::collections::HashSet<String> = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        installed
            .iter()
            .filter(|m| {
                conn.query_row(
                    "SELECT value FROM settings WHERE key=?1",
                    params![auto_update_key(&m.id)],
                    |r| r.get::<_, String>(0),
                )
                .is_ok_and(|v| v.trim() == "0")
            })
            .map(|m| m.id.clone())
            .collect()
    };
    let catalog =
        tauri::async_runtime::spawn_blocking(move || registry::fetch_remote_registry(&reg_url))
            .await
            .map_err(|e| e.to_string())??;
    let app_version = app.package_info().version.to_string();
    let mut updated = Vec::new();
    for m in pick_auto_updates(&installed, catalog, &app_version, |id| !off.contains(id)) {
        let name = m.name.clone();
        // One that fails is tried again at the next check.
        if install_manifest(&app, m).await.is_ok() {
            updated.push(name);
        }
    }
    Ok(updated)
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn uninstall_marketplace_extension(
    app: AppHandle,
    db: State<'_, DbState>,
    id: String,
) -> Result<(), String> {
    let dir = registry::plugins_dir(&app);
    registry::remove_manifest_from(&dir, &id)?;
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let key = format!("plugin.{id}.enabled");
    let _ = conn.execute("DELETE FROM settings WHERE key=?1", params![key]);
    let _ = conn.execute(
        "DELETE FROM settings WHERE key=?1",
        params![auto_update_key(&id)],
    );
    Ok(())
}

#[tauri::command]
pub fn set_plugin_enabled(db: State<'_, DbState>, id: String, enabled: bool) -> Result<(), String> {
    if id.trim() == "local" && !enabled {
        return Err("Không thể tắt plugin mặc định của hệ thống".into());
    }
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let key = format!("plugin.{id}.enabled");
    let val = if enabled { "1" } else { "0" };
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2",
        params![key, val],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn plugin_engine_status(app: AppHandle) -> EngineStatus {
    let bin = ytdlp_path(&app);
    let out = silent_cmd(&bin)
        .arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    match out {
        Ok(o) if o.status.success() => EngineStatus {
            installed: true,
            version: Some(String::from_utf8_lossy(&o.stdout).trim().to_string()),
            path: bin.to_string_lossy().to_string(),
        },
        _ => EngineStatus {
            installed: false,
            version: None,
            path: bin.to_string_lossy().to_string(),
        },
    }
}

/// Held while the engine file is written or replaced. Without it a first-run
/// download started by Home and one started by pressing play wrote the same
/// temp file at once, leaving a broken `yt-dlp.exe`.
static ENGINE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn engine_lock() -> std::sync::MutexGuard<'static, ()> {
    ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Downloads the official yt-dlp build into the app's data folder. Callers
/// hold `engine_lock`.
fn download_engine(app: &AppHandle) -> Result<(), String> {
    let dest = app_engine_path(app);
    crate::utils::remove_stale_copies(&dest);
    let url = if cfg!(windows) {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos"
    } else {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp"
    };
    let mut progress = crate::utils::ProgressEmitter::new(app, "engine-download");
    let result =
        crate::utils::download_to_file(url, &dest, &mut |got, total| progress.update(got, total));
    progress.finish(result.as_ref().err());
    result.map_err(|e| format!("Tải yt-dlp thất bại ({e})"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&dest) {
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(&dest, perms);
        }
    }
    Ok(())
}

/// Makes sure a yt-dlp that runs is there before searching, recommending,
/// resolving or downloading.
///
/// The installer ships ffmpeg but not yt-dlp. Before this, only pressing play
/// fetched it, so on a fresh install Home had no recommendations and every
/// search failed with "program not found" until the engine was installed by
/// hand in Extensions. Calls wait on one lock so a burst of requests downloads
/// it once, and a working engine is remembered for the rest of the run.
async fn ensure_engine(app: &AppHandle) -> Result<(), String> {
    static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if READY.load(std::sync::atomic::Ordering::Relaxed)
        || !crate::platform::capabilities().external_engine
    {
        return Ok(());
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = engine_lock();
        if READY.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(());
        }
        // Copies set aside last run while they were running are free by now.
        crate::utils::remove_stale_copies(&app_engine_path(&app));
        if !plugin_engine_status(app.clone()).installed {
            download_engine(&app)?;
        }
        READY.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn install_ytdlp_engine(app: AppHandle) -> Result<EngineStatus, String> {
    crate::platform::require(
        crate::platform::capabilities().external_engine,
        "Engine yt-dlp",
    )?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = engine_lock();
        download_engine(&app)?;
        Ok(plugin_engine_status(app))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn update_ytdlp_engine(app: AppHandle) -> Result<EngineStatus, String> {
    crate::platform::require(
        crate::platform::capabilities().external_engine,
        "Engine yt-dlp",
    )?;
    tauri::async_runtime::spawn_blocking(move || {
        // yt-dlp downloads its new version itself and reports no byte counts,
        // so the corner note only shows that it is working.
        let _guard = engine_lock();
        let mut progress = crate::utils::ProgressEmitter::new(&app, "engine-update");
        progress.update(0, None);
        let bin = ytdlp_path(&app);
        let result = silent_cmd(&bin)
            .arg("-U")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("Không cập nhật được yt-dlp: {e}"))
            .and_then(|st| {
                if st.success() {
                    Ok(())
                } else {
                    Err("Cập nhật yt-dlp thất bại".to_string())
                }
            });
        progress.finish(result.as_ref().err());
        result?;
        Ok(plugin_engine_status(app))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// An enabled online source and what the search and recommendation commands
/// need to know about it.
struct EnabledSource {
    adapter: Box<dyn SourcePlugin>,
    cookies: String,
    supports_shorts: bool,
    /// Has its own way to search for Shorts (see `PluginCapabilities::shorts`).
    shorts_search: bool,
    needs_engine: bool,
}

fn enabled_sources(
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
    let page_idx = start_offset / 6 + seed % 997;
    let (user_seeds, explore_seed) = build_seed_queries(&db, page_idx, seed);
    if user_seeds.is_empty() {
        return Ok(Vec::new());
    }
    let user_offset = (page_idx % 4) * 6;
    let explore_offset = (page_idx / EXPLORE_TOPIC_COUNT as u32) * 6;
    let mut enabled_adapters = enabled_sources(&app, &db, |c| c.recommend);
    if target_kind == "short" {
        // The Shorts feed asks only sources that have Shorts.
        enabled_adapters.retain(|a| a.supports_shorts);
    }
    if enabled_adapters.is_empty() {
        return Ok(Vec::new());
    }
    if enabled_adapters.iter().any(|a| a.needs_engine) {
        ensure_engine(&app).await?;
    }
    // Each source is asked for what the feed shows; on Home ("all") a source
    // that can search for Shorts on its own is also asked for them apart.
    let main_want = match target_kind.as_str() {
        "short" => WantKind::Short,
        "video" => WantKind::Video,
        _ => WantKind::Any,
    };
    let explore: Vec<String> = if explore_seed.is_empty() {
        Vec::new()
    } else {
        vec![explore_seed.clone()]
    };

    tauri::async_runtime::spawn_blocking(move || {
        let bin = ytdlp_path(&app);
        let mut buckets: Vec<Vec<RemoteVideoItem>> = Vec::new();
        let results: Vec<Result<Vec<RemoteVideoItem>, String>> = std::thread::scope(|s| {
            let mut handles = Vec::new();
            for src in &enabled_adapters {
                let adapter = &src.adapter;
                let mut jobs: Vec<(&[String], u32, u32, WantKind)> = vec![
                    (&user_seeds, count, user_offset, main_want),
                    (&explore, 8, explore_offset, main_want),
                ];
                if main_want == WantKind::Any && src.shorts_search {
                    jobs.push((&user_seeds, 14, user_offset, WantKind::Short));
                    jobs.push((&explore, 14, explore_offset, WantKind::Short));
                }
                for (seeds, limit, off, want) in jobs.into_iter().filter(|j| !j.0.is_empty()) {
                    let ctx = PluginContext {
                        app: &app,
                        ytdlp_bin: bin.clone(),
                        cookies_browser: src.cookies.clone(),
                        extra_args: Vec::new(),
                        want,
                        locale: current_locale(),
                    };
                    handles.push(s.spawn(move || adapter.recommend(&ctx, seeds, limit, off)));
                }
            }
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|_| Ok(Vec::new())))
                .collect()
        });
        for items in results.into_iter().flatten() {
            if !items.is_empty() {
                buckets.push(items);
            }
        }
        let merged = diversify_items(interleave_buckets(buckets, (count as usize + 24) * 3), 2);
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
                // Guarantee a balanced 1:1 block ratio (1 block of ~3 video rows + >=1 full Shorts shelf)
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
        Ok(filtered)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// How many explore topics each language has; the feed goes round them.
const EXPLORE_TOPIC_COUNT: usize = 16;

/// Broad topics that fill the feed beside the user's own, and the whole feed
/// for someone who has not watched anything yet.
const EXPLORE_TOPICS_EN: [&str; EXPLORE_TOPIC_COUNT] = [
    "trending music",
    "gaming highlights",
    "tech review",
    "anime ost",
    "travel vlog",
    "cooking street food",
    "science documentary",
    "comedy clips",
    "football highlights",
    "cinema trailer",
    "live concert",
    "coding tutorial",
    "nature 4k",
    "acoustic cover",
    "podcast highlights",
    "design showcase",
];

/// The explore topics for a Vietnamese interface.
const EXPLORE_TOPICS_VI: [&str; EXPLORE_TOPIC_COUNT] = [
    "nhạc trẻ mới nhất",
    "nhạc lofi chill",
    "review công nghệ",
    "game hay",
    "du lịch việt nam",
    "ẩm thực đường phố",
    "khám phá khoa học",
    "hài hước",
    "bóng đá highlights",
    "trailer phim chiếu rạp",
    "nhạc acoustic",
    "nấu ăn ngon",
    "phim hoạt hình",
    "học lập trình",
    "thiên nhiên 4k",
    "podcast",
];

/// The explore topic list made for a language, if there is one.
fn topics_for_language(lang: &str) -> Option<&'static [&'static str; EXPLORE_TOPIC_COUNT]> {
    match lang {
        "vi" => Some(&EXPLORE_TOPICS_VI),
        "en" => Some(&EXPLORE_TOPICS_EN),
        _ => None,
    }
}

/// The main language of a country, for the countries a topic list is made for.
fn region_language(region: &str) -> Option<&'static str> {
    match region {
        "VN" => Some("vi"),
        _ => None,
    }
}

/// The explore topics for the user: those of their language (English when
/// it has no list), and when they live where another language with a list is
/// spoken (an English interface in Vietnam), half from each, alternating.
fn explore_topics(locale: &crate::platform::Locale) -> [&'static str; EXPLORE_TOPIC_COUNT] {
    let own = topics_for_language(&locale.lang).unwrap_or(&EXPLORE_TOPICS_EN);
    let local = region_language(&locale.region)
        .and_then(topics_for_language)
        .filter(|local| *local != own);
    match local {
        None => *own,
        Some(local) => std::array::from_fn(|i| if i % 2 == 0 { own[i / 2] } else { local[i / 2] }),
    }
}

/// Small deterministic shuffle (xorshift), so a seed always gives the same order.
fn seeded_shuffle<T>(items: &mut [T], seed: u32) {
    let mut x = u64::from(seed).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for i in (1..items.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        items.swap(i, (x % (i as u64 + 1)) as usize);
    }
}

/// The queries one page of the feed is built from: up to two topics of the
/// user's own and one explore topic. See `pick_seed_queries`.
///
/// The user's topics come from, in this order: online videos they watched,
/// videos on this computer they watched, then the newest videos in their
/// library. So someone who has only ever played their own files, or not even
/// that yet, still gets a feed about what they keep.
fn build_seed_queries(db: &DbState, page_idx: u32, seed: u32) -> (Vec<String>, String) {
    let titles: Vec<String> = db
        .0
        .lock()
        .ok()
        .map(|conn| {
            let column = |sql: &str| -> Vec<String> {
                conn.prepare(sql)
                    .and_then(|mut stmt| {
                        stmt.query_map([], |r| r.get::<_, String>(0))
                            .map(|rows| rows.flatten().collect())
                    })
                    .unwrap_or_default()
            };
            let online = column("SELECT title FROM media_meta ORDER BY updated_at DESC LIMIT 30");
            let local_paths = column(
                "SELECT path FROM history WHERE path NOT LIKE 'http%' \
                 GROUP BY path ORDER BY MAX(watched_at) DESC LIMIT 30",
            )
            .into_iter()
            .chain(column(
                "SELECT path FROM probe_cache ORDER BY modified DESC LIMIT 60",
            ));
            online
                .into_iter()
                .chain(local_paths.filter_map(|p| local_video_title(&p)))
                .collect()
        })
        .unwrap_or_default();
    let topics = explore_topics(&current_locale());
    pick_seed_queries(&history_topics(&titles), &topics, page_idx, seed)
}

/// Words in file names that say nothing about what a video is about.
const FILE_NAME_NOISE: &[&str] = &[
    "vid",
    "video",
    "img",
    "mov",
    "clip",
    "screen",
    "recording",
    "record",
    "capture",
    "untitled",
    "new",
    "copy",
    "final",
    "edit",
    "export",
    "output",
    "download",
    "hd",
    "fhd",
    "uhd",
    "4k",
    "8k",
    "1080p",
    "720p",
    "480p",
    "360p",
    "2160p",
    "x264",
    "x265",
    "h264",
    "h265",
    "hevc",
    "av1",
    "web",
    "dl",
    "webrip",
    "bluray",
];

/// A topic-worthy title from a video file's name, e.g. `Son Tung MTP - Lac
/// Troi (Official MV).mp4` gives `Son Tung MTP Lac Troi Official MV`. Names
/// with fewer than two meaningful words (`VID_20240101_1234.mp4`) give none.
fn local_video_title(path: &str) -> Option<String> {
    // Either separator: the library may hold paths from Windows or not.
    let name = path.rsplit(['/', '\\']).next()?;
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let words: Vec<&str> = stem
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            w.chars().count() >= 2
                && w.chars().any(char::is_alphabetic)
                && !FILE_NAME_NOISE.contains(&w.to_lowercase().as_str())
        })
        .collect();
    (words.len() >= 2).then(|| words.join(" "))
}

/// Up to ten topics from the titles of what the user watched, newest first:
/// the first three words of each title, skipping a title that shares a word
/// with one already taken.
fn history_topics(titles: &[String]) -> Vec<String> {
    let mut topics = Vec::new();
    let mut seen_words = std::collections::HashSet::new();
    for title in titles {
        let words: Vec<String> = title
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 2)
            .take(3)
            .map(|w| w.to_lowercase())
            .collect();
        if words.is_empty() || words.iter().any(|w| seen_words.contains(w)) {
            continue;
        }
        seen_words.extend(words.iter().cloned());
        topics.push(words.join(" "));
        if topics.len() >= 10 {
            break;
        }
    }
    topics
}

/// Picks one page's queries. With a history: two of its topics, going round
/// them as the user scrolls, and one explore topic beside them. Without one
/// (someone new): three explore topics, shuffled by the seed so Refresh brings
/// others, and taken three at a time so the pages that follow do not repeat
/// them until every topic has had its turn.
fn pick_seed_queries(
    history: &[String],
    topics: &[&str; EXPLORE_TOPIC_COUNT],
    page_idx: u32,
    seed: u32,
) -> (Vec<String>, String) {
    let page_idx = page_idx as usize;
    if history.is_empty() {
        let mut order: Vec<&str> = topics.to_vec();
        seeded_shuffle(&mut order, seed);
        // 3 and 16 share no factor, so these steps reach every topic.
        let at = |i: usize| order[(page_idx * 3 + i) % order.len()].to_string();
        return (vec![at(0), at(1)], at(2));
    }
    let mut own = history.to_vec();
    if seed != 0 {
        seeded_shuffle(&mut own, seed);
    }
    let mut picked: Vec<String> = Vec::new();
    for i in 0..own.len().min(2) {
        let topic = own[(page_idx + i) % own.len()].clone();
        if !picked.contains(&topic) {
            picked.push(topic);
        }
    }
    (picked, topics[page_idx % topics.len()].to_string())
}

fn diversify_items(items: Vec<RemoteVideoItem>, max_per_uploader: usize) -> Vec<RemoteVideoItem> {
    let mut out = Vec::with_capacity(items.len());
    let mut uploader_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut seen_prefixes: std::collections::HashSet<String> = std::collections::HashSet::new();

    for item in items {
        let norm_prefix: String = item
            .title
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .take(18)
            .collect();
        if norm_prefix.len() >= 10 && !seen_prefixes.insert(norm_prefix) {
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
        out.push(item);
    }
    out
}

fn interleave_buckets(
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
fn same_link(a: &str, b: &str) -> bool {
    let norm = |u: &str| {
        u.trim()
            .to_lowercase()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("www.")
            .trim_end_matches('/')
            .to_string()
    };
    norm(a) == norm(b)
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
    let adapter = find_enabled_adapter(&app, &db, &url)
        .ok_or_else(|| "URL chưa khớp với plugin nào đang bật trong Extensions".to_string())?;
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
                return Err(FORBIDDEN_STREAM_ERR.to_string());
            }
            attempt += 1;
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

const FORBIDDEN_STREAM_ERR: &str = "Trang nguồn từ chối luồng phát (403) sau nhiều lần thử. \
Hãy thử lại sau ít phút hoặc cập nhật engine yt-dlp trong Extensions.";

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

#[tauri::command]
pub async fn plugin_download(
    app: AppHandle,
    db: State<'_, DbState>,
    url: String,
    dest_dir: String,
    title: Option<String>,
) -> Result<String, String> {
    let adapter = find_enabled_adapter(&app, &db, &url)
        .ok_or_else(|| "URL chưa khớp với plugin nào đang bật trong Extensions".to_string())?;
    let info = adapter.info();
    let cookies = get_plugin_cookies_browser(&db, &info.id);
    // A source with its own resolve() downloads with ffmpeg, without yt-dlp.
    if info.needs_engine {
        ensure_engine(&app).await?;
    }

    let app_handle = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let ctx = PluginContext {
            app: &app,
            ytdlp_bin: ytdlp_path(&app),
            cookies_browser: cookies,
            extra_args: Vec::new(),
            want: WantKind::Any,
            locale: current_locale(),
        };
        adapter.download(&ctx, &url, Path::new(&dest_dir), title.as_deref())
    })
    .await
    .map_err(|e| e.to_string())??;
    crate::db::record_managed_file(&app_handle, &res);
    Ok(res)
}

/// Leaves out the page itself from a list of videos.
fn without_page(url: &str, items: Vec<RemoteVideoItem>) -> Vec<RemoteVideoItem> {
    items
        .into_iter()
        .filter(|i| !same_link(&i.webpage_url, url))
        .collect()
}

fn uses_engine(info: &PluginInfo) -> bool {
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
    let adapter = find_enabled_adapter(&app, &db, &url)
        .ok_or_else(|| "URL chưa khớp với plugin nào đang bật trong Extensions".to_string())?;
    let info = adapter.info();
    if !info.capabilities.collections {
        return Err(format!("{} chưa mở được kênh hoặc playlist", info.name));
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
    fn finished_download_skips_parts_and_fragments() {
        let dir = std::env::temp_dir().join(format!("annntube-dl-test-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Sơn Tùng [id].f137.mp4"), vec![0u8; 900]).unwrap();
        std::fs::write(dir.join("Sơn Tùng [id].mp4.part"), vec![0u8; 800]).unwrap();
        assert_eq!(finished_file_in(&dir), None);
        std::fs::write(dir.join("Sơn Tùng [id].mp4"), vec![0u8; 500]).unwrap();
        assert_eq!(finished_file_in(&dir), Some(dir.join("Sơn Tùng [id].mp4")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_names_are_safe_templates() {
        assert_eq!(
            download_name_template(Some("P1: Tổ đội | kì quặc?")),
            "P1 Tổ đội kì quặc [%(id)s].%(ext)s"
        );
        assert_eq!(
            download_name_template(Some("100% vui")),
            "100%% vui [%(id)s].%(ext)s"
        );
        assert_eq!(
            download_name_template(Some(" ... ")),
            "%(title).120B [%(id)s].%(ext)s"
        );
        assert_eq!(
            download_name_template(None),
            "%(title).120B [%(id)s].%(ext)s"
        );
        let long = "a".repeat(300);
        assert!(download_name_template(Some(&long)).starts_with(&"a".repeat(100)));
    }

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
    fn extract_stream_urls_handles_split_and_single_streams() {
        let split = serde_json::json!({
            "requested_formats": [
                { "url": "https://cdn/v1080.mp4", "vcodec": "avc1", "acodec": "none" },
                { "url": "https://cdn/a128.m4a", "vcodec": "none", "acodec": "mp4a" }
            ]
        });
        assert_eq!(
            extract_stream_urls(&split),
            Some((
                "https://cdn/v1080.mp4".into(),
                Some("https://cdn/a128.m4a".into())
            ))
        );
        let audio_only = serde_json::json!({
            "requested_formats": [
                { "url": "https://cdn/track.m4a", "vcodec": "none", "acodec": "mp4a" }
            ]
        });
        assert_eq!(
            extract_stream_urls(&audio_only),
            Some(("https://cdn/track.m4a".into(), None))
        );
        let single = serde_json::json!({ "url": "https://cdn/combined.mp4" });
        assert_eq!(
            extract_stream_urls(&single),
            Some(("https://cdn/combined.mp4".into(), None))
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

    #[test]
    fn parse_percent_line_extracts_ytdlp_progress() {
        assert_eq!(
            parse_percent_line("[download]  42.5% of   12.34MiB at  2.10MiB/s ETA 00:03"),
            Some(42.5)
        );
        assert_eq!(
            parse_percent_line("[download] 100% of 10.00MiB"),
            Some(100.0)
        );
        assert_eq!(parse_percent_line("random output"), None);
    }

    #[test]
    fn cookies_browser_whitelist_blocks_invalid_inputs() {
        assert!(is_allowed_cookies_browser("chrome"));
        assert!(is_allowed_cookies_browser("Edge"));
        assert!(!is_allowed_cookies_browser("none"));
        assert!(!is_allowed_cookies_browser("chrome; rm -rf /"));
        assert!(!is_allowed_cookies_browser(""));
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
            details: Default::default(),
        };
        let input = vec![
            mk("1", "Red Bull x Music Festival 2026 Part 1", "Channel A"),
            mk("2", "Red Bull x Music Festival 2026 Part 2", "Channel B"), // duplicate prefix
            mk("3", "Acoustic Guitar Session Live", "Channel A"),
            mk("4", "Another Unique Video From A", "Channel A"), // exceeds max_per_uploader=2
            mk("5", "Space Science Documentary 4K", "Channel C"),
        ];
        let out = diversify_items(input, 2);
        let ids: Vec<&str> = out.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, vec!["1", "3", "5"]);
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
    fn a_new_user_gets_explore_topics_in_their_language() {
        let at = |lang: &str, region: &str| {
            explore_topics(&crate::platform::Locale {
                lang: lang.into(),
                region: region.into(),
            })
        };
        assert_eq!(at("vi", "VN"), EXPLORE_TOPICS_VI);
        assert_eq!(at("en", "US"), EXPLORE_TOPICS_EN);
        assert_eq!(at("ja", "JP"), EXPLORE_TOPICS_EN);
        // An English interface in Vietnam: both, alternating, none twice.
        let mixed = at("en", "VN");
        assert_eq!(
            &mixed[..4],
            &[
                EXPLORE_TOPICS_EN[0],
                EXPLORE_TOPICS_VI[0],
                EXPLORE_TOPICS_EN[1],
                EXPLORE_TOPICS_VI[1]
            ]
        );
        assert_eq!(
            mixed.iter().collect::<std::collections::HashSet<_>>().len(),
            EXPLORE_TOPIC_COUNT
        );
        let topics = &at("vi", "VN");

        // No history: every page still has three different queries.
        let (own, explore) = pick_seed_queries(&[], topics, 0, 42);
        assert_eq!(own.len(), 2);
        assert!(!explore.is_empty());
        assert!(own[0] != own[1] && !own.contains(&explore));

        // Scrolling goes through every topic before one comes back.
        let mut seen = std::collections::HashSet::new();
        for page in 0..6 {
            let (own, explore) = pick_seed_queries(&[], topics, page, 42);
            seen.extend(own);
            seen.insert(explore);
        }
        assert_eq!(seen.len(), EXPLORE_TOPIC_COUNT);

        // Another seed (Refresh) starts from other topics.
        assert_ne!(
            pick_seed_queries(&[], topics, 0, 42),
            pick_seed_queries(&[], topics, 0, 43)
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
    fn library_file_names_become_topics() {
        assert_eq!(
            local_video_title(r"D:\Videos\Son Tung MTP - Lac Troi (Official MV) 1080p.mp4")
                .as_deref(),
            Some("Son Tung MTP Lac Troi Official MV")
        );
        assert_eq!(
            local_video_title("/home/u/lofi_hip_hop_mix.mkv").as_deref(),
            Some("lofi hip hop mix")
        );
        for noise in [
            r"C:\DCIM\VID_20240101_123456.mp4",
            r"C:\Captures\Screen Recording 2024-05-01.mp4",
            "IMG_1234.mov",
            "untitled.mp4",
        ] {
            assert_eq!(local_video_title(noise), None, "{noise}");
        }
    }

    #[test]
    fn a_history_gives_its_own_topics() {
        let titles: Vec<String> = [
            "Lofi Hip Hop Radio - beats to relax",
            "lofi girl live",
            "Alan Walker - Faded",
            "#1",
        ]
        .iter()
        .map(|t| t.to_string())
        .collect();
        let history = history_topics(&titles);
        // "lofi girl live" shares "lofi" and "#1" has no word of two letters.
        assert_eq!(history, vec!["lofi hip hop", "alan walker faded"]);
        let (own, explore) = pick_seed_queries(&history, &EXPLORE_TOPICS_EN, 1, 0);
        assert_eq!(own, vec!["alan walker faded", "lofi hip hop"]);
        assert_eq!(explore, EXPLORE_TOPICS_EN[1]);
    }

    #[test]
    fn seeded_shuffle_is_stable_per_seed() {
        let base: Vec<u32> = (0..10).collect();
        let shuffled = |seed| {
            let mut v = base.clone();
            seeded_shuffle(&mut v, seed);
            v
        };
        assert_eq!(shuffled(7), shuffled(7));
        assert_ne!(shuffled(7), shuffled(8));
        let mut sorted = shuffled(7);
        sorted.sort();
        assert_eq!(sorted, base);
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
    fn ffmpeg_progress_and_file_names() {
        assert_eq!(ffmpeg_progress("out_time_us=5000000", 10.0), Some(50.0));
        assert_eq!(ffmpeg_progress("out_time_ms=20000000", 10.0), Some(99.0));
        assert_eq!(ffmpeg_progress("out_time_us=5000000", 0.0), None);
        assert_eq!(ffmpeg_progress("out_time_us=N/A", 10.0), None);
        assert_eq!(ffmpeg_progress("total_size=100", 10.0), None);
        assert_eq!(plain_file_name("  a/b: c?  ").as_deref(), Some("a b c"));
        assert_eq!(plain_file_name(" ... "), None);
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
    fn ytdlp_headers_keep_origin_and_credentials_only() {
        let v = serde_json::json!({"requested_formats": [{"http_headers": {
            "User-Agent": "UA", "Accept": "text/html", "Accept-Language": "en-us",
            "Sec-Fetch-Mode": "navigate", "Origin": "https://site.example", "X-Token": "t",
        }}]});
        let mut h = extract_stream_headers(&v);
        h.sort();
        assert_eq!(
            h,
            vec![
                ("Origin".to_string(), "https://site.example".to_string()),
                ("X-Token".to_string(), "t".to_string()),
            ]
        );
    }

    #[test]
    fn drm_keys_are_spotted_in_playlists() {
        assert!(playlist_has_drm("#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://drm\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n"));
        assert!(!playlist_has_drm(
            "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://a/key\"\n0.ts\n"
        ));
        assert!(is_drm_protected(
            &serde_json::json!({"requested_formats": [{"has_drm": true}]}),
            "https://a/v.mp4",
            None,
            None
        ));
        assert!(!is_drm_protected(
            &serde_json::json!({}),
            "https://a/v.mp4",
            None,
            None
        ));
    }

    #[test]
    fn audio_without_a_named_codec_is_kept() {
        let v = serde_json::json!({"requested_formats": [
            {"url": "https://cdn/v.m3u8", "vcodec": "avc1.64002a", "acodec": "none"},
            {"url": "https://cdn/a.m3u8", "vcodec": "none"},
        ]});
        let (video, audio) = extract_stream_urls(&v).unwrap();
        assert_eq!(video, "https://cdn/v.m3u8");
        assert_eq!(audio.as_deref(), Some("https://cdn/a.m3u8"));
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
    fn auto_update_picks_newer_allowed_extensions_only() {
        let m = |id: &str, version: &str, min_app: &str| -> registry::PluginManifest {
            serde_json::from_value(serde_json::json!({
                "id": id, "name": id, "version": version, "author": "me",
                "description": "x", "domains": ["example.com"], "min_app_version": min_app,
            }))
            .unwrap()
        };
        let installed = vec![
            m("aa", "1.0.0", "0.1.0"),
            m("bb", "1.0.0", "0.1.0"),
            m("cc", "1.0.0", "0.1.0"),
            m("dd", "2.0.0", "0.1.0"),
        ];
        let catalog = vec![
            m("aa", "1.1.0", "0.1.0"), // newer: updated
            m("bb", "1.1.0", "0.1.0"), // user turned it off
            m("cc", "1.1.0", "9.0.0"), // needs a newer app
            m("dd", "1.0.0", "0.1.0"), // older than installed
            m("ee", "1.0.0", "0.1.0"), // not installed
        ];
        let picked = pick_auto_updates(&installed, catalog, "0.1.0", |id| id != "bb");
        let ids: Vec<&str> = picked.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, vec!["aa"]);
    }

    #[test]
    fn updates_asking_for_more_access_wait_for_the_user() {
        let js = |version: &str, perms: &[&str], hosts: &[&str]| -> registry::PluginManifest {
            serde_json::from_value(serde_json::json!({
                "id": "jj", "name": "jj", "version": version, "author": "me",
                "description": "x", "domains": ["example.com"],
                "main_url": "https://example.com/main.js", "main_sha256": "a".repeat(64),
                "permissions": perms, "hosts": hosts,
            }))
            .unwrap()
        };
        let old = js("1.0.0", &["network"], &["api.example.com"]);
        assert!(!registry::widens_access(
            &old,
            &js("1.1.0", &["network"], &["api.example.com"])
        ));
        assert!(!registry::widens_access(&old, &js("1.1.0", &[], &[])));
        assert!(registry::widens_access(
            &old,
            &js("1.1.0", &["network", "storage"], &["api.example.com"])
        ));
        assert!(registry::widens_access(
            &old,
            &js("1.1.0", &["network"], &["evil.com"])
        ));
        let mut plain = js("1.0.0", &[], &[]);
        plain.main_url = None;
        plain.main_sha256 = None;
        assert!(registry::widens_access(&plain, &js("1.1.0", &[], &[])));
        let picked = pick_auto_updates(
            std::slice::from_ref(&old),
            vec![js("1.1.0", &["network"], &["evil.com"])],
            "0.1.0",
            |_| true,
        );
        assert!(picked.is_empty());
    }

    #[test]
    fn registry_needs_https_off_this_machine() {
        let err = registry::fetch_remote_registry("http://example.com/registry.json").unwrap_err();
        assert!(err.contains("https"), "{err}");
    }
}
