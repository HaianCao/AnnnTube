use super::{PluginCapabilities, PluginContext, PluginInfo, RemoteVideoItem, SourcePlugin};
use crate::utils::{is_web_link, url_encode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

/// Some twenty times what the list is now.
const MAX_REGISTRY_BYTES: u64 = 16 * 1024 * 1024;

pub const DEFAULT_REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/HaianCao/annntube-extensions/main/registry.json";

/// Put before the registry's text when it is signed, so that this signature
/// passes for nothing else the release key signs (see `updater`). Must match
/// CONTEXT in the extensions repository's scripts/sign-registry.mjs.
const REGISTRY_SIGNING_CONTEXT: &str = "AnnnTube extension registry v1\n";

/// Whether `signature` (hex, from `registry.json.sig`) is `public_key`'s
/// signature of the registry `bytes`. Line endings count as LF, as the
/// registry is signed: a checkout may have turned them into CRLF.
fn registry_signed_by(bytes: &[u8], signature: &str, public_key: &str) -> bool {
    use ed25519_dalek::{Signature, VerifyingKey};
    let Some(key) =
        crate::updater::hex_bytes::<32>(public_key).and_then(|k| VerifyingKey::from_bytes(&k).ok())
    else {
        return false;
    };
    let Some(signature) =
        crate::updater::hex_bytes::<64>(signature).map(|s| Signature::from_bytes(&s))
    else {
        return false;
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let message = format!("{REGISTRY_SIGNING_CONTEXT}{}", text.replace("\r\n", "\n"));
    key.verify_strict(message.as_bytes(), &signature).is_ok()
}

fn default_schema_version() -> u32 {
    1
}

fn default_min_app_version() -> String {
    "0.1.0".into()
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
    /// Empty when the author names none: the app does not guess one.
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub homepage: Option<String>,
    pub description: String,
    /// The description in other languages, by language code (`vi`, `zh-CN`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub description_i18n: BTreeMap<String, String>,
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
    /// The cookie the site sets once the user is signed in, e.g. `sessionid`.
    /// With it the app can open `login_url` in a window of its own and tell
    /// when the user is done; without it they sign in in their browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_cookie: Option<String>,
    #[serde(default)]
    pub icon_svg: Option<String>,
    #[serde(default)]
    pub readme: Option<String>,
    #[serde(default)]
    pub changelog: Option<String>,
    #[serde(default)]
    pub theme_vars: Option<HashMap<String, String>>,
    /// Themes: what falls, stands or passes by (see `decor`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decor: Option<super::decor::ThemeDecor>,
    /// Themes: how subtitles look. A theme may have only this, or bring it
    /// along with its colours; the user chooses the two apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle_style: Option<super::subtitle_style::SubtitleStyle>,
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
    /// JS plugins: see `js::KNOWN_PERMISSIONS`.
    #[serde(default)]
    pub permissions: Vec<String>,
    /// JS plugins: extra hosts (APIs, CDNs) reachable with `network`, besides `domains`.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// JS plugins: `feed()` needs the user signed in, with the `account`
    /// permission; until then Home asks the script for what the app picks. A
    /// yt-dlp source says so in `ytdlp.feed_needs_login`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub feed_needs_login: bool,
    /// `desktop`, `mobile`; empty means every platform.
    #[serde(default)]
    pub platforms: Vec<String>,
    /// JS sources: what the user can set for the extension (see `settings`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<super::settings::SettingField>,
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
    /// Rules that turn the site's other links to a video (a short link, a
    /// Shorts link, a link with a start time) into its usual one, so the app
    /// knows them for the same video: one it watched, hid or already shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub canonical_url_rules: Vec<UrlRule>,
    /// Where a video's channel is, for a site whose videos yt-dlp gives no
    /// link to it for, or a wrong one (see `ChannelRule`). A script says it
    /// itself in `channelUrl`, except of what yt-dlp plays for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channel_url_rules: Vec<ChannelRule>,
}

/// Makes the link to a video's channel from what yt-dlp tells of the video:
/// `pattern` is a regular expression for the whole value of `from`, and
/// `replace` may use `$1`... for its groups. The first rule that fits counts,
/// and with rules only they do: when none fits, the channel has no link.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ChannelRule {
    /// One of `CHANNEL_RULE_FIELDS`.
    pub from: String,
    pub pattern: String,
    pub replace: String,
}

pub const CHANNEL_RULE_FIELDS: [&str; 5] = [
    "uploader_id",
    "uploader_url",
    "channel_id",
    "channel_url",
    "webpage_url",
];

/// The link to the channel of the video `v` (a yt-dlp info dict), by `rules`.
pub fn channel_link(rules: &[ChannelRule], v: &serde_json::Value) -> Option<String> {
    rules.iter().find_map(|r| {
        let value = v[r.from.as_str()].as_str()?.trim();
        let whole = compile_url_rule(&format!("^(?:{})$", r.pattern))?;
        whole
            .is_match(value)
            .then(|| whole.replace(value, r.replace.as_str()).into_owned())
    })
}

fn validate_channel_rules(m: &PluginManifest) -> Result<(), String> {
    let ok = |r: &ChannelRule| {
        CHANNEL_RULE_FIELDS.contains(&r.from.as_str())
            && is_short_token(&r.pattern, 300)
            && is_short_token(&r.replace, 200)
            && compile_url_rule(&r.pattern).is_some()
            && on_own_domains(m, &r.replace.replace('$', ""))
    };
    if m.channel_url_rules.len() > 4 || !m.channel_url_rules.iter().all(ok) {
        return Err(
            "Invalid channel_url_rules (up to 4 of from, pattern and an https replace on one of the domains)".into(),
        );
    }
    Ok(())
}

/// Site-specific yt-dlp settings declared by a source extension.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct YtdlpOptions {
    /// How many times a link the site refuses (403) is resolved before giving
    /// up (2 by default); 1 takes the first answer without checking it.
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
    /// Where the site offers words to search for while the user types.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggest: Option<SuggestPage>,
    /// yt-dlp `--extractor-args` that tailor listings to the user, with
    /// `{lang}` (`vi`) and `{region}` (`VN`), e.g. `youtube:lang={lang}`.
    /// Left out when a value it uses is unknown. Only letters, digits and
    /// `_:=,;.-` besides the placeholders (`validate_locale_extractor_args`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale_extractor_args: Option<String>,
    /// A yt-dlp `--extractor-args` setting for every list (search, channels,
    /// recommendations), such as one that has the site's lists tell when a
    /// video came out: `youtubetab:approximate_date`. The same characters as
    /// above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_extractor_args: Option<String>,
    /// The site's own recommendations, as a page yt-dlp lists (an https link,
    /// or a yt-dlp feed name such as `:ytrec`). Home takes them for this
    /// source when they can be had (see `feed_needs_login`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed_url: Option<String>,
    /// The feed is the user's own and needs them signed in (see `Cookies`);
    /// until then Home asks the source for what the app picks instead.
    #[serde(default)]
    pub feed_needs_login: bool,
    /// Turns a video's link into a page yt-dlp lists of videos like it, the
    /// site's own pick (YouTube's Mix of a video, say). The video itself is
    /// left out of the list; a video the rule does not match, or whose page
    /// lists nothing else, gets a search for its title instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub related_url_rule: Option<UrlRule>,
    /// Turns a video's link into the page of its embedded player, for sites
    /// that show the video's own page to signed-in users only. Used while the
    /// user is not signed in, and when the video's own page fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embed_url_rule: Option<UrlRule>,
    /// The page that player says it is embedded in, for sites that check it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embed_referer: Option<String>,
}

