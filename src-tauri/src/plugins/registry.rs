use super::{PluginCapabilities, PluginContext, PluginInfo, RemoteVideoItem, SourcePlugin};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

pub const DEFAULT_REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/HaianCao/annntube-extensions/main/registry.json";

fn default_schema_version() -> u32 {
    1
}

fn default_min_app_version() -> String {
    "0.1.0".into()
}

fn default_license() -> String {
    "GPL-3.0".into()
}

fn default_kind() -> String {
    "source".into()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PluginManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default = "default_min_app_version")]
    pub min_app_version: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    #[serde(default = "default_license")]
    pub license: String,
    #[serde(default)]
    pub homepage: Option<String>,
    pub description: String,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub media_types: Vec<String>,
    #[serde(default)]
    pub color_scheme: Option<String>,
    pub domains: Vec<String>,
    pub search_prefix: Option<String>,
    #[serde(default)]
    pub login_url: Option<String>,
    #[serde(default)]
    pub icon_svg: Option<String>,
    #[serde(default)]
    pub readme: Option<String>,
    #[serde(default)]
    pub changelog: Option<String>,
    #[serde(default)]
    pub theme_vars: Option<HashMap<String, String>>,
    #[serde(default)]
    pub locale_code: Option<String>,
    #[serde(default)]
    pub locale_name: Option<String>,
    #[serde(default)]
    pub locale_dict: Option<HashMap<String, String>>,
    /// JS plugins: where to download the script from.
    #[serde(default)]
    pub main_url: Option<String>,
    /// JS plugins: SHA-256 (hex) of the script, checked before install.
    #[serde(default)]
    pub main_sha256: Option<String>,
    /// JS plugins: `network`, `storage`.
    #[serde(default)]
    pub permissions: Vec<String>,
    /// JS plugins: extra hosts (APIs, CDNs) reachable with `network`, besides `domains`.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// `desktop`, `mobile`; empty means every platform.
    #[serde(default)]
    pub platforms: Vec<String>,
    /// How the app drives yt-dlp for this source. Everything a site needs that
    /// differs from plain yt-dlp lives here, so the app itself stays generic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ytdlp: Option<YtdlpOptions>,
    /// Rules that turn a thumbnail URL into a smaller one for cards.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub card_thumbnail_rules: Vec<ThumbnailRule>,
    /// Added to a search to find this site's Shorts, e.g. `" #shorts"`. Without
    /// it no separate Shorts search is made; Shorts still come from the normal
    /// results (by duration or the markers below).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_search_suffix: Option<String>,
    /// A link containing one of these is a Short, e.g. `"/shorts/"`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub short_url_contains: Vec<String>,
    /// A title containing one of these (any case) is a Short, e.g. `"#shorts"`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub short_title_contains: Vec<String>,
    /// A link containing one of these is a channel page, e.g. `"/@"`; the app
    /// opens it as a list of the channel's videos.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channel_url_contains: Vec<String>,
    /// A link containing one of these is a playlist page, e.g. `"/playlist?"`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub playlist_url_contains: Vec<String>,
    /// A link containing one of these is a series page (a show's or film
    /// series' episodes, maybe in seasons), e.g. `"/series/"`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub series_url_contains: Vec<String>,
    /// How long a Short may be here, in seconds (1–600, default 62). A source
    /// whose `media_types` leaves out "short" has no Shorts by length at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_max_seconds: Option<u32>,
    /// Headers the proxy adds when fetching this source's streams, for sites
    /// that check `Origin`, a cookie or a key (see `super::headers`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub stream_headers: std::collections::BTreeMap<String, String>,
}

/// Site-specific yt-dlp settings declared by a source extension.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct YtdlpOptions {
    /// How many times a link the site refuses (403) is resolved before giving
    /// up; 1 (the default) takes the first answer without checking it.
    #[serde(default)]
    pub resolve_attempts: Option<u32>,
    /// A page that lists only Shorts, searched when the app asks for Shorts,
    /// e.g. `https://www.youtube.com/hashtag/{hashtag}/shorts`. `{query}` is
    /// the search text; `{hashtag}` is it as one hashtag (letters and digits).
    /// Everything found there is a Short. When it finds nothing, the search
    /// falls back to `short_search_suffix`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shorts_url_template: Option<String>,
    /// How many `{hashtag}` pages to try for one topic (1–6, default 1): the
    /// whole topic, then each two neighbouring words, then single words
    /// (longest first), stopping at the first page with Shorts. Topics are
    /// often a few words of a title, which together are rarely a real hashtag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shorts_hashtag_tries: Option<u32>,
    /// Added to a channel's link to reach the page listing its videos, e.g.
    /// `"/videos"` where the channel's own page only lists its tabs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_url_suffix: Option<String>,
    /// A yt-dlp format selector replacing the app's own (`STREAM_FORMAT`),
    /// for sites whose usual pick does not play.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// yt-dlp options added on every other attempt, for sites where one of
    /// two extraction paths gives links the site refuses. Only options in
    /// `ALLOWED_RETRY_ARGS`.
    #[serde(default)]
    pub retry_args: Vec<String>,
    /// Link to a result when yt-dlp gives only its id, e.g.
    /// `https://www.example.com/watch?v={id}`.
    #[serde(default)]
    pub watch_url_template: Option<String>,
    /// Thumbnail of a result when yt-dlp gives none, with `{id}` as above.
    #[serde(default)]
    pub thumbnail_template: Option<String>,
    /// Search results from these yt-dlp extractors (`ie_key`) are left out,
    /// e.g. channel or playlist pages.
    #[serde(default)]
    pub skip_extractors: Vec<String>,
    /// Search results whose link contains one of these are left out.
    #[serde(default)]
    pub skip_url_contains: Vec<String>,
    /// Pages that list channels, playlists or series for a search, e.g.
    /// YouTube's results filtered to playlists. Every entry found there is
    /// one of `kind`, unless its link says otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collection_search: Vec<CollectionSearch>,
    /// yt-dlp `--extractor-args` that tailor listings to the user, with
    /// `{lang}` (`vi`) and `{region}` (`VN`), e.g. `youtube:lang={lang}`.
    /// Left out when a value it uses is unknown. Only letters, digits and
    /// `_:=,;.-` besides the placeholders (`validate_locale_extractor_args`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale_extractor_args: Option<String>,
}

