use super::{PluginCapabilities, PluginContext, PluginInfo, RemoteVideoItem, SourcePlugin};
use crate::utils::silent_cmd;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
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
}

#[derive(Serialize, Clone, Debug)]
pub struct MarketplaceItem {
    #[serde(flatten)]
    pub manifest: PluginManifest,
    pub installed: bool,
    pub installed_version: Option<String>,
    pub has_update: bool,
}

pub struct DynamicYtdlpAdapter {
    pub manifest: PluginManifest,
}

impl SourcePlugin for DynamicYtdlpAdapter {
    fn info(&self) -> PluginInfo {
        PluginInfo {
            schema_version: self.manifest.schema_version,
            min_app_version: self.manifest.min_app_version.clone(),
            id: self.manifest.id.clone(),
            name: self.manifest.name.clone(),
            version: self.manifest.version.clone(),
            author: self.manifest.author.clone(),
            license: self.manifest.license.clone(),
            homepage: self.manifest.homepage.clone(),
            kind: self.manifest.kind.clone(),
            description: self.manifest.description.clone(),
            tags: self.manifest.tags.clone(),
            media_types: self.manifest.media_types.clone(),
            color_scheme: self.manifest.color_scheme.clone(),
            domains: self.manifest.domains.clone(),
            login_url: self.manifest.login_url.clone(),
            icon_svg: self.manifest.icon_svg.clone(),
            readme: self.manifest.readme.clone(),
            changelog: self.manifest.changelog.clone(),
            theme_vars: self.manifest.theme_vars.clone(),
            locale_code: self.manifest.locale_code.clone(),
            locale_name: self.manifest.locale_name.clone(),
            locale_dict: self.manifest.locale_dict.clone(),
            enabled: true,
            capabilities: PluginCapabilities {
                search: self.manifest.kind == "source" && self.manifest.search_prefix.is_some(),
                recommend: self.manifest.kind == "source" && self.manifest.search_prefix.is_some(),
                resolve: self.manifest.kind == "source",
                download: self.manifest.kind == "source",
            },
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
        let short_only = !self.manifest.media_types.is_empty()
            && self.manifest.media_types.iter().all(|m| m == "short");
        super::providers::ytdlp_search(
            ctx,
            &self.manifest.id,
            &self.manifest.name,
            &self.manifest.domains[0],
            prefix,
            query,
            limit,
            offset,
            short_only,
        )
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
