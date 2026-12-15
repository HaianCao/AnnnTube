//! JavaScript plugin runtime (QuickJS via `rquickjs`).
//!
//! A JS source plugin is a single script that defines any of these global
//! functions (sync or `async`):
//!
//! ```js
//! async function search(query, { limit, offset }) { return [/* items */]; }
//! async function recommend(seeds, { limit, offset }) { return [/* items */]; }
//! async function resolve(url) { return { streamUrl, title, ... }; }
//! ```
//!
//! Scripts run in a fresh sandboxed QuickJS context per call: no file system,
//! no process access, a memory cap and a wall-clock deadline. The only way out
//! is the `annn` host object, and each part of it is gated by a permission the
//! manifest declares:
//!
//! - `annn.http.request / get / getJson` — permission `network`, and only to
//!   the plugin's `domains` + `hosts`.
//! - `annn.storage.get / set / remove` — permission `storage`, a small
//!   per-plugin key/value file.
//! - `annn.log(...)` — always available.

use super::details::{self, MediaDetails};
use super::registry::PluginManifest;
use super::{
    classify_media_kind, default_ytdlp_resolve, PluginCapabilities, PluginContext, PluginInfo,
    RemoteStreamInfo, RemoteSubtitle, RemoteVideoItem, SourcePlugin,
};
use rquickjs::{Context, Ctx, Exception, Function, Promise, Runtime};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const PERM_NETWORK: &str = "network";
pub const PERM_STORAGE: &str = "storage";
pub const KNOWN_PERMISSIONS: &[&str] = &[PERM_NETWORK, PERM_STORAGE];

const MEMORY_LIMIT: usize = 64 * 1024 * 1024;
const STACK_LIMIT: usize = 1024 * 1024;
const MAX_SCRIPT_BYTES: usize = 2 * 1024 * 1024;
const MAX_RESPONSE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_REQUESTS_PER_CALL: u32 = 60;
const MAX_STORAGE_BYTES: usize = 256 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const SEARCH_TIMEOUT: Duration = Duration::from_secs(20);
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(25);

/// Glue between plugin code and the Rust host. Runs before the plugin script.
const PRELUDE: &str = r#"
(() => {
  const host = globalThis.__annn_host;
  delete globalThis.__annn_host;
  const fmt = (args) => args.map((a) => {
    if (typeof a === "string") return a;
    try { return JSON.stringify(a); } catch (_) { return String(a); }
  }).join(" ");
  const http = {
    request(opts) {
      if (typeof opts === "string") opts = { url: opts };
      return JSON.parse(host.http(JSON.stringify(opts || {})));
    },
    get(url, opts) {
      return http.request(Object.assign({}, opts || {}, { url, method: "GET" }));
    },
    getJson(url, opts) {
      const r = http.get(url, opts);
      if (r.status < 200 || r.status >= 300) throw new Error("HTTP " + r.status + " khi tải " + url);
      return JSON.parse(r.body);
    },
  };
  const storage = {
    get(key) {
      const raw = host.storageGet(String(key));
      return raw === "" ? undefined : JSON.parse(raw);
    },
    set(key, value) { host.storageSet(String(key), JSON.stringify(value === undefined ? null : value)); },
    remove(key) { host.storageSet(String(key), ""); },
  };
  const annn = Object.freeze({
    http: Object.freeze(http),
    storage: Object.freeze(storage),
    log: (...args) => host.log(fmt(args)),
    pluginId: host.pluginId,
  });
  Object.defineProperty(globalThis, "annn", { value: annn, writable: false, configurable: false });
  globalThis.console = Object.freeze({
    log: annn.log, info: annn.log, warn: annn.log, error: annn.log, debug: annn.log,
  });
})();
"#;

const INVOKE: &str = r#"
(async (name, argsJson) => {
  const fn = globalThis[name];
  if (typeof fn !== "function") throw new Error("Plugin không có hàm " + name + "()");
  const out = await fn(...JSON.parse(argsJson));
  return JSON.stringify(out === undefined ? null : out);
})
"#;

const EXPORTS: &str = r#"JSON.stringify({
  search: typeof globalThis.search === "function",
  recommend: typeof globalThis.recommend === "function",
  resolve: typeof globalThis.resolve === "function",
})"#;

/// Which hooks a script implements, found by evaluating it once.
#[derive(Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JsExports {
    pub search: bool,
    pub recommend: bool,
    pub resolve: bool,
}

