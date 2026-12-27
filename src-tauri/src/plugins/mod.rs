pub mod details;

pub mod headers;

pub mod js;
pub mod jsutil;
pub mod settings;

pub mod providers;

pub mod registry;

mod account;
mod collections;
pub mod decor;
mod dlsize;
mod download;
mod engine;
mod engine_temp;
mod feed;
mod follows;
mod hidden;
pub mod logs;
mod manage;
mod play;
mod signin;
mod source_taste;
pub mod subtitle_style;
mod suggest;
mod titles;
mod topics;
mod ytdlp;

mod bandit;
mod rank;

pub use bandit::{credit_recommendation, credit_watching};
pub use collections::*;
pub use download::*;
pub use engine::*;
use engine_temp::engine_cmd;
pub use engine_temp::prepare_engine_temp;
pub use feed::*;
pub use follows::*;
pub use hidden::*;
pub use manage::*;
pub use play::*;
pub use signin::*;
pub use suggest::*;
use topics::*;
pub use ytdlp::*;

use crate::db::DbState;

use crate::utils::{
    ffmpeg_path, kill_tree, now_ms, own_group, run_output_with_timeout, silent_cmd,
};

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
    /// Has recommendations of its own (`SourcePlugin::feed`). Where it has,
    /// and what they need is there (see `feed_login`), the feed takes them
    /// instead of asking the source for what the app picked.
    #[serde(default)]
    pub feed: bool,
    /// Its feed needs the user signed in (see `feed::own_feed_ready`).
    #[serde(default)]
    pub feed_login: bool,
    /// Its related videos are its own list, not a search for the title, so
    /// the app asks it for videos like the ones the user watched.
    #[serde(default)]
    pub own_related: bool,
    /// Offers words to search for while the user types (`SourcePlugin::suggest`).
    #[serde(default)]
    pub suggest: bool,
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
    /// A channel's link as its videos give it, when `url` is another to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_url: Option<String>,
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
    /// How many entries this page of the list has, those left out of `items` too.
    #[serde(skip)]
    pub listed: usize,
    /// Whether another page follows; the app works it out from the rest.
    pub has_more: bool,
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
    /// What the user can set for the extension (see `settings`).
    #[serde(default)]
    pub settings: Vec<settings::SettingField>,
    pub min_app_version: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub license: String,
    pub homepage: Option<String>,
    pub kind: String,
    pub description: String,
    /// See `PluginManifest::description_i18n`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub description_i18n: std::collections::BTreeMap<String, String>,
    pub tags: Vec<String>,
    pub media_types: Vec<String>,
    pub color_scheme: Option<String>,
    pub domains: Vec<String>,
    pub login_url: Option<String>,
    /// See `PluginManifest::login_cookie`.
    pub login_cookie: Option<String>,
    pub icon_svg: Option<String>,
    pub readme: Option<String>,
    pub changelog: Option<String>,
    pub theme_vars: Option<std::collections::HashMap<String, String>>,
    /// See `PluginManifest::decor`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decor: Option<decor::ThemeDecor>,
    /// See `PluginManifest::subtitle_style`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_style: Option<subtitle_style::SubtitleStyle>,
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
    /// See `registry::PluginManifest::canonical_url_rules`.
    #[serde(default)]
    pub canonical_url_rules: Vec<registry::UrlRule>,
    pub capabilities: PluginCapabilities,
}

#[derive(Serialize, Clone, Debug)]
pub struct EngineStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub path: String,
}

/// Unified media item returned by any source adapter (ready for UI & future AI ranking).
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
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
    /// How a recommendation was found, for ranking it; set by the app, never
    /// read from an extension nor sent to the interface.
    #[serde(skip)]
    pub origin: Option<RecOrigin>,
    #[serde(flatten)]
    pub details: details::MediaDetails,
}

/// How a recommendation was found.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RecOrigin {
    /// The source's own recommendations.
    Feed,
    /// New from a channel or list the user follows in the app.
    Followed,
    /// The source's videos like one the user watched, at this link.
    Follow(String),
    /// A search for one of the user's topics.
    Topic(String),
    /// A search for an explore topic, outside what the user watches.
    Explore(String),
}

/// A query the app asks a source to recommend from, and the page of its
/// results to start at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecQuery {
    pub text: String,
    pub offset: u32,
    /// An explore topic rather than one of the user's.
    pub explore: bool,
}

/// What the app hands a source to recommend from, when the source has no
/// recommendations of its own to give: what it gathered from the history,
/// never the history itself.
#[derive(Clone, Debug, Default)]
pub struct RecRequest {
    /// Topics to search, the user's and explore ones.
    pub queries: Vec<RecQuery>,
    /// Videos of this source the user really watched (link, title), to list
    /// more like.
    pub follow: Vec<(String, String)>,
    /// About how many videos the page needs.
    pub limit: u32,
}