/// `ytdlp.suggest`: a page of the source that answers what was typed with a
/// JSON list of words to search for.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SuggestPage {
    /// An https link with `{query}`, and `{lang}` and `{region}` if it likes.
    pub url_template: String,
    /// Where the list is in the answer, as a JSON pointer such as `/1`.
    #[serde(default)]
    pub items: String,
    /// Where the words are in each entry of it, when that is not a plain text.
    #[serde(default)]
    pub text: String,
}

impl SuggestPage {
    pub fn link(&self, query: &str, lang: &str, region: &str) -> String {
        self.url_template
            .replace("{lang}", &url_encode(lang))
            .replace("{region}", &url_encode(region))
            .replace("{query}", &url_encode(query))
    }

    /// The list in an answer of the page.
    pub fn words(&self, answer: &serde_json::Value) -> serde_json::Value {
        let list = answer.pointer(&self.items).and_then(|l| l.as_array());
        list.into_iter()
            .flatten()
            .filter_map(|entry| entry.pointer(&self.text).cloned())
            .collect()
    }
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

/// Rewrites a link: `pattern` is a regular expression and `replace` may use
/// `$1`... for its groups (see `PluginManifest::canonical_url_rules`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct UrlRule {
    pub pattern: String,
    pub replace: String,
}

impl UrlRule {
    /// The link the rule makes of `url`, if it is about such links.
    pub fn apply(&self, url: &str) -> Option<String> {
        let pattern = compile_url_rule(&self.pattern)?;
        let url = url.trim();
        pattern
            .is_match(url)
            .then(|| pattern.replace(url, self.replace.as_str()).into_owned())
    }
}

/// An extension's link pattern, with a cap on how much it may cost.
pub fn compile_url_rule(pattern: &str) -> Option<regex::Regex> {
    regex::RegexBuilder::new(pattern)
        .size_limit(1 << 20)
        .dfa_size_limit(1 << 20)
        .build()
        .ok()
}