/// Everything a running script is allowed to touch.
struct HostEnv {
    plugin_id: String,
    /// `None` when the plugin lacks the `network` permission.
    allowed_hosts: Option<Vec<String>>,
    /// `None` when the plugin lacks the `storage` permission.
    storage_path: Option<PathBuf>,
    deadline: Instant,
    requests: Mutex<u32>,
}

#[derive(Deserialize)]
struct HttpRequest {
    url: String,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default, rename = "timeoutMs")]
    timeout_ms: Option<u64>,
}

#[derive(Serialize)]
struct HttpResponse {
    status: u16,
    url: String,
    headers: HashMap<String, String>,
    body: String,
}

pub fn host_matches(host: &str, domains: &[String]) -> bool {
    let host = host.trim().to_lowercase();
    domains.iter().any(|d| {
        let d = d.trim().to_lowercase();
        !d.is_empty() && (host == d || host.ends_with(&format!(".{d}")))
    })
}

/// Redirect hops a plugin request may take.
const MAX_REDIRECTS: u32 = 5;

/// A plugin may only reach http(s) URLs on the domains its manifest declares.
fn check_plugin_url(url: &reqwest::Url, allowed: &[String]) -> Result<(), String> {
    if !matches!(url.scheme(), "https" | "http") {
        return Err("Chỉ hỗ trợ URL http/https".into());
    }
    let host = url.host_str().unwrap_or_default();
    if !host_matches(host, allowed) {
        return Err(format!(
            "Plugin không được phép truy cập '{host}' (chỉ: {})",
            allowed.join(", ")
        ));
    }
    Ok(())
}

/// Where a redirect response points, resolved against the request URL.
fn redirect_target(resp: &reqwest::blocking::Response) -> Option<reqwest::Url> {
    if !resp.status().is_redirection() {
        return None;
    }
    let location = resp
        .headers()
        .get(reqwest::header::LOCATION)?
        .to_str()
        .ok()?;
    resp.url().join(location).ok()
}

/// The HTTP client of plugins: it never follows a redirect by itself (see
/// `HostEnv::http`).
fn plugin_http_client() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new())
    })
}

