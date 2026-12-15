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
