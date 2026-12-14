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

impl YtdlpOptions {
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
            if v.is_empty()
                || v.len() > 64
                || v.chars().any(|c| matches!(c, ';' | '{' | '}' | '<' | '>'))
            {
                return Err(format!("Giá trị biến CSS không hợp lệ cho '{k}'"));
            }
        }
    }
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

pub fn plugins_dir(app: &AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("plugins");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn load_installed_manifests_from(dir: &Path) -> Vec<PluginManifest> {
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
    Ok(())
}

pub fn fetch_remote_registry(url: &str) -> Result<Vec<PluginManifest>, String> {
    let trimmed = url.trim();
    // Allow loading a local registry.json file (useful for local extension development/testing)
    let local_path = trimmed
        .strip_prefix("file:///")
        .or_else(|| trimmed.strip_prefix("file://"))
        .unwrap_or(trimmed);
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
        let out = silent_cmd("curl")
            .args(["-fsSL", "--max-time", "8", trimmed])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("Không chạy được curl để tải Registry: {e}"))?;
        if !out.status.success() {
            return Err("Không tải được Registry từ URL này (kiểm tra mạng hoặc URL)".into());
        }
        out.stdout
    };
    let list: Vec<PluginManifest> = serde_json::from_slice(&raw_bytes)
        .map_err(|e| format!("File registry.json sai định dạng: {e}"))?;
    Ok(list
        .into_iter()
        .filter(|m| validate_manifest(m).is_ok())
        .collect())
}