impl HostEnv {
    fn http(&self, raw: &str) -> Result<String, String> {
        let Some(allowed) = &self.allowed_hosts else {
            return Err("Plugin chưa khai báo quyền 'network'".into());
        };
        let req: HttpRequest =
            serde_json::from_str(raw).map_err(|e| format!("Tham số http không hợp lệ: {e}"))?;
        let url = reqwest::Url::parse(req.url.trim())
            .map_err(|_| format!("URL không hợp lệ: {}", req.url))?;
        check_plugin_url(&url, allowed)?;
        {
            let mut n = self.requests.lock().map_err(|e| e.to_string())?;
            *n += 1;
            if *n > MAX_REQUESTS_PER_CALL {
                return Err("Plugin gửi quá nhiều request trong một lần gọi".into());
            }
        }
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("Hết thời gian chạy plugin".into());
        }
        let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(15_000).clamp(500, 20_000))
            .min(remaining);

        let method = req.method.as_deref().unwrap_or("GET").to_ascii_uppercase();
        let method = match method.as_str() {
            "GET" => reqwest::Method::GET,
            "POST" => reqwest::Method::POST,
            "HEAD" => reqwest::Method::HEAD,
            other => return Err(format!("Phương thức HTTP không hỗ trợ: {other}")),
        };
        // Redirects are followed here, one hop at a time, so every hop is held
        // to the declared domains. A client that followed them by itself
        // would let a page on an allowed domain send the plugin anywhere,
        // including this machine and the local network.
        let mut url = url;
        let mut method = method;
        let mut body = req.body;
        let mut hops = 0;
        let resp = loop {
            let mut builder = plugin_http_client()
                .request(method.clone(), url.clone())
                .timeout(timeout);
            let mut has_ua = false;
            for (k, v) in &req.headers {
                let key = k.trim().to_ascii_lowercase();
                if matches!(
                    key.as_str(),
                    "host" | "content-length" | "connection" | "transfer-encoding"
                ) {
                    continue;
                }
                has_ua |= key == "user-agent";
                builder = builder.header(k.trim(), v.as_str());
            }
            if !has_ua {
                builder = builder.header(
                    "User-Agent",
                    concat!("AnnnTube/", env!("CARGO_PKG_VERSION")),
                );
            }
            if let Some(b) = &body {
                builder = builder.body(b.clone());
            }
            let resp = builder
                .send()
                .map_err(|e| format!("Request thất bại: {e}"))?;
            let Some(next) = redirect_target(&resp) else {
                break resp;
            };
            hops += 1;
            if hops > MAX_REDIRECTS {
                return Err("Plugin bị chuyển hướng quá nhiều lần".into());
            }
            check_plugin_url(&next, allowed)?;
            // 303, and 301/302 after a POST, continue as a GET without body
            // (as browsers do); 307/308 repeat the request as it was.
            let code = resp.status().as_u16();
            if code == 303 || (matches!(code, 301 | 302) && method == reqwest::Method::POST) {
                method = reqwest::Method::GET;
                body = None;
            }
            url = next;
        };
        let status = resp.status().as_u16();
        let final_url = resp.url().to_string();
        let headers = resp
            .headers()
            .iter()
            .filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string())))
            .collect();
        let mut bytes = Vec::new();
        resp.take(MAX_RESPONSE_BYTES)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Đọc phản hồi thất bại: {e}"))?;
        serde_json::to_string(&HttpResponse {
            status,
            url: final_url,
            headers,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        })
        .map_err(|e| e.to_string())
    }

    fn storage_map(path: &Path) -> HashMap<String, String> {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn storage_get(&self, key: &str) -> Result<String, String> {
        let Some(path) = &self.storage_path else {
            return Err("Plugin chưa khai báo quyền 'storage'".into());
        };
        Ok(Self::storage_map(path).remove(key).unwrap_or_default())
    }

    fn storage_set(&self, key: &str, value: &str) -> Result<(), String> {
        let Some(path) = &self.storage_path else {
            return Err("Plugin chưa khai báo quyền 'storage'".into());
        };
        if key.is_empty() || key.len() > 128 {
            return Err("Khoá storage phải dài 1–128 ký tự".into());
        }
        let mut map = Self::storage_map(path);
        if value.is_empty() {
            map.remove(key);
        } else {
            map.insert(key.to_string(), value.to_string());
        }
        let json = serde_json::to_vec(&map).map_err(|e| e.to_string())?;
        if json.len() > MAX_STORAGE_BYTES {
            return Err("Vượt quá dung lượng storage cho phép (256 KB)".into());
        }
        std::fs::write(path, json).map_err(|e| format!("Không ghi được storage: {e}"))
    }
}

/// Turns a pending JS exception into a readable message.
fn js_error(ctx: &Ctx<'_>, err: rquickjs::Error) -> String {
    if !matches!(err, rquickjs::Error::Exception) {
        return err.to_string();
    }
    let value = ctx.catch();
    if let Some(ex) = value.as_exception() {
        let msg = ex.message().unwrap_or_default();
        return if msg.is_empty() {
            "Lỗi không rõ trong plugin".into()
        } else {
            msg
        };
    }
    if let Some(s) = value.as_string().and_then(|s| s.to_string().ok()) {
        return s;
    }
    if value.is_null() || value.is_undefined() {
        // An uncatchable interrupt from the deadline handler surfaces this way.
        return "Plugin chạy quá thời gian cho phép".into();
    }
    ctx.json_stringify(value)
        .ok()
        .flatten()
        .and_then(|s| s.to_string().ok())
        .unwrap_or_else(|| "Lỗi không rõ trong plugin".into())
}

fn install_host<'js>(ctx: &Ctx<'js>, env: Arc<HostEnv>) -> rquickjs::Result<()> {
    let host = rquickjs::Object::new(ctx.clone())?;
    host.set("pluginId", env.plugin_id.clone())?;

    let e = env.clone();
    host.set(
        "http",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, raw: String| {
            e.http(&raw).map_err(|m| Exception::throw_message(&ctx, &m))
        })?,
    )?;
    let e = env.clone();
    host.set(
        "storageGet",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, key: String| {
            e.storage_get(&key)
                .map_err(|m| Exception::throw_message(&ctx, &m))
        })?,
    )?;
    let e = env.clone();
    host.set(
        "storageSet",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, key: String, value: String| {
                e.storage_set(&key, &value)
                    .map_err(|m| Exception::throw_message(&ctx, &m))
            },
        )?,
    )?;
    let id = env.plugin_id.clone();
    host.set(
        "log",
        Function::new(ctx.clone(), move |msg: String| {
            let short: String = msg.chars().take(2000).collect();
            eprintln!("[plugin:{id}] {short}");
        })?,
    )?;
    ctx.globals().set("__annn_host", host)?;
    Ok(())
}