/// One `ytdlp.collection_search` page: `url_template` has `{query}`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CollectionSearch {
    pub kind: String,
    pub url_template: String,
}

/// Rewrites a thumbnail URL: `pattern` is a regular expression and
/// `replace` may use `$1`... for its groups. Applied by the interface.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ThumbnailRule {
    pub pattern: String,
    pub replace: String,
    /// Also rewrite thumbnails of Shorts (portrait images); off by default.
    #[serde(default)]
    pub shorts: bool,
}

/// yt-dlp options an extension may ask for on retries. Kept to options that
/// only change how a site is read, never where files go or what runs.
pub const ALLOWED_RETRY_ARGS: &[&str] = &[
    "--no-js-runtimes",
    "--force-ipv4",
    "--force-ipv6",
    "--no-cache-dir",
];

const MAX_RESOLVE_ATTEMPTS: u32 = 5;

/// Whether a theme value can only change how things look: no function that
/// loads something (`url()`, `image-set()`, …) and no backslash escape that
/// could spell one, since the app may fetch images from any https host.
pub(crate) fn is_safe_theme_value(v: &str) -> bool {
    if v.is_empty()
        || v.len() > 64
        || v.chars()
            .any(|c| matches!(c, ';' | '{' | '}' | '<' | '>' | '\\'))
    {
        return false;
    }
    let lower = v.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(i) = rest.find('(') {
        let name = rest[..i].trim_end();
        let name = name
            .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .next()
            .unwrap_or("");
        if ["url", "image", "image-set", "cross-fade", "element", "src"]
            .iter()
            .any(|f| name == *f || name.ends_with(&format!("-{f}")))
        {
            return false;
        }
        rest = &rest[i + 1..];
    }
    true
}

/// Checks `ytdlp.locale_extractor_args`: one `extractor:key=value` setting
/// that uses `{lang}` or `{region}`, and nothing yt-dlp could read as another
/// option or a file.
pub fn validate_locale_extractor_args(t: &str) -> Result<(), String> {
    let plain = t.replace("{lang}", "").replace("{region}", "");
    let ok_char = |c: char| c.is_ascii_alphanumeric() || "_:=,;.-".contains(c);
    let well_formed = t.len() <= 120
        && !t.starts_with('-')
        && t.split_once(':').is_some_and(|(ie, rest)| {
            !ie.is_empty()
                && ie.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && rest.contains('=')
        });
    if !well_formed || !plain.chars().all(ok_char) || plain.len() == t.len() {
        return Err(format!(
            "locale_extractor_args không hợp lệ: '{t}' (dạng extractor:khoá={{lang}})"
        ));
    }
    Ok(())
}

impl YtdlpOptions {
    /// The `--extractor-args` value for `locale`, if the extension asks for
    /// one and every value it uses is known.
    pub fn locale_extractor_args(&self, locale: &crate::platform::Locale) -> Option<String> {
        let t = self.locale_extractor_args.as_deref()?;
        if (t.contains("{lang}") && locale.lang.is_empty())
            || (t.contains("{region}") && locale.region.is_empty())
        {
            return None;
        }
        Some(
            t.replace("{lang}", &locale.lang)
                .replace("{region}", &locale.region),
        )
    }

    /// Two by default: a link the site refuses right away is fetched once more.
    pub fn resolve_attempts(&self) -> u32 {
        self.resolve_attempts
            .unwrap_or(2)
            .clamp(1, MAX_RESOLVE_ATTEMPTS)
    }
}

/// How this source marks its Shorts (see `classify_media_kind`).
pub fn short_markers(m: &PluginManifest) -> super::ShortMarkers {
    super::ShortMarkers {
        url_contains: m.short_url_contains.clone(),
        title_contains: m.short_title_contains.clone(),
        max_seconds: super::short_max_seconds(&m.media_types, m.short_max_seconds),
    }
}

/// Fills `{id}` in a template; None when the id has characters a link should
/// not get from it.
pub fn fill_id_template(template: &str, id: &str) -> Option<String> {
    let safe = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    safe.then(|| template.replace("{id}", id))
}

impl PluginManifest {
    pub fn is_js(&self) -> bool {
        self.main_url.is_some()
    }