fn validate_url_rules(rules: &[UrlRule]) -> Result<(), String> {
    if rules.len() > 8 {
        return Err("At most 8 canonical_url_rules".into());
    }
    for r in rules {
        if !is_short_token(&r.pattern, 300)
            || !is_short_token(&r.replace, 200)
            || !r.replace.starts_with("https://")
            || compile_url_rule(&r.pattern).is_none()
        {
            return Err("Invalid canonical_url_rules".into());
        }
    }
    Ok(())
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

/// Checks `ytdlp.list_extractor_args`: one `extractor:key` or
/// `extractor:key=value` setting, nothing yt-dlp could read as an option.
pub fn validate_list_extractor_args(t: &str) -> Result<(), String> {
    let word = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let ok = t.len() <= 120
        && t.split_once(':').is_some_and(|(ie, rest)| {
            word(ie)
                && !rest.is_empty()
                && rest
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_=,;.-".contains(c))
        });
    ok.then_some(()).ok_or_else(|| {
        format!(
            "Invalid list_extractor_args: '{t}' (expected extractor:key or extractor:key=value)"
        )
    })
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
            "Invalid locale_extractor_args: '{t}' (expected extractor:key={{lang}})"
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

/// Whether `title` names a tab of `channel`: "<channel> - <tab>".
fn is_tab_of(title: &str, channel: &str) -> bool {
    !channel.trim().is_empty()
        && title
            .strip_prefix(channel)
            .is_some_and(|rest| rest.starts_with(" - "))
}

/// The name and link of the channel all of `items` are by, for a page that
/// does not tell (a channel's link that leads straight to its live video).
/// Only a link that `opens` as a channel's page: it is what is followed.
fn channel_of(
    items: &[RemoteVideoItem],
    opens: impl Fn(&str) -> bool,
) -> Option<(String, Option<String>)> {
    let first = items.first()?;
    let name = first.uploader.as_deref().filter(|n| !n.trim().is_empty())?;
    if items.iter().any(|i| i.uploader.as_deref() != Some(name)) {
        return None;
    }
    let link = items
        .iter()
        .filter_map(|i| i.details.channel_url.as_ref())
        .find(|l| opens(l));
    Some((name.to_string(), link.cloned()))
}

/// The last part of a channel's link, often its name there.
fn link_name(url: &str) -> Option<&str> {
    let path = url.split(['?', '#']).next()?;
    path.trim_end_matches('/').rsplit('/').next()
}

/// `s` without `tail` at its end, whatever the case of its ASCII letters.
fn without_tail(mut s: String, tail: &str) -> String {
    let start = s.len().saturating_sub(tail.len());
    if s.get(start..)
        .is_some_and(|end| end.eq_ignore_ascii_case(tail))
    {
        s.truncate(start);
    }
    s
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
        settings: m.settings.clone(),
        min_app_version: m.min_app_version.clone(),
        id: m.id.clone(),
        name: m.name.clone(),
        version: m.version.clone(),
        author: m.author.clone(),
        license: m.license.clone(),
        homepage: m.homepage.clone(),
        kind: m.kind.clone(),
        description: m.description.clone(),
        description_i18n: m.description_i18n.clone(),
        tags: m.tags.clone(),
        media_types: m.media_types.clone(),
        color_scheme: m.color_scheme.clone(),
        domains: m.domains.clone(),
        login_url: m.login_url.clone(),
        login_cookie: m.login_cookie.clone(),
        icon_svg: m.icon_svg.clone(),
        readme: m.readme.clone(),
        changelog: m.changelog.clone(),
        theme_vars: m.theme_vars.clone(),
        decor: m.decor.clone(),
        subtitle_style: m.subtitle_style.clone(),
        locale_code: m.locale_code.clone(),
        locale_name: m.locale_name.clone(),
        locale_dict: m.locale_dict.clone(),
        enabled: true,
        runtime: match m.kind.as_str() {
            "source" => "ytdlp",
            "captions" => "js",
            _ => "none",
        }
        .into(),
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
        canonical_url_rules: m.canonical_url_rules.clone(),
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
            feed: m.kind == "source" && m.ytdlp.as_ref().is_some_and(|o| o.feed_url.is_some()),
            feed_login: m.kind == "source" && m.ytdlp.as_ref().is_some_and(|o| o.feed_needs_login),
            own_related: m.kind == "source"
                && m.ytdlp
                    .as_ref()
                    .is_some_and(|o| o.related_url_rule.is_some()),
            suggest: m.kind == "source" && m.ytdlp.as_ref().is_some_and(|o| o.suggest.is_some()),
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
    let more = |a: &[String], b: &[String]| b.iter().any(|x| !a.contains(x));
    (new.is_js() && !old.is_js())
        || more(&old.permissions, &new.permissions)
        || more(&old.hosts, &new.hosts)
        || more(&old.domains, &new.domains)
}

pub struct DynamicYtdlpAdapter {
    pub manifest: PluginManifest,
}

impl DynamicYtdlpAdapter {
    /// What yt-dlp lists for this source, read as `opts` say.
    fn listed<'a>(&'a self, opts: &'a YtdlpOptions) -> super::providers::ListSource<'a> {
        super::providers::ListSource {
            id: &self.manifest.id,
            name: &self.manifest.name,
            opts,
            channel_rules: &self.manifest.channel_url_rules,
            markers: short_markers(&self.manifest),
            whole: false,
        }
    }

    /// The video's embedded player and how to ask for it, for a site that
    /// shows the video's own page to signed-in users only.
    fn embedded<'a>(
        &self,
        ctx: &PluginContext<'a>,
        url: &str,
    ) -> Option<(PluginContext<'a>, String)> {
        let opts = self.manifest.ytdlp.as_ref()?;
        let page = opts.embed_url_rule.as_ref()?.apply(url)?;
        let mut ctx = ctx.clone();
        ctx.cookies = super::Cookies::None;
        ctx.referer = opts.embed_referer.clone();
        Some((ctx, page))
    }

    fn format(&self) -> Option<&str> {
        self.manifest.ytdlp.as_ref()?.format.as_deref()
    }
}

impl SourcePlugin for DynamicYtdlpAdapter {
    fn info(&self) -> PluginInfo {
        manifest_info(&self.manifest)
    }

    fn suggest(
        &self,
        ctx: &PluginContext<'_>,
        query: &str,
        _limit: u32,
    ) -> Result<Vec<String>, String> {
        let m = &self.manifest;
        match m.ytdlp.as_ref().and_then(|o| o.suggest.as_ref()) {
            Some(page) => super::js::suggested_by_page(&m.id, &m.domains, page, query, &ctx.locale),
            None => Ok(Vec::new()),
        }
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
        let short_only = super::only_shorts(&self.manifest.media_types);
        let opts = self.manifest.ytdlp.clone().unwrap_or_default();
        let source = self.listed(&opts);
        let run = |target: &str, all_short: bool| {
            super::providers::ytdlp_list(
                ctx,
                &source,
                &[target],
                limit,
                offset,
                short_only || all_short,
            )
            .map(|l| l.items)
        };
        let end = offset.saturating_add(limit);
        let by_prefix = |q: &str| format!("{prefix}{end}:{q}");
        if ctx.want != super::WantKind::Short {
            return run(&by_prefix(query), false);
        }
        // Shorts: the extension's Shorts-only pages first, the likeliest one
        // alone and then the others up to its tries, then its Shorts search.
        let shorts_query = || match &self.manifest.short_search_suffix {
            Some(sfx) if !query.to_lowercase().contains(&sfx.trim().to_lowercase()) => {
                format!("{query}{sfx}")
            }
            _ => query.to_string(),
        };
        if let Some(t) = opts.shorts_url_template.as_deref() {
            let tries = opts.shorts_hashtag_tries.unwrap_or(1);
            let pages = shorts_page_links(t, query, tries);
            if let Some((first, rest)) = pages.split_first() {
                let found = run(first, true).unwrap_or_default();
                if !found.is_empty() {
                    return Ok(found);
                }
                if !rest.is_empty() {
                    // Together, and beside the search: each on its own would
                    // add up to a long wait.
                    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
                    let (found, searched) = std::thread::scope(|s| {
                        let pages = s.spawn(|| {
                            super::providers::ytdlp_list(ctx, &source, &rest, limit, offset, true)
                        });
                        let searched = run(&by_prefix(&shorts_query()), false);
                        (pages.join(), searched)
                    });
                    let mut found = found
                        .ok()
                        .and_then(Result::ok)
                        .map(|l| l.items)
                        .unwrap_or_default();
                    if found.is_empty() {
                        return searched;
                    }
                    found.truncate(limit as usize);
                    return Ok(found);
                }
            }
        }
        run(&by_prefix(&shorts_query()), false)
    }

    fn resolve(
        &self,
        ctx: &super::PluginContext<'_>,
        url: &str,
    ) -> Result<super::RemoteStreamInfo, String> {
        let id = &self.manifest.id;
        let rules = &self.manifest.channel_url_rules;
        let own_page = || super::default_ytdlp_resolve(ctx, id, url, self.format(), rules);
        let mut info = match self.embedded(ctx, url) {
            None => own_page()?,
            Some((embed_ctx, page)) => {
                let embedded = || {
                    let mut info =
                        super::default_ytdlp_resolve(&embed_ctx, id, &page, self.format(), rules)?;
                    info.webpage_url = url.to_string();
                    Ok(info)
                };
                if ctx.cookies.any() {
                    // The cookies may be of someone not signed in to this site.
                    own_page().or_else(|e| embedded().map_err(|_: String| e))?
                } else {
                    embedded()?
                }
            }
        };
        info.stream_headers = with_manifest_headers(&self.manifest, info.stream_headers);
        Ok(info)
    }

    fn download(
        &self,
        ctx: &PluginContext<'_>,
        url: &str,
        dest_dir: &Path,
        title: Option<&str>,
    ) -> Result<String, String> {
        match self.embedded(ctx, url) {
            // A failed download shows as failed, so what works is found first.
            Some((embed_ctx, page))
                if !ctx.cookies.any()
                    || super::default_ytdlp_resolve(
                        ctx,
                        &self.manifest.id,
                        url,
                        self.format(),
                        &[],
                    )
                    .is_err() =>
            {
                super::default_ytdlp_download(&embed_ctx, &page, dest_dir, title)
            }
            _ => super::default_ytdlp_download(ctx, url, dest_dir, title),
        }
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
        let short_only = super::only_shorts(&self.manifest.media_types);
        let source = super::providers::ListSource {
            whole: true,
            ..self.listed(&opts)
        };
        let page = super::providers::ytdlp_list(
            ctx,
            &source,
            &[target.as_str()],
            limit,
            offset,
            short_only,
        )?;
        let mut title = page.title.unwrap_or_default();
        let mut channel_url = page.channel_url;
        if kind == super::CollectionKind::Channel {
            // yt-dlp names the page "<channel> - <tab>" or "<channel> (<tab>)"; the tab is
            // the suffix's.
            if let Some(tab) = opts
                .channel_url_suffix
                .as_deref()
                .map(|s| s.trim_matches('/'))
                .filter(|tab| !tab.is_empty())
            {
                title = without_tail(title, &format!(" - {tab}"));
                title = without_tail(title, &format!(" ({tab})"));
            }
            // The tab's name may be in the user's language, or be the site's own.
            let in_link = link_name(url).map(String::from);
            if let Some(name) = page
                .channel
                .into_iter()
                .chain(in_link)
                .find(|c| is_tab_of(&title, c))
            {
                title = name;
            }
            // Not from later pages, which would rename the one that is open.
            if title.is_empty() && offset == 0 {
                let info = self.info();
                let opens = |l: &str| {
                    super::collections::link_kind(&info, l) == Some(super::CollectionKind::Channel)
                };
                if let Some((name, link)) = channel_of(&page.items, opens) {
                    title = name;
                    channel_url = channel_url.or(link);
                }
            }
        }
        Ok(super::RemoteCollection {
            title,
            description: page.description,
            thumbnail: page.picture,
            channel_url: channel_url.filter(|_| kind == super::CollectionKind::Channel),
            items: page.items,
            listed: page.listed,
            ..Default::default()
        })
    }

    /// The `related_url_rule` page of the video, or a search for its title.
    fn related(
        &self,
        ctx: &PluginContext<'_>,
        url: &str,
        title: &str,
        limit: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        let opts = self.manifest.ytdlp.clone().unwrap_or_default();
        let page = opts.related_url_rule.as_ref().and_then(|r| r.apply(url));
        if let Some(page) = page {
            let items = super::providers::ytdlp_list(
                ctx,
                &self.listed(&opts),
                &[page.as_str()],
                limit.saturating_add(1),
                0,
                false,
            )
            .map(|l| l.items)
            .unwrap_or_default();
            let mut items = super::without_page(url, items);
            items.truncate(limit as usize);
            if !items.is_empty() {
                return Ok(items);
            }
        }
        super::default_related(self, ctx, url, title, limit)
    }

    /// The `feed_url` page, `limit` at a time; the cursor is how far it got.
    fn feed(
        &self,
        ctx: &PluginContext<'_>,
        limit: u32,
        cursor: Option<&str>,
    ) -> Result<super::FeedPage, String> {
        let opts = self.manifest.ytdlp.clone().unwrap_or_default();
        let Some(url) = opts.feed_url.clone() else {
            return Ok(super::FeedPage::default());
        };
        // A feed lists videos; Shorts come from their own search.
        if ctx.want == super::WantKind::Short || (opts.feed_needs_login && !ctx.cookies.any()) {
            return Ok(super::FeedPage::default());
        }
        let offset: u32 = cursor.and_then(|c| c.parse().ok()).unwrap_or(0);
        let short_only = super::only_shorts(&self.manifest.media_types);
        let list = || {
            super::providers::ytdlp_list(
                ctx,
                &self.listed(&opts),
                &[url.as_str()],
                limit,
                offset,
                short_only,
            )
            .map(|l| l.items)
        };
        let mut items = list()?;
        // A session the site takes no longer gets an empty list, not an error.
        if items.is_empty()
            && offset == 0
            && opts.feed_needs_login
            && ctx
                .cookies
                .renew(ctx.app, self.manifest.homepage.as_deref())
        {
            items = list()?;
        }
        let cursor = (!items.is_empty()).then(|| offset.saturating_add(limit).to_string());
        Ok(super::FeedPage { items, cursor })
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
        let q = url_encode(q);
        let (per, from) = part_of_page(limit, offset, pages.len() as u32);
        let mut out = Vec::new();
        let mut first_err = None;
        for page in &pages {
            let url = page.url_template.replace("{query}", &q);
            match super::providers::ytdlp_list(
                ctx,
                &self.listed(&opts),
                &[url.as_str()],
                per,
                from,
                false,
            ) {
                Ok(l) => out.extend(l.items.into_iter().map(|mut it| {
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

/// How many entries each of `lists` gives to a page of `limit` made from all
/// of them, and where the page at `offset` starts in each.
fn part_of_page(limit: u32, offset: u32, lists: u32) -> (u32, u32) {
    let per = (limit / lists.max(1)).max(1);
    let from = u64::from(offset) * u64::from(per) / u64::from(limit.max(1));
    (per, u32::try_from(from).unwrap_or(u32::MAX))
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

/// Whether `s` says something in at most `max` characters. Counted as people
/// (and the registry's build) count them: "ệ" is one, not three bytes.
fn is_text_up_to(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.chars().count() <= max
}

pub fn validate_manifest(m: &PluginManifest) -> Result<(), String> {
    let id = m.id.trim();
    if !is_valid_plugin_id(id) {
        return Err("id must be 2–32 characters of a-z, 0-9, - and _".into());
    }
    if id == "local" {
        return Err("id 'local' is the built-in source's".into());
    }
    if !is_text_up_to(&m.name, 48) {
        return Err("Invalid name (1–48 characters)".into());
    }
    if !is_text_up_to(&m.version, 20) {
        return Err("Invalid version".into());
    }
    if !is_text_up_to(&m.author, 48) {
        return Err("Invalid author (1–48 characters)".into());
    }
    if !is_text_up_to(&m.description, 200) {
        return Err("Invalid description (1–200 characters)".into());
    }
    if m.description_i18n.len() > 50
        || m.description_i18n
            .iter()
            .any(|(lang, d)| !is_text_up_to(lang, 20) || !is_text_up_to(d, 200))
    {
        return Err("Invalid description_i18n (1–200 characters for each language)".into());
    }
    if !matches!(
        m.kind.as_str(),
        "source" | "theme" | "language" | "captions"
    ) {
        return Err("Invalid kind (source, theme, language or captions)".into());
    }
    // Links belong to sources; where it connects goes in `hosts`.
    if m.kind == "captions" && (!m.is_js() || !m.domains.is_empty() || m.hosts.is_empty()) {
        return Err(
            "A captions extension needs a script (main_url) and hosts, and has no domains".into(),
        );
    }
    if m.kind == "source" && (m.domains.is_empty() || m.domains.len() > 10) {
        return Err("A source must list 1–10 valid domains".into());
    }
    if let Some(name) = &m.login_cookie {
        let ok = (1..=64).contains(&name.len())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if !ok || m.login_url.is_none() {
            return Err("login_cookie must be a cookie name and needs a login_url".into());
        }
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
            return Err(format!("Invalid domain: '{d}'"));
        }
    }
    if !m.settings.is_empty() {
        if !m.is_js() {
            return Err("Only JS sources can declare settings".into());
        }
        super::settings::validate_fields(&m.settings)?;
    }
    if let Some(prefix) = &m.search_prefix {
        if prefix.len() < 2
            || prefix.len() > 24
            || !prefix
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return Err("search_prefix may only hold lower-case letters, digits and _".into());
        }
    }
    if let Some(url) = &m.login_url {
        let u = url.trim();
        if !u.starts_with("https://")
            || u.len() > 200
            || u.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err("login_url must be a valid https:// link".into());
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
                return Err(format!("Invalid CSS variable: '{k}'"));
            }
            if !is_safe_theme_value(v) {
                return Err(format!("Invalid CSS value for '{k}'"));
            }
        }
    }
    if let Some(decor) = &m.decor {
        if m.kind != "theme" {
            return Err("decor is only for themes".into());
        }
        super::decor::validate(decor)?;
    }
    if let Some(style) = &m.subtitle_style {
        if m.kind != "theme" {
            return Err("subtitle_style is only for themes".into());
        }
        super::subtitle_style::validate(style)?;
    }
    validate_js_fields(m)?;
    validate_ytdlp_options(m)?;
    validate_thumbnail_rules(&m.card_thumbnail_rules)?;
    validate_url_rules(&m.canonical_url_rules)?;
    validate_channel_rules(m)?;
    validate_short_fields(m)?;
    if !m.stream_headers.is_empty() && m.kind != "source" {
        return Err("stream_headers is only for sources".into());
    }
    super::headers::validate(&m.stream_headers)?;
    if let Some(svg) = &m.icon_svg {
        if !super::decor::is_plain_svg(svg, 8192) {
            return Err("icon_svg is invalid or unsafe".into());
        }
    }
    Ok(())
}

fn is_short_token(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// A template must be an https link with `{query}` or `{hashtag}` and no other placeholder.
fn validate_query_template(t: &str) -> Result<reqwest::Url, String> {
    let err =
        || "shorts_url_template must be an https:// link with {query} or {hashtag}".to_string();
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
    let with_query = template.replace("{query}", &url_encode(q));
    if !template.contains("{hashtag}") {
        return vec![with_query];
    }
    hashtag_candidates(q, tries.clamp(1, MAX_HASHTAG_TRIES) as usize)
        .into_iter()
        .map(|h| with_query.replace("{hashtag}", &url_encode(&h)))
        .collect()
}

fn validate_id_template(field: &str, t: &str) -> Result<reqwest::Url, String> {
    let err = || format!("{field} must be an https:// link with {{id}}");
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

/// Whether `url` is a page of one of the source's domains.
fn on_domains_of(m: &PluginManifest, url: &reqwest::Url) -> bool {
    url.host_str()
        .is_some_and(|h| super::headers::host_allowed(h, &m.domains))
}

/// Whether `url` is a plain https link to one of the source's domains.
fn on_own_domains(m: &PluginManifest, url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && on_domains_of(m, &u)
    })
}

fn validate_ytdlp_options(m: &PluginManifest) -> Result<(), String> {
    let Some(o) = &m.ytdlp else {
        return Ok(());
    };
    if m.kind != "source" || m.is_js() {
        return Err("ytdlp is only for sources run by yt-dlp".into());
    }
    if let Some(t) = &o.list_extractor_args {
        validate_list_extractor_args(t)?;
    }
    if let Some(t) = &o.locale_extractor_args {
        validate_locale_extractor_args(t)?;
    }
    if let Some(n) = o.resolve_attempts {
        if !(1..=MAX_RESOLVE_ATTEMPTS).contains(&n) {
            return Err(format!(
                "resolve_attempts must be 1 to {MAX_RESOLVE_ATTEMPTS}"
            ));
        }
    }
    if o.retry_args.len() > ALLOWED_RETRY_ARGS.len() {
        return Err("Too many retry_args".into());
    }
    if let Some(a) = o
        .retry_args
        .iter()
        .find(|a| !ALLOWED_RETRY_ARGS.contains(&a.as_str()))
    {
        return Err(format!("yt-dlp option not allowed: '{a}'"));
    }
    if let Some(f) = &o.format {
        validate_format(f)?;
    }
    if let Some(rule) = &o.embed_url_rule {
        validate_url_rules(std::slice::from_ref(rule))
            .map_err(|_| "Invalid ytdlp.embed_url_rule".to_string())?;
        if !on_own_domains(m, &rule.replace.replace('$', "")) {
            return Err("ytdlp.embed_url_rule must point to one of its domains".into());
        }
    }
    if let Some(r) = &o.embed_referer {
        if o.embed_url_rule.is_none() || !is_short_token(r, 200) || !on_own_domains(m, r) {
            return Err(
                "ytdlp.embed_referer must be an https page of its domains and needs an embed_url_rule"
                    .into(),
            );
        }
    }
    if let Some(n) = o.shorts_hashtag_tries {
        let uses_hashtag = o
            .shorts_url_template
            .as_deref()
            .is_some_and(|t| t.contains("{hashtag}"));
        if !(1..=MAX_HASHTAG_TRIES).contains(&n) || !uses_hashtag {
            return Err(format!(
                "shorts_hashtag_tries must be 1 to {MAX_HASHTAG_TRIES} and needs a shorts_url_template with {{hashtag}}"
            ));
        }
    }
    if let Some(feed) = &o.feed_url {
        // A yt-dlp feed name, or a page of the source's own site.
        let ok = if let Some(name) = feed.strip_prefix(':') {
            !name.is_empty() && name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric())
        } else {
            is_short_token(feed, 300) && on_own_domains(m, feed)
        };
        if !ok {
            return Err(
                "Invalid ytdlp.feed_url (an https link or a yt-dlp feed like \":ytrec\")".into(),
            );
        }
    }
    if let Some(rule) = &o.related_url_rule {
        validate_url_rules(std::slice::from_ref(rule))?;
        if !on_own_domains(m, &rule.replace.replace('$', "")) {
            return Err("ytdlp.related_url_rule must point to one of the domains".into());
        }
    }
    if o.feed_needs_login && o.feed_url.is_none() {
        return Err("ytdlp.feed_needs_login needs a feed_url".into());
    }
    if let Some(sfx) = &o.channel_url_suffix {
        let ok = sfx.starts_with('/')
            && sfx.len() <= 32
            && sfx[1..]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_/".contains(c));
        if !ok {
            return Err("Invalid ytdlp.channel_url_suffix (e.g. \"/videos\")".into());
        }
    }
    if let Some(t) = &o.shorts_url_template {
        if !on_domains_of(m, &validate_query_template(t)?) {
            return Err("shorts_url_template must point to one of the domains".into());
        }
    }
    if let Some(s) = &o.suggest {
        let plain = s.url_template.replace("{lang}", "").replace("{region}", "");
        let ok = validate_query_template(&plain).is_ok_and(|_| !plain.contains("{hashtag}"))
            && on_own_domains(m, &plain.replace("{query}", "x"));
        if !ok {
            return Err("ytdlp.suggest.url_template must be an https:// link on one of the domains with {query}".into());
        }
        let pointer = |p: &str| p.is_empty() || (p.starts_with('/') && is_short_token(p, 100));
        if !pointer(&s.items) || !pointer(&s.text) {
            return Err("ytdlp.suggest: items and text must be JSON pointers like /1".into());
        }
    }
    if o.collection_search.len() > 3 {
        return Err("At most 3 ytdlp.collection_search".into());
    }
    for c in &o.collection_search {
        if super::CollectionKind::parse(&c.kind).is_none() {
            return Err("collection_search.kind must be channel, playlist or series".into());
        }
        if c.url_template.contains("{hashtag}") {
            return Err("collection_search.url_template may only use {query}".into());
        }
        let url = validate_query_template(&c.url_template).map_err(|_| {
            "collection_search.url_template must be an https:// link with {query}".to_string()
        })?;
        if !on_domains_of(m, &url) {
            return Err("collection_search.url_template must point to one of the domains".into());
        }
    }
    if let Some(t) = &o.watch_url_template {
        if !on_domains_of(m, &validate_id_template("watch_url_template", t)?) {
            return Err("watch_url_template must point to one of the domains".into());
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
        return Err("Invalid skip_extractors".into());
    }
    if o.skip_url_contains.len() > 10 || o.skip_url_contains.iter().any(|s| !is_short_token(s, 40))
    {
        return Err("Invalid skip_url_contains".into());
    }
    Ok(())
}

/// A yt-dlp format selector: its own small language of ids, filters and
/// `/`, `+`, `,` between them. Nothing that a shell or yt-dlp could read as
/// another option or a file.
pub fn validate_format(f: &str) -> Result<(), String> {
    let ok_char = |c: char| c.is_ascii_alphanumeric() || "[]<>=!?*^$~,./+_:-()".contains(c);
    if f.is_empty() || f.len() > 500 || f.starts_with('-') || !f.chars().all(ok_char) {
        return Err("Invalid ytdlp.format (a yt-dlp format selector, no spaces)".into());
    }
    Ok(())
}

fn validate_short_fields(m: &PluginManifest) -> Result<(), String> {
    if m.short_max_seconds
        .is_some_and(|n| !(1..=super::LONGEST_SHORT_SECONDS).contains(&n))
    {
        return Err("short_max_seconds must be 1 to 600".into());
    }
    if let Some(sfx) = &m.short_search_suffix {
        if !is_text_up_to(sfx, 24) || sfx.chars().any(|c| c.is_control()) {
            return Err("Invalid short_search_suffix (1–24 characters)".into());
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
                .any(|s| !is_text_up_to(s, 40) || s.chars().any(|c| c.is_control()))
        {
            return Err(format!("Invalid {field}"));
        }
    }
    Ok(())
}

fn validate_thumbnail_rules(rules: &[ThumbnailRule]) -> Result<(), String> {
    if rules.len() > 4 {
        return Err("At most 4 card_thumbnail_rules".into());
    }
    for r in rules {
        if !is_short_token(&r.pattern, 300)
            || !is_short_token(&r.replace, 200)
            || !r.replace.starts_with("https://")
        {
            return Err("Invalid card_thumbnail_rules".into());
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

fn validate_js_fields(m: &PluginManifest) -> Result<(), String> {
    for p in &m.permissions {
        if !super::js::KNOWN_PERMISSIONS.contains(&p.as_str()) {
            return Err(format!("Invalid permission: '{p}'"));
        }
    }
    for p in &m.platforms {
        if !matches!(p.as_str(), "desktop" | "mobile") {
            return Err(format!("Invalid platform: '{p}' (desktop or mobile)"));
        }
    }
    let account = m.permissions.iter().any(|p| p == super::js::PERM_ACCOUNT);
    let network = m.permissions.iter().any(|p| p == super::js::PERM_NETWORK);
    if account && (!network || m.login_cookie.is_none()) {
        return Err("The 'account' permission needs 'network' and a login_cookie".into());
    }
    if m.feed_needs_login && !account {
        return Err("feed_needs_login needs the 'account' permission".into());
    }
    if m.hosts.len() > 20 {
        return Err("At most 20 hosts".into());
    }
    if let Some(h) = m.hosts.iter().find(|h| !is_valid_host(h)) {
        return Err(format!("Invalid host: '{h}'"));
    }
    if let Some(hash) = &m.main_sha256 {
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("main_sha256 must be 64 hex characters".into());
        }
    }
    let Some(url) = &m.main_url else {
        if !m.permissions.is_empty() || !m.hosts.is_empty() {
            return Err("permissions and hosts are only for JS sources (with main_url)".into());
        }
        return Ok(());
    };
    if !matches!(m.kind.as_str(), "source" | "captions") {
        return Err("Only sources and captions may run JS".into());
    }
    let u = url.trim();
    if u.len() > 500 || u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Invalid main_url".into());
    }
    if crate::utils::is_local_http(u) {
        return Ok(());
    }
    if !u.starts_with("https://") {
        return Err("main_url must start with https://".into());
    }
    if m.main_sha256.is_none() {
        return Err("A JS source needs main_sha256 to check its script".into());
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
        .ok_or("The extension has no main_url")?
        .trim();
    let resp = crate::utils::http_client()
        .get(url)
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| err!("ext.download", e = e))?;
    let total = resp.content_length();
    let mut limited = std::io::Read::take(resp, MAX + 1);
    let mut bytes = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    on_progress(0, total);
    loop {
        let n =
            std::io::Read::read(&mut limited, &mut buf).map_err(|e| err!("ext.download", e = e))?;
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
    crate::utils::write_atomic(&script_path(dir, &m.id), source.as_bytes())
        .map_err(|e| err!("ext.saveScript", e = e))?;
    save_manifest_to(dir, m)
}

/// The script of an installed extension, with the settings the user saved.
pub fn load_script(dir: &Path, m: &PluginManifest) -> Option<super::js::JsScript> {
    let source = std::fs::read_to_string(script_path(dir, &m.id)).ok()?;
    let mut script = super::js::JsScript::from_manifest(m, source, storage_path(dir, &m.id));
    script.settings = Some((
        std::sync::Arc::new(m.settings.clone()),
        super::settings::settings_path(dir, &m.id),
    ));
    Some(script)
}

/// Builds the adapter for an installed source manifest (None if unusable here).
pub fn load_adapter(dir: &Path, m: PluginManifest) -> Option<Box<dyn SourcePlugin>> {
    if !m.supports_current_platform() {
        return None;
    }
    if m.is_js() && m.kind == "source" {
        let script = load_script(dir, &m)?;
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

/// The id a file of the folder is the manifest of, when it is one: the
/// extensions' storage and settings are kept in `.json` files too.
fn manifest_id(path: &Path) -> Option<&str> {
    if path.extension()?.to_str()? != "json" {
        return None;
    }
    path.file_stem()?
        .to_str()
        .filter(|id| is_valid_plugin_id(id))
}

fn manifest_stamp(dir: &Path) -> Option<ManifestStamp> {
    let mut stamp: ManifestStamp = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| manifest_id(&e.path()).is_some())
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
        let Some(id) = manifest_id(&path) else {
            continue;
        };
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(m) = serde_json::from_str::<PluginManifest>(&raw) else {
            continue;
        };
        if m.id == id && validate_manifest(&m).is_ok() {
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
    crate::utils::write_atomic(&dest, json.as_bytes()).map_err(|e| err!("ext.save", e = e))
}

pub fn remove_manifest_from(dir: &Path, id: &str) -> Result<(), String> {
    let trimmed = id.trim();
    if trimmed == "local" {
        return Err(err!("ext.cannotRemoveLocal"));
    }
    if !is_valid_plugin_id(trimmed) {
        return Err(err!("ext.badId"));
    }
    let target = dir.join(format!("{trimmed}.json"));
    if target.exists() {
        std::fs::remove_file(&target).map_err(|e| err!("ext.remove", e = e))?;
    }
    let _ = std::fs::remove_file(script_path(dir, trimmed));
    let _ = std::fs::remove_file(storage_path(dir, trimmed));
    let _ = std::fs::remove_file(super::settings::settings_path(dir, trimmed));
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
    if trimmed.starts_with("http://") && !crate::utils::is_local_http(trimmed) {
        return Err(err!("registry.https"));
    }
    let get = |url: &str| -> Result<Vec<u8>, String> {
        crate::utils::http_client()
            .get(url)
            .timeout(std::time::Duration::from_secs(8))
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.to_string())
            .and_then(|r| crate::utils::read_limited(r, MAX_REGISTRY_BYTES))
            .map_err(|_| err!("registry.fetch"))
    };
    let raw_bytes = if !is_web_link(trimmed) {
        let p = Path::new(local_path);
        if p.is_file() {
            std::fs::read(p).map_err(|e| err!("registry.readLocal", e = e))?
        } else {
            return Err(err!("registry.badUrl"));
        }
    } else {
        get(trimmed)?
    };
    // The default registry is trusted only as the release key signed it, so
    // that whoever could change the repository it is served from still
    // cannot make apps install or update an extension. Another registry
    // was confirmed by the user in a system dialog when they set it.
    if trimmed == DEFAULT_REGISTRY_URL {
        let signature = get(&format!("{trimmed}.sig"))
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default();
        if !registry_signed_by(&raw_bytes, &signature, crate::updater::UPDATE_PUBLIC_KEY) {
            return Err(err!("registry.unsigned"));
        }
    }
    parse_registry(&raw_bytes)
}

/// The extensions of a registry file this version can use. An entry it cannot
/// read, such as one made for a later version, is left out by itself.
fn parse_registry(raw: &[u8]) -> Result<Vec<PluginManifest>, String> {
    let list: Vec<serde_json::Value> =
        serde_json::from_slice(raw).map_err(|e| err!("registry.badFormat", e = e))?;
    Ok(list
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .filter(|m| validate_manifest(m).is_ok())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::*;

    fn theme(id: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id, "name": "Chủ đề", "version": "1.0.0", "author": "x",
            "kind": "theme", "description": "d", "domains": []
        })
    }

    #[test]
    fn pages_made_from_several_lists_follow_on_from_each_other() {
        for (limit, lists) in [(12, 1), (12, 2), (12, 5), (7, 3), (1, 2)] {
            let mut next = 0;
            for page in 0..6 {
                let (per, from) = part_of_page(limit, page * limit, lists);
                assert_eq!(from, next, "page {page} of {limit} from {lists} lists");
                next = from + per;
            }
        }
    }

    #[test]
    fn a_registry_entry_that_cannot_be_read_does_not_hide_the_others() {
        let mut newer = theme("newer");
        newer["domains"] = serde_json::json!({ "a later": "shape" });
        let raw = serde_json::to_vec(&serde_json::json!([newer, theme("good")])).unwrap();
        let ids: Vec<String> = parse_registry(&raw)
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["good"]);
        assert!(parse_registry(b"{}").is_err());
    }

    #[test]
    fn a_description_comes_in_the_languages_the_author_wrote() {
        let mut v = theme("one");
        v["description_i18n"] = serde_json::json!({ "vi": "Màu tối", "zh-CN": "深色" });
        let m: PluginManifest = serde_json::from_value(v.clone()).unwrap();
        validate_manifest(&m).unwrap();
        assert_eq!(manifest_info(&m).description_i18n["vi"], "Màu tối");
        v["description_i18n"] = serde_json::json!({ "vi": "a".repeat(201) });
        let long: PluginManifest = serde_json::from_value(v).unwrap();
        assert!(validate_manifest(&long).is_err());
    }

    #[test]
    fn text_limits_count_characters_not_bytes() {
        let mut m: PluginManifest = serde_json::from_value(theme("vi")).unwrap();
        m.description = "ệ".repeat(200);
        assert!(validate_manifest(&m).is_ok());
        m.description.push('ệ');
        assert!(validate_manifest(&m).is_err());
    }

    #[test]
    fn an_extension_says_where_a_channel_is() {
        let rule = |from: &str, pattern: &str, replace: &str| ChannelRule {
            from: from.into(),
            pattern: pattern.into(),
            replace: replace.into(),
        };
        let rules = [
            rule(
                "uploader_url",
                r"https://a\.test/(\w+)",
                "https://a.test/$1",
            ),
            rule("uploader_id", r"(\w*[a-z]\w*)", "https://a.test/u/$1"),
        ];
        let link = |v: serde_json::Value| channel_link(&rules, &v);
        let given = serde_json::json!({
            "uploader_url": "https://a.test/me", "channel_url": "https://a.test/group/x" });
        assert_eq!(link(given).as_deref(), Some("https://a.test/me"));
        let id = serde_json::json!({ "uploader_id": "me2" });
        assert_eq!(link(id).as_deref(), Some("https://a.test/u/me2"));
        // Only what fits as a whole.
        assert_eq!(link(serde_json::json!({ "uploader_id": "123" })), None);
        assert_eq!(link(serde_json::json!({ "uploader_id": "me/../x" })), None);

        let mut m = theme("rules");
        m["kind"] = "source".into();
        m["domains"] = serde_json::json!(["a.test"]);
        let valid = |r: serde_json::Value| {
            let mut m = m.clone();
            m["channel_url_rules"] = serde_json::json!([r]);
            validate_manifest(&serde_json::from_value(m).unwrap())
        };
        let one = |from: &str, to: &str| serde_json::json!({ "from": from, "pattern": "(.+)", "replace": to });
        assert_eq!(valid(one("uploader_id", "https://a.test/$1")), Ok(()));
        assert!(valid(one("uploader_id", "https://b.test/$1")).is_err());
        assert!(valid(one("title", "https://a.test/$1")).is_err());
    }

    #[test]
    fn list_arguments_are_one_setting_of_an_extractor() {
        for ok in ["youtubetab:approximate_date", "site:a=b,c;d=e"] {
            assert!(validate_list_extractor_args(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "site",
            "site:",
            ":x",
            "--exec:x",
            "site:a b",
            "site:{lang}",
        ] {
            assert!(validate_list_extractor_args(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn data_files_next_to_the_manifests_are_not_manifests() {
        let dir = std::env::temp_dir().join(format!("annntube-ids-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["good.json", "good.storage.json", "other.json"] {
            std::fs::write(dir.join(name), theme("good").to_string()).unwrap();
        }
        assert_eq!(read_installed_manifests(&dir).len(), 1);
        // What an extension stores does not make the manifests be read again.
        let before = manifest_stamp(&dir);
        std::fs::write(dir.join("good.storage.json"), "{\"a\":1}").unwrap();
        assert!(before == manifest_stamp(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tab_name_is_cut_from_the_end_of_a_title() {
        let cut = |s: &str| without_tail(s.to_string(), " - videos");
        assert_eq!(cut("Kênh - Videos"), "Kênh");
        assert_eq!(cut("Kênh"), "Kênh");
        // Lower-casing "İ" makes it longer, so byte counts no longer match.
        assert_eq!(cut("İİİ - Videos"), "İİİ");
        assert_eq!(cut("ệệệệ"), "ệệệệ");
        // A tab named in another language, by the channel the page tells.
        assert!(is_tab_of("Kênh - Video", "Kênh"));
        assert!(!is_tab_of("Kênh", "Kênh") && !is_tab_of("Kênh Hai - Video", "Kênh"));
        assert!(!is_tab_of(" - Video", ""));
        assert_eq!(link_name("https://a.test/me/?x=/y"), Some("me"));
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
            description_i18n: Default::default(),
            tags: vec![],
            media_types: vec!["video".into()],
            color_scheme: None,
            domains: vec!["bad.com".into()],
            search_prefix: None,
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
            description_i18n: Default::default(),
            tags: vec![],
            media_types: vec!["video".into()],
            color_scheme: None,
            domains: vec!["example.com".into()],
            search_prefix: Some("yt; rm -rf".into()),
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
            description_i18n: Default::default(),
            tags: vec![],
            media_types: vec!["video".into()],
            color_scheme: None,
            domains: vec!["twitch.tv".into()],
            search_prefix: None,
            login_url: Some("https://www.twitch.tv/login".into()),
            login_cookie: Some("auth-token".into()),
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
    fn a_page_offers_words_to_search_for() {
        let with = |template: &str, items: &str| -> registry::PluginManifest {
            serde_json::from_value(serde_json::json!({
                "id": "sug", "name": "Sug", "version": "1.0.0", "author": "me",
                "description": "x", "domains": ["example.org"],
                "ytdlp": { "suggest": { "url_template": template, "items": items, "text": "/0" } },
            }))
            .unwrap()
        };
        let good = with(
            "https://www.example.org/s?hl={lang}&gl={region}&q={query}",
            "/1",
        );
        registry::validate_manifest(&good).unwrap();
        assert!(registry::manifest_info(&good).capabilities.suggest);
        let page = good.ytdlp.unwrap().suggest.unwrap();
        assert_eq!(
            page.link("a&b {lang}", "vi", "VN"),
            "https://www.example.org/s?hl=vi&gl=VN&q=a%26b%20%7Blang%7D"
        );
        let answer = serde_json::json!(["lo", [["lofi", 0], ["lofi girl", 0], []]]);
        assert_eq!(
            page.words(&answer),
            serde_json::json!(["lofi", "lofi girl"])
        );
        assert_eq!(
            page.words(&serde_json::json!({ "other": 1 })),
            serde_json::json!([])
        );
        for (template, items) in [
            ("https://evil.com/s?q={query}", "/1"),
            ("http://example.org/s?q={query}", "/1"),
            ("https://example.org/s", "/1"),
            ("https://example.org/{hashtag}?q={query}", "/1"),
            ("https://example.org/s?q={query}&x={y}", "/1"),
            ("https://example.org/s?q={query}", "1"),
        ] {
            let m = with(template, items);
            assert!(
                registry::validate_manifest(&m).is_err(),
                "{template} {items}"
            );
        }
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
    fn only_a_registry_the_key_signed_is_trusted() {
        use ed25519_dalek::{Signer, SigningKey};
        let key = SigningKey::from_bytes(&[7u8; 32]);
        let public: String = key
            .verifying_key()
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let text = "[\n  {\"id\": \"yt\"}\n]\n";
        let sig: String = key
            .sign(format!("AnnnTube extension registry v1\n{text}").as_bytes())
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let signed = |bytes: &[u8], sig: &str| registry::registry_signed_by(bytes, sig, &public);
        assert!(signed(text.as_bytes(), &sig));
        assert!(
            signed(text.as_bytes(), &format!("{sig}\n")),
            "the .sig file's newline"
        );
        assert!(
            signed(text.replace('\n', "\r\n").as_bytes(), &sig),
            "checked out with CRLF"
        );
        assert!(
            !signed(text.replace("yt", "evil").as_bytes(), &sig),
            "changed"
        );
        assert!(!signed(text.as_bytes(), ""), "no signature");
        assert!(!signed(text.as_bytes(), &"0".repeat(128)), "a wrong one");
        // A signature of the same text made for something else, such as an
        // update announcement, does not pass.
        let other: String = key
            .sign(format!("AnnnTube update manifest v1\n{text}").as_bytes())
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert!(!signed(text.as_bytes(), &other));
    }

    #[test]
    fn a_source_may_be_signed_in_to_and_have_an_embedded_player() {
        let mut m = source_manifest(serde_json::json!({
            "embed_url_rule": {
                "pattern": r"^https://www\.example\.com/(\d+)$",
                "replace": "https://player.example.com/video/$1",
            },
            "embed_referer": "https://www.example.com/",
        }));
        m.login_url = Some("https://www.example.com/login".into());
        m.login_cookie = Some("auth-token".into());
        assert!(registry::validate_manifest(&m).is_ok());
        let rule = m.ytdlp.as_ref().unwrap().embed_url_rule.clone().unwrap();
        assert_eq!(
            rule.apply("https://www.example.com/42").as_deref(),
            Some("https://player.example.com/video/42")
        );
        assert_eq!(rule.apply("https://www.example.com/user/42"), None);

        m.login_cookie = Some("a=b; c".into());
        assert!(registry::validate_manifest(&m).is_err(), "not a name");
        m.login_cookie = Some("auth-token".into());
        m.login_url = None;
        assert!(registry::validate_manifest(&m).is_err(), "no login_url");
        for bad in [
            serde_json::json!({ "embed_referer": "https://www.example.com/" }),
            serde_json::json!({ "embed_url_rule": {
                "pattern": "^(.+)$", "replace": "https://evil.com/$1" } }),
            serde_json::json!({ "embed_url_rule": {
                "pattern": "^(.+)$", "replace": "https://example.com/$1" },
                "embed_referer": "https://evil.com/" }),
        ] {
            assert!(
                registry::validate_manifest(&source_manifest(bad.clone())).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_source_may_offer_its_own_feed_and_link_rules() {
        let mut m = source_manifest(serde_json::json!({
            "feed_url": ":ytrec",
            "feed_needs_login": true,
        }));
        m.canonical_url_rules = vec![registry::UrlRule {
            pattern: r"^https?://ex\.am/(\w+)".into(),
            replace: "https://example.com/v/$1".into(),
        }];
        assert!(registry::validate_manifest(&m).is_ok());
        let caps = registry::manifest_info(&m).capabilities;
        assert!(caps.feed && caps.feed_login && !caps.own_related);
        let mix = source_manifest(serde_json::json!({ "related_url_rule": {
            "pattern": r"^https://www\.example\.com/v/(\w+)$",
            "replace": "https://www.example.com/v/$1?list=like$1",
        } }));
        assert!(registry::validate_manifest(&mix).is_ok());
        assert!(registry::manifest_info(&mix).capabilities.own_related);
        let elsewhere = source_manifest(serde_json::json!({ "related_url_rule": {
            "pattern": r"^https://www\.example\.com/v/(\w+)$",
            "replace": "https://evil.com/$1",
        } }));
        assert!(registry::validate_manifest(&elsewhere).is_err());
        let page =
            source_manifest(serde_json::json!({ "feed_url": "https://www.example.com/feed" }));
        assert!(registry::validate_manifest(&page).is_ok());
        assert!(!registry::manifest_info(&page).capabilities.feed_login);
        assert!(
            !registry::manifest_info(&source_manifest(serde_json::json!({})))
                .capabilities
                .feed
        );

        for bad in [
            serde_json::json!({ "feed_url": "https://evil.com/feed" }),
            serde_json::json!({ "feed_url": "http://www.example.com/feed" }),
            serde_json::json!({ "feed_url": ":yt rec" }),
            serde_json::json!({ "feed_url": "--exec" }),
            serde_json::json!({ "feed_needs_login": true }),
        ] {
            assert!(
                registry::validate_manifest(&source_manifest(bad.clone())).is_err(),
                "{bad}"
            );
        }
        for (pattern, replace) in [
            ("(unclosed", "https://example.com/$1"),
            (r"^https?://ex\.am/(\w+)", "javascript:alert(1)"),
            (r"\w{1000}{1000}", "https://example.com/"),
        ] {
            let mut m = source_manifest(serde_json::json!({}));
            m.canonical_url_rules = vec![registry::UrlRule {
                pattern: pattern.into(),
                replace: replace.into(),
            }];
            assert!(registry::validate_manifest(&m).is_err(), "{pattern}");
        }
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

    #[test]
    fn a_list_without_end_is_not_read() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for mut s in listener.incoming().flatten() {
                let mut asked = [0u8; 2048];
                let n = s.read(&mut asked).unwrap_or(0);
                let more = u64::from(asked[..n].starts_with(b"GET /more"));
                // An empty list, but for its length.
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n[");
                let _ = std::io::copy(
                    &mut std::io::repeat(b' ').take(MAX_REGISTRY_BYTES - 2 + more),
                    &mut s,
                );
                let _ = s.write_all(b"]");
            }
        });
        let fetch = |path: &str| registry::fetch_remote_registry(&format!("{url}/{path}"));
        assert!(fetch("full").unwrap().is_empty());
        assert!(fetch("more").unwrap_err().contains("registry.fetch"));
    }

    #[test]
    fn a_nameless_channel_page_is_called_by_its_videos() {
        let by = |name: Option<&str>| {
            let mut item = RemoteVideoItem {
                uploader: name.map(String::from),
                ..Default::default()
            };
            item.details.channel_url = Some("https://a.test/me".into());
            item
        };
        let link = Some("https://a.test/me".to_string());
        let me = || by(Some("Me"));
        assert_eq!(channel_of(&[me()], |_| true), Some(("Me".into(), link)));
        assert_eq!(channel_of(&[me()], |_| false), Some(("Me".into(), None)));
        assert_eq!(channel_of(&[me(), by(Some("You"))], |_| true), None);
        assert_eq!(channel_of(&[by(None)], |_| true), None);
        assert_eq!(channel_of(&[], |_| true), None);
    }

    #[test]
    fn captions_need_a_script_and_hosts_and_open_no_links() {
        let make = |change: serde_json::Value| {
            let mut m = serde_json::json!({
                "id": "cc", "name": "CC", "version": "0.1.0", "author": "t", "description": "d",
                "kind": "captions", "domains": [], "hosts": ["api.example.com"], "search_prefix": null,
                "main_url": "https://example.com/main.js", "main_sha256": "a".repeat(64),
                "permissions": ["network"],
            });
            for (k, v) in change.as_object().unwrap() {
                m[k] = v.clone();
            }
            serde_json::from_value::<PluginManifest>(m).unwrap()
        };
        let good = make(serde_json::json!({}));
        assert_eq!(validate_manifest(&good), Ok(()));
        assert_eq!(manifest_info(&good).runtime, "js");
        for change in [
            serde_json::json!({ "main_url": null, "main_sha256": null, "permissions": [], "hosts": [] }),
            serde_json::json!({ "hosts": [] }),
            serde_json::json!({ "domains": ["example.com"] }),
        ] {
            assert!(validate_manifest(&make(change)).is_err());
        }
        let dir = std::env::temp_dir().join(format!("annntube-captions-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(script_path(&dir, "cc"), "function captions() {}").unwrap();
        assert!(load_script(&dir, &good).is_some());
        let _ = std::fs::remove_dir_all(&dir);
        // Half of what it must do, or the work of a source, is not enough.
        for script in ["function captions() {}", "function search() {}"] {
            assert!(crate::plugins::js::verify_script(&good, script.as_bytes(), None).is_err());
        }
        let whole = b"function captions() {} function captionsRead() {}";
        assert!(crate::plugins::js::verify_script(&good, whole, None).is_ok());
    }
}