/// A compiled-on-demand JS plugin script plus the permissions it was granted.
#[derive(Clone)]
pub struct JsScript {
    pub plugin_id: String,
    pub source: Arc<str>,
    pub allowed_hosts: Option<Vec<String>>,
    pub storage_path: Option<PathBuf>,
}

impl JsScript {
    pub fn from_manifest(m: &PluginManifest, source: String, storage_path: PathBuf) -> Self {
        let network = m.permissions.iter().any(|p| p == PERM_NETWORK);
        let storage = m.permissions.iter().any(|p| p == PERM_STORAGE);
        let mut hosts = m.domains.clone();
        hosts.extend(m.hosts.iter().cloned());
        Self {
            plugin_id: m.id.clone(),
            source: source.into(),
            allowed_hosts: network.then_some(hosts),
            storage_path: storage.then_some(storage_path),
        }
    }

    /// Evaluates the script in a fresh sandbox and runs `f` inside it.
    fn with_context<R>(
        &self,
        timeout: Duration,
        f: impl for<'js> FnOnce(&Ctx<'js>) -> Result<R, String>,
    ) -> Result<R, String> {
        let deadline = Instant::now() + timeout;
        let rt = Runtime::new().map_err(|e| e.to_string())?;
        rt.set_memory_limit(MEMORY_LIMIT);
        rt.set_max_stack_size(STACK_LIMIT);
        rt.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));
        let context = Context::full(&rt).map_err(|e| e.to_string())?;
        let env = Arc::new(HostEnv {
            plugin_id: self.plugin_id.clone(),
            allowed_hosts: self.allowed_hosts.clone(),
            storage_path: self.storage_path.clone(),
            deadline,
            requests: Mutex::new(0),
        });
        context.with(|ctx| {
            install_host(&ctx, env).map_err(|e| js_error(&ctx, e))?;
            ctx.eval::<(), _>(PRELUDE).map_err(|e| js_error(&ctx, e))?;
            ctx.eval::<(), _>(self.source.as_bytes().to_vec())
                .map_err(|e| format!("Lỗi khi nạp plugin: {}", js_error(&ctx, e)))?;
            f(&ctx)
        })
    }

    pub fn exports(&self) -> Result<JsExports, String> {
        self.with_context(PROBE_TIMEOUT, |ctx| {
            let raw: String = ctx.eval(EXPORTS).map_err(|e| js_error(ctx, e))?;
            serde_json::from_str(&raw).map_err(|e| e.to_string())
        })
    }

    /// Calls a global function with JSON-encoded args and returns its JSON result.
    pub fn call(
        &self,
        name: &str,
        args: serde_json::Value,
        timeout: Duration,
    ) -> Result<serde_json::Value, String> {
        let args_json = serde_json::to_string(&args).map_err(|e| e.to_string())?;
        let raw = self.with_context(timeout, |ctx| {
            let invoke: Function = ctx.eval(INVOKE).map_err(|e| js_error(ctx, e))?;
            let promise: Promise = invoke
                .call((name, args_json))
                .map_err(|e| js_error(ctx, e))?;
            promise.finish::<String>().map_err(|e| match e {
                rquickjs::Error::WouldBlock => {
                    format!("{name}() trả về Promise không bao giờ hoàn thành")
                }
                other => js_error(ctx, other),
            })
        })?;
        serde_json::from_str(&raw).map_err(|e| format!("{name}() trả về dữ liệu không hợp lệ: {e}"))
    }
}

/// Cache of probed exports, keyed by plugin id + script hash.
fn exports_cache() -> &'static Mutex<HashMap<String, JsExports>> {
    static CACHE: OnceLock<Mutex<HashMap<String, JsExports>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn cached_exports(script: &JsScript) -> JsExports {
    let key = format!(
        "{}:{}",
        script.plugin_id,
        sha256_hex(script.source.as_bytes())
    );
    if let Some(e) = exports_cache()
        .lock()
        .ok()
        .and_then(|c| c.get(&key).copied())
    {
        return e;
    }
    let exports = script.exports().unwrap_or_else(|err| {
        eprintln!("[plugin:{}] {err}", script.plugin_id);
        JsExports::default()
    });
    if let Ok(mut c) = exports_cache().lock() {
        c.insert(key, exports);
    }
    exports
}