    pub fn supports_current_platform(&self) -> bool {
        let current = if crate::platform::capabilities().desktop {
            "desktop"
        } else {
            "mobile"
        };
        self.platforms.is_empty() || self.platforms.iter().any(|p| p == current)
    }
}

/// Builds the UI-facing info shared by every manifest-backed adapter.
pub fn manifest_info(m: &PluginManifest) -> PluginInfo {
    PluginInfo {
        schema_version: m.schema_version,
        min_app_version: m.min_app_version.clone(),
        id: m.id.clone(),
        name: m.name.clone(),
        version: m.version.clone(),
        author: m.author.clone(),
        license: m.license.clone(),
        homepage: m.homepage.clone(),
        kind: m.kind.clone(),
        description: m.description.clone(),
        tags: m.tags.clone(),
        media_types: m.media_types.clone(),
        color_scheme: m.color_scheme.clone(),
        domains: m.domains.clone(),
        login_url: m.login_url.clone(),
        icon_svg: m.icon_svg.clone(),
        readme: m.readme.clone(),
        changelog: m.changelog.clone(),
        theme_vars: m.theme_vars.clone(),
        locale_code: m.locale_code.clone(),
        locale_name: m.locale_name.clone(),
        locale_dict: m.locale_dict.clone(),
        enabled: true,
        runtime: if m.kind == "source" { "ytdlp" } else { "none" }.into(),
        needs_engine: m.kind == "source",
        permissions: m.permissions.clone(),
        hosts: m.hosts.clone(),
        card_thumbnail_rules: m.card_thumbnail_rules.clone(),
        short_search_suffix: m.short_search_suffix.clone(),
        short_url_contains: m.short_url_contains.clone(),
        short_title_contains: m.short_title_contains.clone(),
        channel_url_contains: m.channel_url_contains.clone(),
        playlist_url_contains: m.playlist_url_contains.clone(),
        series_url_contains: m.series_url_contains.clone(),
        short_max_seconds: m.short_max_seconds,
        capabilities: PluginCapabilities {
            search: m.kind == "source" && m.search_prefix.is_some(),
            recommend: m.kind == "source" && m.search_prefix.is_some(),
            resolve: m.kind == "source",
            download: m.kind == "source",
            shorts: m.kind == "source"
                && m.search_prefix.is_some()
                && (m.short_search_suffix.is_some()
                    || m.ytdlp
                        .as_ref()
                        .is_some_and(|o| o.shorts_url_template.is_some())),
            related: m.kind == "source" && m.search_prefix.is_some(),
            // yt-dlp lists any channel or playlist page of a site it knows.
            collections: m.kind == "source",
            collection_search: m.kind == "source"
                && m.ytdlp
                    .as_ref()
                    .is_some_and(|o| !o.collection_search.is_empty()),
        },
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct MarketplaceItem {
    #[serde(flatten)]
    pub manifest: PluginManifest,
    pub installed: bool,
    pub installed_version: Option<String>,
    pub has_update: bool,
    /// The update reaches further than the installed version (see
    /// `widens_access`), so it is not installed automatically.
    pub update_needs_review: bool,
    /// False when the plugin does not run on this platform.
    pub compatible: bool,
}

/// Whether `new` may reach more than `old`: it turns into a script plugin, or
/// asks for a permission, host or domain the installed version does not have.
/// Such an update waits for the user to install it by hand.
pub fn widens_access(old: &PluginManifest, new: &PluginManifest) -> bool {
    if !new.is_js() {
        return false;
    }
    let more = |a: &[String], b: &[String]| b.iter().any(|x| !a.contains(x));
    !old.is_js()
        || more(&old.permissions, &new.permissions)
        || more(&old.hosts, &new.hosts)
        || more(&old.domains, &new.domains)
}

pub struct DynamicYtdlpAdapter {
    pub manifest: PluginManifest,
}

impl SourcePlugin for DynamicYtdlpAdapter {
    fn info(&self) -> PluginInfo {
        manifest_info(&self.manifest)
    }

    fn search(
        &self,
        ctx: &PluginContext<'_>,
        query: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        let Some(prefix) = &self.manifest.search_prefix else {
            return Ok(Vec::new());
        };
        let short_only = !self.manifest.media_types.is_empty()
            && self.manifest.media_types.iter().all(|m| m == "short");
        let opts = self.manifest.ytdlp.clone().unwrap_or_default();
        let markers = short_markers(&self.manifest);
        let run = |target: &str, all_short: bool| {
            super::providers::ytdlp_search(
                ctx,
                &self.manifest.id,
                &self.manifest.name,
                &opts,
                &markers,
                target,
                limit,
                offset,
                short_only || all_short,
            )
        };
        let end = offset.saturating_add(limit);
        let by_prefix = |q: &str| format!("{prefix}{end}:{q}");
        if ctx.want != super::WantKind::Short {
            return run(&by_prefix(query), false);
        }
        // Shorts: the extension's Shorts-only pages first (one after another,
        // up to its tries), then its Shorts search.
        if let Some(t) = opts.shorts_url_template.as_deref() {
            let tries = opts.shorts_hashtag_tries.unwrap_or(1);
            for url in shorts_page_links(t, query, tries) {
                let found = run(&url, true).unwrap_or_default();
                if !found.is_empty() {
                    return Ok(found);
                }
            }
        }
        let q = match &self.manifest.short_search_suffix {
            Some(sfx) if !query.to_lowercase().contains(&sfx.trim().to_lowercase()) => {
                format!("{query}{sfx}")
            }
            _ => query.to_string(),
        };
        run(&by_prefix(&q), false)
    }

    fn resolve(
        &self,
        ctx: &super::PluginContext<'_>,
        url: &str,
    ) -> Result<super::RemoteStreamInfo, String> {
        let format = self
            .manifest
            .ytdlp
            .as_ref()
            .and_then(|o| o.format.as_deref());
        let mut info = super::default_ytdlp_resolve(ctx, &self.manifest.id, url, format)?;
        info.stream_headers = with_manifest_headers(&self.manifest, info.stream_headers);
        Ok(info)
    }

    fn collection(
        &self,
        ctx: &PluginContext<'_>,
        url: &str,
        kind: super::CollectionKind,
        limit: u32,
        offset: u32,
    ) -> Result<super::RemoteCollection, String> {
        let mut opts = self.manifest.ytdlp.clone().unwrap_or_default();
        // What search leaves out (a channel's playlists, a series' seasons)
        // belongs in a list: such entries open as collections.
        opts.skip_extractors.clear();
        opts.skip_url_contains.clear();
        let target = match (kind, opts.channel_url_suffix.as_deref()) {
            (super::CollectionKind::Channel, Some(sfx)) => {
                let base = url
                    .split(['?', '#'])
                    .next()
                    .unwrap_or(url)
                    .trim_end_matches('/');
                if base.ends_with(sfx) {
                    base.to_string()
                } else {
                    format!("{base}{sfx}")
                }
            }
            _ => url.to_string(),
        };
        let short_only = !self.manifest.media_types.is_empty()
            && self.manifest.media_types.iter().all(|m| m == "short");
        let (mut items, title) = super::providers::ytdlp_list(
            ctx,
            &self.manifest.id,
            &self.manifest.name,
            &opts,
            &short_markers(&self.manifest),
            &target,
            limit,
            offset,
            short_only,
        )?;
        let mut title = title.unwrap_or_default();
        if kind == super::CollectionKind::Channel {
            // yt-dlp names the page "<channel> - <tab>"; the tab is the suffix's.
            if let Some(tab) = opts
                .channel_url_suffix
                .as_deref()
                .map(|s| s.trim_matches('/'))
            {
                let tail = format!(" - {}", tab.to_lowercase());
                if !tab.is_empty() && title.to_lowercase().ends_with(&tail) {
                    title.truncate(title.len() - tail.len());
                }
            }
            // A channel's page leaves out who uploaded each video: the channel did.
            if !title.is_empty() {
                for it in items.iter_mut().filter(|i| i.uploader.is_none()) {
                    it.uploader = Some(title.clone());
                }
            }
        }
        Ok(super::RemoteCollection {
            title,
            items,
            ..Default::default()
        })
    }

    fn search_collections(
        &self,
        ctx: &PluginContext<'_>,
        query: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        let mut opts = self.manifest.ytdlp.clone().unwrap_or_default();
        let pages = std::mem::take(&mut opts.collection_search);
        opts.skip_extractors.clear();
        opts.skip_url_contains.clear();
        let q = query.trim();
        if q.is_empty() || pages.is_empty() {
            return Ok(Vec::new());
        }
        let enc = percent_encoding::utf8_percent_encode(q, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
        let per = (limit / pages.len() as u32).max(1);
        let mut out = Vec::new();
        let mut first_err = None;
        for page in &pages {
            let url = page.url_template.replace("{query}", &enc);
            match super::providers::ytdlp_list(
                ctx,
                &self.manifest.id,
                &self.manifest.name,
                &opts,
                &super::ShortMarkers::default(),
                &url,
                per,
                offset,
                false,
            ) {
                Ok((items, _)) => out.extend(items.into_iter().map(|mut it| {
                    it.media_kind = "collection".into();
                    it.collection_kind = Some(page.kind.clone());
                    it.duration = 0.0;
                    it
                })),
                Err(e) => first_err = first_err.or(Some(e)),
            }
        }
        match first_err {
            Some(e) if out.is_empty() => Err(e),
            _ => Ok(out),
        }
    }

    fn resolve_policy(&self) -> super::ResolvePolicy {
        let opts = self.manifest.ytdlp.clone().unwrap_or_default();
        super::ResolvePolicy {
            attempts: opts.resolve_attempts(),
            retry_args: opts.retry_args,
        }
    }
}

/// The manifest's `stream_headers` first, then `found` (from yt-dlp or the
/// script), which wins for a header both name.
pub fn with_manifest_headers(
    m: &PluginManifest,
    found: Vec<(String, String)>,
) -> Vec<(String, String)> {
    super::headers::clean(
        m.stream_headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .chain(found),
    )
}

pub fn is_valid_plugin_id(id: &str) -> bool {
    let id = id.trim();
    id.len() >= 2
        && id.len() <= 32
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

pub fn validate_manifest(m: &PluginManifest) -> Result<(), String> {
    let id = m.id.trim();
    if !is_valid_plugin_id(id) {
        return Err("ID plugin phải dài 2–32 ký tự (chỉ gồm a-z, 0-9, -, _)".into());
    }
    if id == "local" {
        return Err("ID 'local' trùng với plugin mặc định của hệ thống".into());
    }
    if m.name.trim().is_empty() || m.name.len() > 48 {
        return Err("Tên plugin không hợp lệ (1–48 ký tự)".into());
    }
    if m.version.trim().is_empty() || m.version.len() > 20 {
        return Err("Phiên bản plugin không hợp lệ".into());
    }
    if m.author.trim().is_empty() || m.author.len() > 48 {
        return Err("Thiếu tên tác giả plugin".into());
    }
    if m.description.trim().is_empty() || m.description.len() > 200 {
        return Err("Mô tả plugin không hợp lệ (1–200 ký tự)".into());
    }
    if !matches!(m.kind.as_str(), "source" | "theme" | "language") {
        return Err("Loại plugin không hợp lệ (chỉ hỗ trợ source, theme, language)".into());
    }
    if m.kind == "source" && (m.domains.is_empty() || m.domains.len() > 10) {
        return Err("Plugin nguồn phát phải khai báo 1–10 tên miền hợp lệ".into());
    }
    for d in &m.domains {
        let dl = d.trim();
        if dl.len() < 3
            || !dl.contains('.')
            || dl.contains('/')
            || dl.contains(':')
            || !dl
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
        {
            return Err(format!("Tên miền không hợp lệ: '{d}'"));
        }
    }
    if let Some(prefix) = &m.search_prefix {
        if prefix.len() < 2
            || prefix.len() > 24
            || !prefix
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return Err("search_prefix chỉ được chứa chữ thường, số và dấu _".into());
        }
    }
    if let Some(url) = &m.login_url {
        let u = url.trim();
        if !u.starts_with("https://")
            || u.len() > 200
            || u.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err("login_url phải bắt đầu bằng https:// và hợp lệ".into());
        }
    }
    if let Some(vars) = &m.theme_vars {
        for (k, v) in vars {
            if !k.starts_with("--")
                || k.len() < 4
                || k.len() > 34
                || !k[2..]
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            {
                return Err(format!("Biến CSS không hợp lệ: '{k}'"));
            }
            if !is_safe_theme_value(v) {
                return Err(format!("Giá trị biến CSS không hợp lệ cho '{k}'"));
            }
        }
    }
    validate_js_fields(m)?;
    validate_ytdlp_options(m)?;
    validate_thumbnail_rules(&m.card_thumbnail_rules)?;
    validate_short_fields(m)?;
    if !m.stream_headers.is_empty() && m.kind != "source" {
        return Err("stream_headers chỉ dùng cho plugin nguồn phát".into());
    }
    super::headers::validate(&m.stream_headers)?;
    if let Some(svg) = &m.icon_svg {
        let trimmed = svg.trim();
        let lower = trimmed.to_lowercase();
        if !trimmed.starts_with("<svg")
            || trimmed.len() > 8192
            || lower.contains("<script")
            || lower.contains("javascript:")
            || lower.contains("foreignobject")
        {
            return Err("icon_svg không hợp lệ hoặc không an toàn".into());
        }
    }
    Ok(())
}

fn is_short_token(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// A template must be an https link with `{id}` and no other placeholder.
/// An https link with `{query}` or `{hashtag}` and no other placeholder.
fn validate_query_template(t: &str) -> Result<reqwest::Url, String> {
    let err = || "shorts_url_template phải là link https:// có {query} hoặc {hashtag}".to_string();
    if !is_short_token(t, 200) || !(t.contains("{query}") || t.contains("{hashtag}")) {
        return Err(err());
    }
    let filled = t.replace("{query}", "x").replace("{hashtag}", "x");
    if filled.contains('{') || filled.contains('}') {
        return Err(err());
    }
    let url = reqwest::Url::parse(&filled).map_err(|_| err())?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return Err(err());
    }
    Ok(url)
}

pub const MAX_HASHTAG_TRIES: u32 = 6;

/// Hashtags to try for a topic, best first: the whole topic, each two
/// neighbouring words, then single words of 3+ letters, longest first (plain
/// numbers left out: too broad). At most `max`, no repeats.
pub fn hashtag_candidates(query: &str, max: usize) -> Vec<String> {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect();
    let mut singles: Vec<&String> = words
        .iter()
        .filter(|w| w.chars().count() >= 3 && !w.chars().all(|c| c.is_ascii_digit()))
        .collect();
    singles.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
    let mut out: Vec<String> = Vec::new();
    let candidates = std::iter::once(words.concat())
        .chain(words.windows(2).map(|p| p.concat()))
        .chain(singles.into_iter().cloned());
    for c in candidates {
        if out.len() >= max {
            break;
        }
        if !c.is_empty() && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// The `shorts_url_template` links to try for a query, in order: one with
/// `{query}`, or one per hashtag candidate with `{hashtag}`.
pub fn shorts_page_links(template: &str, query: &str, tries: u32) -> Vec<String> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let enc = |v: &str| {
        percent_encoding::utf8_percent_encode(v, percent_encoding::NON_ALPHANUMERIC).to_string()
    };
    let with_query = template.replace("{query}", &enc(q));
    if !template.contains("{hashtag}") {
        return vec![with_query];
    }
    hashtag_candidates(q, tries.clamp(1, MAX_HASHTAG_TRIES) as usize)
        .into_iter()
        .map(|h| with_query.replace("{hashtag}", &enc(&h)))
        .collect()
}

fn validate_id_template(field: &str, t: &str) -> Result<reqwest::Url, String> {
    let err = || format!("{field} phải là link https:// có {{id}}");
    if !is_short_token(t, 200) || !t.contains("{id}") {
        return Err(err());
    }
    let filled = t.replace("{id}", "x");
    if filled.contains('{') || filled.contains('}') {
        return Err(err());
    }
    let url = reqwest::Url::parse(&filled).map_err(|_| err())?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return Err(err());
    }
    Ok(url)
}

fn validate_ytdlp_options(m: &PluginManifest) -> Result<(), String> {
    let Some(o) = &m.ytdlp else {
        return Ok(());
    };
    if m.kind != "source" || m.is_js() {
        return Err("ytdlp chỉ dùng cho plugin nguồn chạy bằng yt-dlp".into());
    }
    if let Some(t) = &o.locale_extractor_args {
        validate_locale_extractor_args(t)?;
    }
    if let Some(n) = o.resolve_attempts {
        if !(1..=MAX_RESOLVE_ATTEMPTS).contains(&n) {
            return Err(format!(
                "resolve_attempts phải từ 1 đến {MAX_RESOLVE_ATTEMPTS}"
            ));
        }
    }
    if o.retry_args.len() > ALLOWED_RETRY_ARGS.len() {
        return Err("retry_args quá nhiều".into());
    }
    if let Some(a) = o
        .retry_args
        .iter()
        .find(|a| !ALLOWED_RETRY_ARGS.contains(&a.as_str()))
    {
        return Err(format!("Tham số yt-dlp không được phép: '{a}'"));
    }
    if let Some(f) = &o.format {
        validate_format(f)?;
    }
    if let Some(n) = o.shorts_hashtag_tries {
        let uses_hashtag = o
            .shorts_url_template
            .as_deref()
            .is_some_and(|t| t.contains("{hashtag}"));
        if !(1..=MAX_HASHTAG_TRIES).contains(&n) || !uses_hashtag {
            return Err(format!(
                "shorts_hashtag_tries phải từ 1 đến {MAX_HASHTAG_TRIES} và cần shorts_url_template có {{hashtag}}"
            ));
        }
    }
    if let Some(sfx) = &o.channel_url_suffix {
        let ok = sfx.starts_with('/')
            && sfx.len() <= 32
            && sfx[1..]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_/".contains(c));
        if !ok {
            return Err("ytdlp.channel_url_suffix không hợp lệ (vd. \"/videos\")".into());
        }
    }
    if let Some(t) = &o.shorts_url_template {
        let url = validate_query_template(t)?;
        let host = url.host_str().unwrap_or("");
        if !m
            .domains
            .iter()
            .any(|d| host == d || host.ends_with(&format!(".{d}")))
        {
            return Err("shorts_url_template phải trỏ tới một tên miền của plugin".into());
        }
    }
    if o.collection_search.len() > 3 {
        return Err("Chỉ được khai báo tối đa 3 ytdlp.collection_search".into());
    }
    for c in &o.collection_search {
        if super::CollectionKind::parse(&c.kind).is_none() {
            return Err("collection_search.kind phải là channel, playlist hoặc series".into());
        }
        if c.url_template.contains("{hashtag}") {
            return Err("collection_search.url_template chỉ dùng {query}".into());
        }
        let url = validate_query_template(&c.url_template).map_err(|_| {
            "collection_search.url_template phải là link https:// có {query}".to_string()
        })?;
        let host = url.host_str().unwrap_or("");
        if !m
            .domains
            .iter()
            .any(|d| host == d || host.ends_with(&format!(".{d}")))
        {
            return Err(
                "collection_search.url_template phải trỏ tới một tên miền của plugin".into(),
            );
        }
    }
    if let Some(t) = &o.watch_url_template {
        let url = validate_id_template("watch_url_template", t)?;
        let host = url.host_str().unwrap_or("");
        let own = m
            .domains
            .iter()
            .any(|d| host == d || host.ends_with(&format!(".{d}")));
        if !own {
            return Err("watch_url_template phải trỏ tới một tên miền của plugin".into());
        }
    }
    if let Some(t) = &o.thumbnail_template {
        validate_id_template("thumbnail_template", t)?;
    }
    if o.skip_extractors.len() > 10
        || o.skip_extractors
            .iter()
            .any(|e| e.is_empty() || e.len() > 40 || !e.chars().all(|c| c.is_ascii_alphanumeric()))
    {
        return Err("skip_extractors không hợp lệ".into());
    }
    if o.skip_url_contains.len() > 10 || o.skip_url_contains.iter().any(|s| !is_short_token(s, 40))
    {
        return Err("skip_url_contains không hợp lệ".into());
    }
    Ok(())
}

/// A yt-dlp format selector: its own small language of ids, filters and
/// `/`, `+`, `,` between them. Nothing that a shell or yt-dlp could read as
/// another option or a file.
pub fn validate_format(f: &str) -> Result<(), String> {
    let ok_char = |c: char| c.is_ascii_alphanumeric() || "[]<>=!?*^$~,./+_:-()".contains(c);
    if f.is_empty() || f.len() > 500 || f.starts_with('-') || !f.chars().all(ok_char) {
        return Err(
            "ytdlp.format không hợp lệ (cú pháp chọn định dạng của yt-dlp, không dấu cách)".into(),
        );
    }
    Ok(())
}

fn validate_short_fields(m: &PluginManifest) -> Result<(), String> {
    if m.short_max_seconds.is_some_and(|n| !(1..=600).contains(&n)) {
        return Err("short_max_seconds phải từ 1 đến 600".into());
    }
    if let Some(sfx) = &m.short_search_suffix {
        if sfx.trim().is_empty() || sfx.len() > 24 || sfx.chars().any(|c| c.is_control()) {
            return Err("short_search_suffix không hợp lệ (1–24 ký tự)".into());
        }
    }
    for (field, list) in [
        ("short_url_contains", &m.short_url_contains),
        ("short_title_contains", &m.short_title_contains),
        ("channel_url_contains", &m.channel_url_contains),
        ("playlist_url_contains", &m.playlist_url_contains),
        ("series_url_contains", &m.series_url_contains),
    ] {
        if list.len() > 10
            || list
                .iter()
                .any(|s| s.trim().is_empty() || s.len() > 40 || s.chars().any(|c| c.is_control()))
        {
            return Err(format!("{field} không hợp lệ"));
        }
    }
    Ok(())
}

fn validate_thumbnail_rules(rules: &[ThumbnailRule]) -> Result<(), String> {
    if rules.len() > 4 {
        return Err("Chỉ được khai báo tối đa 4 card_thumbnail_rules".into());
    }
    for r in rules {
        if !is_short_token(&r.pattern, 300)
            || !is_short_token(&r.replace, 200)
            || !r.replace.starts_with("https://")
        {
            return Err("card_thumbnail_rules không hợp lệ".into());
        }
    }
    Ok(())
}

fn is_valid_host(d: &str) -> bool {
    let dl = d.trim();
    dl.len() >= 3
        && dl.len() <= 253
        && dl.contains('.')
        && dl
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
}

/// Local development servers may serve unsigned scripts over plain http.
fn is_local_dev_url(u: &str) -> bool {
    [
        "http://127.0.0.1:",
        "http://127.0.0.1/",
        "http://localhost:",
        "http://localhost/",
    ]
    .iter()
    .any(|p| u.starts_with(p))
}

fn validate_js_fields(m: &PluginManifest) -> Result<(), String> {
    for p in &m.permissions {
        if !super::js::KNOWN_PERMISSIONS.contains(&p.as_str()) {
            return Err(format!("Quyền plugin không hợp lệ: '{p}'"));
        }
    }
    for p in &m.platforms {
        if !matches!(p.as_str(), "desktop" | "mobile") {
            return Err(format!(
                "Nền tảng không hợp lệ: '{p}' (chỉ desktop, mobile)"
            ));
        }
    }
    if m.hosts.len() > 20 {
        return Err("Chỉ được khai báo tối đa 20 hosts".into());
    }
    if let Some(h) = m.hosts.iter().find(|h| !is_valid_host(h)) {
        return Err(format!("Host không hợp lệ: '{h}'"));
    }
    if let Some(hash) = &m.main_sha256 {
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("main_sha256 phải là 64 ký tự hex".into());
        }
    }
    let Some(url) = &m.main_url else {
        if !m.permissions.is_empty() || !m.hosts.is_empty() {
            return Err("permissions/hosts chỉ dùng cho plugin JS (cần main_url)".into());
        }
        return Ok(());
    };
    if m.kind != "source" {
        return Err("Chỉ plugin nguồn phát mới được chạy mã JS".into());
    }
    let u = url.trim();
    if u.len() > 500 || u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("main_url không hợp lệ".into());
    }
    if is_local_dev_url(u) {
        return Ok(());
    }
    if !u.starts_with("https://") {
        return Err("main_url phải bắt đầu bằng https://".into());
    }
    if m.main_sha256.is_none() {
        return Err("Plugin JS phải có main_sha256 để xác minh mã".into());
    }
    Ok(())
}