/// One page of a source's own recommendations, and where the next one starts
/// (none at the end).
#[derive(Default, Debug)]
pub struct FeedPage {
    pub items: Vec<RemoteVideoItem>,
    pub cursor: Option<String>,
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

/// Past this nothing is a Short, whatever its link or its source says: some
/// sites give an hour of video the link of a Short.
pub const LONGEST_SHORT_SECONDS: u32 = 600;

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

/// Whether a source with these `media_types` has nothing but Shorts.
pub fn only_shorts(media_types: &[String]) -> bool {
    !media_types.is_empty() && media_types.iter().all(|m| m == "short")
}

/// Each installed source's Shorts rules: (Shorts only, markers), by id.
pub fn short_rules(app: &AppHandle) -> std::collections::HashMap<String, (bool, ShortMarkers)> {
    all_adapters(app)
        .iter()
        .map(|a| {
            let info = a.info();
            (
                info.id.clone(),
                (only_shorts(&info.media_types), ShortMarkers::of(&info)),
            )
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
/// Short length (62 s unless it says otherwise), or what its extension marks;
/// but nothing known to be longer than `LONGEST_SHORT_SECONDS`.
pub fn classify_media_kind(
    url: &str,
    title: &str,
    duration: f64,
    short_only: bool,
    markers: &ShortMarkers,
) -> String {
    if duration > LONGEST_SHORT_SECONDS as f64 {
        return "video".into();
    }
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

#[derive(Clone)]
pub struct PluginContext<'a> {
    pub app: &'a AppHandle,
    pub ytdlp_bin: PathBuf,
    pub cookies: Cookies,
    /// Extra yt-dlp options for this attempt (see `ResolvePolicy`).
    pub extra_args: Vec<String>,
    /// The page the link is asked from, for sites that check it.
    pub referer: Option<String>,
    /// What a search or recommendation is for.
    pub want: WantKind,
    /// The user's language and region, for sources that tailor results to
    /// them (see `current_locale`).
    pub locale: crate::platform::Locale,
}

impl<'a> PluginContext<'a> {
    /// For a search of anything, in the user's language.
    pub fn new(app: &'a AppHandle, ytdlp_bin: PathBuf, cookies: Cookies) -> Self {
        PluginContext {
            app,
            ytdlp_bin,
            cookies,
            extra_args: Vec::new(),
            referer: None,
            want: WantKind::Any,
            locale: current_locale(),
        }
    }

    pub fn wanting(mut self, want: WantKind) -> Self {
        self.want = want;
        self
    }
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
        headers::host_allowed(&host, &self.info().domains)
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

    /// Words to search for that go on from what the user typed so far.
    fn suggest(
        &self,
        _ctx: &PluginContext<'_>,
        _query: &str,
        _limit: u32,
    ) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    /// Videos to recommend from what the app gathered (`req`). By default a
    /// search for each topic and the source's related videos for each video
    /// to follow (see `default_recommend`).
    fn recommend(
        &self,
        ctx: &PluginContext<'_>,
        req: &RecRequest,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        default_recommend(self, ctx, req)
    }

    fn resolve(&self, ctx: &PluginContext<'_>, url: &str) -> Result<RemoteStreamInfo, String> {
        default_ytdlp_resolve(ctx, &self.info().id, url, None, &[])
    }

    /// The source's own recommendations, `limit` from `cursor` (none: the
    /// start). By default it has none.
    fn feed(
        &self,
        _ctx: &PluginContext<'_>,
        _limit: u32,
        _cursor: Option<&str>,
    ) -> Result<FeedPage, String> {
        Ok(FeedPage::default())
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
    let installed = registry::load_installed_manifests_from(&dir);
    titles::know_sources(
        installed
            .iter()
            .filter(|m| m.kind == "source")
            .map(|m| m.name.as_str()),
    );
    for manifest in installed {
        list.extend(registry::load_adapter(&dir, manifest));
    }
    list
}

/// The script of an installed captions extension that is turned on.
pub fn caption_script(app: &AppHandle, db: &DbState, id: &str) -> Result<js::JsScript, String> {
    let dir = registry::plugins_dir(app);
    registry::load_installed_manifests_from(&dir)
        .into_iter()
        .find(|m| m.kind == "captions" && m.id == id && m.supports_current_platform())
        .filter(|m| get_plugin_enabled(db, &m.id, true))
        .and_then(|m| registry::load_script(&dir, &m))
        .ok_or_else(|| err!("ext.notInstalled"))
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    let u = url.trim();
    if !u.starts_with("https://")
        || u.len() > 2048
        || u.chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"')
    {
        return Err(err!("login.badUrl"));
    }
    crate::platform::open_url(&app, u)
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
                description_i18n: Default::default(),
                tags: vec![],
                media_types: vec!["video".into()],
                color_scheme: None,
                domains: vec!["youtube.com".into(), "youtu.be".into()],
                search_prefix: Some("ytsearch".into()),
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
                main_url: None,
                main_sha256: None,
                permissions: vec![],
                feed_needs_login: false,
                hosts: vec![],
                platforms: vec![],
                settings: vec![],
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
                canonical_url_rules: vec![],
                channel_url_rules: vec![],
            },
        };
        assert!(sample.matches_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));
        assert!(sample.matches_url("https://youtu.be/dQw4w9WgXcQ"));
        assert!(!sample.matches_url("https://evil.com/?r=youtube.com"));
        assert!(!sample.matches_url("https://my-youtube.com/watch?v=1"));
        assert!(!sample.matches_url("D:\\videos\\ep1.mp4"));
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
}