/// Item shape a plugin returns from `search` / `recommend`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsItem {
    #[serde(default)]
    id: Option<String>,
    title: String,
    url: String,
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    uploader: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    /// `"video"` or `"short"`; guessed from URL/title/duration when absent.
    #[serde(default)]
    kind: Option<String>,
    #[serde(flatten)]
    details: JsDetails,
}

/// Optional details a plugin may add to a search item or a stream. Read field by
/// field so one badly typed value drops only that value, never the whole item.
#[derive(Default)]
struct JsDetails {
    description: Option<String>,
    upload_date: Option<String>,
    view_count: Option<f64>,
    like_count: Option<f64>,
    comment_count: Option<f64>,
    channel_url: Option<String>,
    channel_verified: Option<bool>,
    channel_followers: Option<f64>,
    live_status: Option<String>,
    concurrent_viewers: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
    categories: Vec<String>,
    language: Option<String>,
}

impl<'de> Deserialize<'de> for JsDetails {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let m = serde_json::Map::<String, serde_json::Value>::deserialize(d)?;
        let s = |k: &str| m.get(k).and_then(|v| v.as_str()).map(String::from);
        let f = |k: &str| m.get(k).and_then(|v| v.as_f64());
        Ok(JsDetails {
            description: s("description"),
            upload_date: s("uploadDate"),
            view_count: f("viewCount"),
            like_count: f("likeCount"),
            comment_count: f("commentCount"),
            channel_url: s("channelUrl"),
            channel_verified: m.get("channelVerified").and_then(|v| v.as_bool()),
            channel_followers: f("channelFollowers"),
            live_status: s("liveStatus"),
            concurrent_viewers: f("concurrentViewers"),
            width: f("width"),
            height: f("height"),
            categories: m
                .get("categories")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default(),
            language: s("language"),
        })
    }
}

impl JsDetails {
    /// Keeps only well-formed values; plugin output is untrusted.
    fn sanitize(self, description_chars: usize) -> MediaDetails {
        let n = |x: Option<f64>| x.filter(|f| f.is_finite() && *f >= 0.0).map(|f| f as u64);
        let px = |x: Option<f64>| {
            n(x).and_then(|v| u32::try_from(v).ok())
                .filter(|v| (1..=16_384).contains(v))
        };
        let short = |s: Option<String>, max: usize| {
            s.map(|x| x.trim().chars().take(max).collect::<String>())
                .filter(|x| !x.is_empty())
        };
        let live = details::live_status(self.live_status.as_deref());
        MediaDetails {
            description: short(self.description, description_chars),
            upload_date: self
                .upload_date
                .as_deref()
                .and_then(details::normalize_date),
            view_count: n(self.view_count),
            like_count: n(self.like_count),
            comment_count: n(self.comment_count),
            channel_url: details::http_url(self.channel_url),
            channel_verified: self.channel_verified.unwrap_or(false),
            channel_followers: n(self.channel_followers),
            concurrent_viewers: if live.as_deref() == Some("is_live") {
                n(self.concurrent_viewers)
            } else {
                None
            },
            live_status: live,
            width: px(self.width),
            height: px(self.height),
            categories: self
                .categories
                .into_iter()
                .filter_map(|c| short(Some(c), 60))
                .take(5)
                .collect(),
            language: short(self.language, 16),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsSubtitle {
    lang: String,
    #[serde(default)]
    label: Option<String>,
    url: String,
}

/// Shape a plugin returns from `resolve`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsStream {
    stream_url: String,
    #[serde(default)]
    audio_url: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    referer: Option<String>,
    #[serde(default)]
    user_agent: Option<String>,
    #[serde(default)]
    subtitles: Vec<JsSubtitle>,
    /// "video" or "short", when the script knows.
    #[serde(default)]
    kind: Option<String>,
    /// Extra headers for the streams (see `super::headers`); bad ones are dropped.
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    uploader: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(flatten)]
    details: JsDetails,
}

fn is_http_url(u: &str) -> bool {
    let t = u.trim();
    (t.starts_with("https://") || t.starts_with("http://")) && t.len() <= 4096
}

fn opt_http(u: Option<String>) -> Option<String> {
    u.filter(|s| is_http_url(s))
}

pub struct JsSourcePlugin {
    pub manifest: PluginManifest,
    pub script: JsScript,
}

impl JsSourcePlugin {
    pub fn exports(&self) -> JsExports {
        cached_exports(&self.script)
    }