pub fn script_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.js"))
}

pub fn storage_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.storage.json"))
}

/// Downloads and verifies a JS plugin's script (does not install it).
/// `on_progress` gets the bytes received and the size when the server sends it.
pub fn fetch_plugin_script(
    m: &PluginManifest,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<String, String> {
    const MAX: u64 = 2 * 1024 * 1024;
    let url = m
        .main_url
        .as_deref()
        .ok_or("Plugin không có main_url")?
        .trim();
    let resp = crate::utils::http_client()
        .get(url)
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Không tải được mã plugin: {e}"))?;
    let total = resp.content_length();
    let mut limited = std::io::Read::take(resp, MAX + 1);
    let mut bytes = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    on_progress(0, total);
    loop {
        let n = std::io::Read::read(&mut limited, &mut buf)
            .map_err(|e| format!("Không tải được mã plugin: {e}"))?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        on_progress(bytes.len() as u64, total);
    }
    super::js::verify_script(m, &bytes, m.main_sha256.as_deref())
}

/// Saves a verified script and its manifest; the manifest is written last so a
/// half-installed plugin is never loaded.
pub fn save_js_plugin_to(dir: &Path, m: &PluginManifest, source: &str) -> Result<(), String> {
    validate_manifest(m)?;
    let _ = std::fs::create_dir_all(dir);
    std::fs::write(script_path(dir, &m.id), source)
        .map_err(|e| format!("Không lưu được mã plugin: {e}"))?;
    save_manifest_to(dir, m)
}

/// Builds the adapter for an installed source manifest (None if unusable here).
pub fn load_adapter(dir: &Path, m: PluginManifest) -> Option<Box<dyn SourcePlugin>> {
    if !m.supports_current_platform() {
        return None;
    }
    if m.is_js() {
        let source = std::fs::read_to_string(script_path(dir, &m.id)).ok()?;
        let script = super::js::JsScript::from_manifest(&m, source, storage_path(dir, &m.id));
        return Some(Box::new(super::js::JsSourcePlugin {
            manifest: m,
            script,
        }));
    }
    if !crate::platform::capabilities().external_engine && m.kind == "source" {
        return None;
    }
    Some(Box::new(DynamicYtdlpAdapter { manifest: m }))
}

pub fn plugins_dir(app: &AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("plugins");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// What the manifests of a folder were read from: each `.json` file's name,
/// size and time of change. Listing a folder is cheap; reading, parsing and
/// checking every manifest is what the cache saves.
type ManifestStamp = Vec<(std::ffi::OsString, u64, Option<std::time::SystemTime>)>;

fn manifest_stamp(dir: &Path) -> Option<ManifestStamp> {
    let mut stamp: ManifestStamp = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
        .map(|e| {
            let meta = e.metadata().ok();
            (
                e.file_name(),
                meta.as_ref().map_or(0, |m| m.len()),
                meta.and_then(|m| m.modified().ok()),
            )
        })
        .collect();
    stamp.sort();
    Some(stamp)
}

/// The installed manifests, read again only when a manifest file of the
/// folder was added, removed or changed (by the app or by hand).
pub fn load_installed_manifests_from(dir: &Path) -> Vec<PluginManifest> {
    type Cached = (PathBuf, ManifestStamp, Vec<PluginManifest>);
    static CACHE: std::sync::Mutex<Option<Cached>> = std::sync::Mutex::new(None);
    let Some(stamp) = manifest_stamp(dir) else {
        return Vec::new();
    };
    if let Ok(cache) = CACHE.lock() {
        if let Some((d, st, list)) = cache.as_ref() {
            if d == dir && *st == stamp {
                return list.clone();
            }
        }
    }
    let list = read_installed_manifests(dir);
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some((dir.to_path_buf(), stamp, list.clone()));
    }
    list
}

fn read_installed_manifests(dir: &Path) -> Vec<PluginManifest> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(m) = serde_json::from_str::<PluginManifest>(&raw) else {
            continue;
        };
        if validate_manifest(&m).is_ok() {
            out.push(m);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn save_manifest_to(dir: &Path, m: &PluginManifest) -> Result<(), String> {
    validate_manifest(m)?;
    let _ = std::fs::create_dir_all(dir);
    let dest = dir.join(format!("{}.json", m.id));
    let json = serde_json::to_string_pretty(m).map_err(|e| e.to_string())?;
    std::fs::write(&dest, json).map_err(|e| format!("Không lưu được plugin: {e}"))
}

pub fn remove_manifest_from(dir: &Path, id: &str) -> Result<(), String> {
    let trimmed = id.trim();
    if trimmed == "local" {
        return Err("Không thể gỡ plugin mặc định của hệ thống".into());
    }
    if !is_valid_plugin_id(trimmed) {
        return Err("ID plugin không hợp lệ".into());
    }
    let target = dir.join(format!("{trimmed}.json"));
    if target.exists() {
        std::fs::remove_file(&target).map_err(|e| format!("Không gỡ được plugin: {e}"))?;
    }
    let _ = std::fs::remove_file(script_path(dir, trimmed));
    let _ = std::fs::remove_file(storage_path(dir, trimmed));
    Ok(())
}

pub fn fetch_remote_registry(url: &str) -> Result<Vec<PluginManifest>, String> {
    let trimmed = url.trim();
    // Allow loading a local registry.json file (useful for local extension development/testing)
    let local_path = trimmed
        .strip_prefix("file:///")
        .or_else(|| trimmed.strip_prefix("file://"))
        .unwrap_or(trimmed);
    // Plain http only for a local test server: on the network anyone in the
    // middle could change a script's address and checksum together.
    if trimmed.starts_with("http://") && !is_local_dev_url(trimmed) {
        return Err(
            "Registry URL phải dùng https:// (http:// chỉ cho máy chủ thử trên máy)".into(),
        );
    }
    let raw_bytes = if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        let p = Path::new(local_path);
        if p.is_file() {
            std::fs::read(p).map_err(|e| format!("Không đọc được file Registry cục bộ: {e}"))?
        } else {
            return Err(
                "Registry URL phải bắt đầu bằng http://, https:// hoặc là đường dẫn tới registry.json"
                    .into(),
            );
        }
    } else {
        crate::utils::http_client()
            .get(trimmed)
            .timeout(std::time::Duration::from_secs(8))
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.bytes())
            .map_err(|_| "Không tải được Registry từ URL này (kiểm tra mạng hoặc URL)".to_string())?
            .to_vec()
    };
    let list: Vec<PluginManifest> = serde_json::from_slice(&raw_bytes)
        .map_err(|e| format!("File registry.json sai định dạng: {e}"))?;
    Ok(list
        .into_iter()
        .filter(|m| validate_manifest(m).is_ok())
        .collect())
}
