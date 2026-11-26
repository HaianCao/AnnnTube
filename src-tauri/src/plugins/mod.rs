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
    pub media_kind: String, // "video" | "short"
    pub tags: Vec<String>,
    pub score: f32,
}

pub fn classify_media_kind(url: &str, title: &str, duration: f64, short_only: bool) -> String {
    let u = url.to_lowercase();
    let t = title.to_lowercase();
    if short_only
        || u.contains("/shorts/")
        || u.contains("/reel/")
        || u.contains("/reels/")
        || t.contains("#shorts")
        || t.contains("#short")
        || (duration > 0.0 && duration <= 62.0)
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
}

pub struct PluginContext<'a> {
    pub app: &'a AppHandle,
    pub ytdlp_bin: PathBuf,
    pub cookies_browser: String,
}

fn extract_url_host(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let authority = rest.split(&['/', '?', '#'][..]).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = host_port.split(':').next().unwrap_or("").to_lowercase();
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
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
    ) -> Result<Vec<RemoteVideoItem>, String> {
        Ok(Vec::new())
    }

    fn recommend(
        &self,
        ctx: &PluginContext<'_>,
        seed_queries: &[String],
        limit: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        let mut out = Vec::new();
        let per_seed = (limit / seed_queries.len().max(1) as u32).max(2);
        for q in seed_queries {
            if let Ok(items) = self.search(ctx, q, per_seed) {
                out.extend(items);
            }
        }
        Ok(out)
    }

    fn resolve(&self, ctx: &PluginContext<'_>, url: &str) -> Result<RemoteStreamInfo, String> {
        default_ytdlp_resolve(ctx, &self.info().id, url)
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
        list.push(Box::new(registry::DynamicYtdlpAdapter { manifest }));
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

#[tauri::command]