    fn short_only(&self) -> bool {
        !self.manifest.media_types.is_empty()
            && self.manifest.media_types.iter().all(|m| m == "short")
    }

    fn to_items(
        &self,
        value: serde_json::Value,
        limit: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        let raw: Vec<serde_json::Value> = match value {
            serde_json::Value::Array(a) => a,
            serde_json::Value::Null => Vec::new(),
            _ => return Err("Plugin phải trả về một mảng kết quả".into()),
        };
        let short_only = self.short_only();
        let markers = super::registry::short_markers(&self.manifest);
        Ok(raw
            .into_iter()
            .filter_map(|v| serde_json::from_value::<JsItem>(v).ok())
            .filter(|it| {
                // Results must route back to this plugin for playback.
                is_http_url(&it.url)
                    && reqwest::Url::parse(&it.url)
                        .ok()
                        .and_then(|u| {
                            u.host_str()
                                .map(|h| host_matches(h, &self.manifest.domains))
                        })
                        .unwrap_or(false)
            })
            .take(limit as usize)
            .map(|it| {
                let duration = it
                    .duration
                    .filter(|d| d.is_finite() && *d >= 0.0)
                    .unwrap_or(0.0);
                let media_kind = match it.kind.as_deref() {
                    Some("short") => "short".to_string(),
                    Some("video") if !short_only => "video".to_string(),
                    _ => classify_media_kind(&it.url, &it.title, duration, short_only, &markers),
                };
                RemoteVideoItem {
                    id: it.id.unwrap_or_else(|| it.url.clone()),
                    plugin_id: self.manifest.id.clone(),
                    plugin_name: self.manifest.name.clone(),
                    title: it.title.chars().take(300).collect(),
                    webpage_url: it.url,
                    thumbnail: opt_http(it.thumbnail),
                    duration,
                    uploader: it.uploader,
                    media_kind,
                    tags: it.tags.into_iter().take(30).collect(),
                    score: 0.0,
                    details: it.details.sanitize(details::SNIPPET_CHARS),
                }
            })
            .collect())
    }
}

impl SourcePlugin for JsSourcePlugin {
    fn info(&self) -> PluginInfo {
        let ex = self.exports();
        let mut info = super::registry::manifest_info(&self.manifest);
        info.runtime = "js".into();
        info.needs_engine = !ex.resolve;
        info.capabilities = PluginCapabilities {
            search: ex.search,
            recommend: ex.search || ex.recommend,
            resolve: true,
            download: true,
            // A script gets the wanted kind and picks its own Shorts.
            shorts: ex.search || ex.recommend,
        };
        info
    }

    fn search(
        &self,
        ctx: &PluginContext<'_>,
        query: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        if !self.exports().search {
            return Ok(Vec::new());
        }
        let out = self.script.call(
            "search",
            serde_json::json!([query, { "limit": limit, "offset": offset, "kind": ctx.want.as_str() }]),
            SEARCH_TIMEOUT,
        )?;
        self.to_items(out, limit)
    }

    fn recommend(
        &self,
        ctx: &PluginContext<'_>,
        seed_queries: &[String],
        limit: u32,
        offset: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        if !self.exports().recommend {
            return default_recommend(self, ctx, seed_queries, limit, offset);
        }
        let out = self.script.call(
            "recommend",
            serde_json::json!([seed_queries, { "limit": limit, "offset": offset, "kind": ctx.want.as_str() }]),
            SEARCH_TIMEOUT,
        )?;
        self.to_items(out, limit)
    }

    /// With its own `resolve()`, the plugin's links are downloaded as found,
    /// since yt-dlp may not know the site at all.
    fn download(
        &self,
        ctx: &PluginContext<'_>,
        url: &str,
        dest_dir: &std::path::Path,
        title: Option<&str>,
    ) -> Result<String, String> {
        if !self.exports().resolve {
            return super::default_ytdlp_download(ctx, url, dest_dir, title);
        }
        let mut info = self.resolve(ctx, url)?;
        let own: Vec<String> = self
            .manifest
            .domains
            .iter()
            .chain(&self.manifest.hosts)
            .cloned()
            .collect();
        super::attach_stream_session(&mut info, &own);
        super::download_resolved(ctx, &info, dest_dir, title)
    }

    fn resolve(&self, ctx: &PluginContext<'_>, url: &str) -> Result<RemoteStreamInfo, String> {
        if !self.exports().resolve {
            let mut info = default_ytdlp_resolve(ctx, &self.manifest.id, url, None)?;
            info.stream_headers =
                super::registry::with_manifest_headers(&self.manifest, info.stream_headers);
            return Ok(info);
        }
        let out = self
            .script
            .call("resolve", serde_json::json!([url]), RESOLVE_TIMEOUT)?;
        let s: JsStream = serde_json::from_value(out)
            .map_err(|e| format!("resolve() phải trả về {{ streamUrl, ... }}: {e}"))?;
        if !is_http_url(&s.stream_url) {
            return Err("resolve() trả về streamUrl không hợp lệ".into());
        }
        Ok(RemoteStreamInfo {
            plugin_id: self.manifest.id.clone(),
            // The script's own "video" / "short" wins over the app's guess.
            media_kind: s
                .kind
                .filter(|k| k == "video" || k == "short")
                .unwrap_or_default(),
            title: s.title.unwrap_or_default(),
            stream_url: s.stream_url,
            audio_url: opt_http(s.audio_url),
            referer: opt_http(s.referer),
            user_agent: s.user_agent.filter(|u| u.len() <= 512),
            subtitles: s
                .subtitles
                .into_iter()
                .filter(|st| is_http_url(&st.url))
                .map(|st| RemoteSubtitle {
                    label: st.label.unwrap_or_else(|| st.lang.clone()),
                    lang: st.lang,
                    url: st.url,
                })
                .collect(),
            webpage_url: url.to_string(),
            thumbnail: opt_http(s.thumbnail),
            duration: s
                .duration
                .filter(|d| d.is_finite() && *d >= 0.0)
                .unwrap_or(0.0),
            uploader: s.uploader,
            tags: s.tags,
            details: s.details.sanitize(details::DESCRIPTION_CHARS),
            stream_headers: super::registry::with_manifest_headers(
                &self.manifest,
                s.headers.into_iter().collect(),
            ),
            stream_session: None,
        })
    }
}

/// Same as the trait's default `recommend`: one search per seed, in parallel.
fn default_recommend(
    plugin: &JsSourcePlugin,
    ctx: &PluginContext<'_>,
    seed_queries: &[String],
    limit: u32,
    offset: u32,
) -> Result<Vec<RemoteVideoItem>, String> {
    if seed_queries.is_empty() || !plugin.exports().search {
        return Ok(Vec::new());
    }
    let per_seed = (limit / seed_queries.len().max(1) as u32).max(3);
    let parts: Vec<Vec<RemoteVideoItem>> = std::thread::scope(|s| {
        let handles: Vec<_> = seed_queries
            .iter()
            .map(|q| s.spawn(move || plugin.search(ctx, q, per_seed, offset).unwrap_or_default()))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_default())
            .collect()
    });
    Ok(parts.into_iter().flatten().collect())
}

/// Checks a downloaded script before it is installed: size, hash and that it
/// loads and implements at least one hook.
pub fn verify_script(
    m: &PluginManifest,
    bytes: &[u8],
    expected_sha256: Option<&str>,
) -> Result<String, String> {
    if bytes.len() > MAX_SCRIPT_BYTES {
        return Err("Mã plugin vượt quá 2 MB".into());
    }
    if let Some(expected) = expected_sha256 {
        let actual = sha256_hex(bytes);
        if !actual.eq_ignore_ascii_case(expected.trim()) {
            return Err("Mã plugin không khớp mã băm SHA-256 trong Registry".into());
        }
    }
    let source = String::from_utf8(bytes.to_vec()).map_err(|_| "Mã plugin phải là UTF-8")?;
    let script = JsScript::from_manifest(m, source.clone(), std::env::temp_dir());
    let ex = script.exports()?;
    if !ex.search && !ex.recommend && !ex.resolve {
        return Err(
            "Plugin phải định nghĩa ít nhất một hàm search(), recommend() hoặc resolve()".into(),
        );
    }
    Ok(source)
}
