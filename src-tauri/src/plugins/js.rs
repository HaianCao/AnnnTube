//! JavaScript plugin runtime (QuickJS via `rquickjs`).
//!
//! A JS source plugin is a single script that defines any of these global
//! functions (sync or `async`):
//!
//! ```js
//! async function search(query, { limit, offset }) { return [/* items */]; }
//! async function suggest(query, { limit }) { return [/* words to search for */]; }
//! async function recommend(seeds, { limit, offset, follow }) { return [/* items */]; }
//! async function feed({ limit, cursor }) { return { items: [], cursor }; }
//! async function resolve(url) { return { streamUrl, title, ... }; }
//! ```
//!
//! The options of the listing hooks also carry `lang` and `region` (`"vi"`,
//! `"VN"`; either may be empty), for sources that tailor results to them.
//!
//! Scripts run in a fresh sandboxed QuickJS context per call: no file system,
//! no process access, a memory cap and a wall-clock deadline. The only way out
//! is the `annn` host object, and each part of it is gated by a permission the
//! manifest declares:
//!
//! - `annn.http.request / get / getJson / requestAll` — permission `network`,
//!   and only to the plugin's `domains` + `hosts`. `requestAll([...])` sends
//!   up to 6 requests at a time and returns their responses in order (a
//!   failed one as `{ status: 0, error }`). `bodyBase64` sends bytes, and
//!   `responseType: "base64"` returns the body as base64.
//! - `annn.account.signedIn`, and `account: true` on a request, which is then
//!   sent with the cookies of the user's account — permission `account`, only
//!   to the plugin's `domains`; the script never sees the cookies (`account`).
//! - `annn.storage.get / set / remove` — permission `storage`, a small
//!   per-plugin key/value file.
//! - `annn.log(...)` — always available.
//! - `annn.settings.get(key)` / `.all()` — always available: what the user
//!   set in the form the manifest's `settings` declare (see `settings`).
//! - `annn.base64.encode / decode` (UTF-8 text), `annn.crypto.sha256(text)`
//!   and `annn.crypto.hmacSha256(key, text)` (hex), and the globals `URL`,
//!   `URLSearchParams`, `atob` and `btoa` — always available (`jsutil`).

use super::account::AccountCookies;
use super::details::{self, MediaDetails};
use super::registry::PluginManifest;
use super::{
    classify_media_kind, default_ytdlp_resolve, PluginCapabilities, PluginContext, PluginInfo,
    RemoteStreamInfo, RemoteSubtitle, RemoteVideoItem, SourcePlugin,
};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use rquickjs::{Context, Ctx, Exception, Function, Promise, Runtime};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const PERM_NETWORK: &str = "network";
pub const PERM_STORAGE: &str = "storage";
/// Lets `network` reach this machine and the local network (a home media
/// server, say). Without it a request to such an address is refused, even
/// when a declared domain resolves to one.
pub const PERM_LOCAL_NETWORK: &str = "local_network";
/// Lets requests be sent as the user, once they signed in to the source in the
/// app.
pub const PERM_ACCOUNT: &str = "account";
pub const KNOWN_PERMISSIONS: &[&str] =
    &[PERM_NETWORK, PERM_STORAGE, PERM_LOCAL_NETWORK, PERM_ACCOUNT];

const MEMORY_LIMIT: usize = 64 * 1024 * 1024;
const STACK_LIMIT: usize = 1024 * 1024;
const MAX_SCRIPT_BYTES: usize = 2 * 1024 * 1024;
const MAX_RESPONSE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_REQUESTS_PER_CALL: u32 = 60;
const MAX_STORAGE_BYTES: usize = 256 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const SEARCH_TIMEOUT: Duration = Duration::from_secs(20);
/// The user goes on typing meanwhile.
const SUGGEST_TIMEOUT: Duration = Duration::from_secs(4);
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(25);

/// Glue between plugin code and the Rust host. Runs before the plugin script.
const PRELUDE: &str = r#"
(() => {
  const host = globalThis.__annn_host;
  delete globalThis.__annn_host;
  const web = globalThis.__annn_web(host);
  delete globalThis.__annn_web;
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
    requestAll(list) {
      if (!Array.isArray(list)) throw new Error("requestAll() takes an array of requests");
      const opts = list.map((o) => (typeof o === "string" ? { url: o } : o || {}));
      return JSON.parse(host.httpAll(JSON.stringify(opts)));
    },
    getJson(url, opts) {
      const r = http.get(url, opts);
      if (r.status < 200 || r.status >= 300) {
        // A coded message the app translates, naming the server but not the
        // whole address (its query can be long and carry the search).
        const m = /^[a-z][a-z0-9+.-]*:\/\/([^/?#]+)/i.exec(String(url));
        const err = r.status >= 500 ? "plugin.httpBusy" : "plugin.httpStatus";
        throw new Error(JSON.stringify({ err, p: { host: m ? m[1] : String(url), status: String(r.status) } }));
      }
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
  const settingsValues = Object.freeze(JSON.parse(host.settings || "{}"));
  const settings = Object.freeze({
    get(key) { return settingsValues[String(key)]; },
    all() { return Object.assign({}, settingsValues); },
  });
  const annn = Object.freeze({
    settings,
    account: Object.freeze({ signedIn: host.signedIn }),
    http: Object.freeze(http),
    storage: Object.freeze(storage),
    log: (...args) => host.log(fmt(args)),
    base64: web.base64,
    crypto: web.crypto,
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
  if (typeof fn !== "function") throw new Error("The plugin has no function " + name + "()");
  const out = await fn(...JSON.parse(argsJson));
  return JSON.stringify(out === undefined ? null : out);
})
"#;

const EXPORTS: &str = r#"JSON.stringify({
  search: typeof globalThis.search === "function",
  recommend: typeof globalThis.recommend === "function",
  resolve: typeof globalThis.resolve === "function",
  related: typeof globalThis.related === "function",
  collection: typeof globalThis.collection === "function",
  searchCollections: typeof globalThis.searchCollections === "function",
  feed: typeof globalThis.feed === "function",
  suggest: typeof globalThis.suggest === "function",
  captions: typeof globalThis.captions === "function" && typeof globalThis.captionsRead === "function",
})"#;

/// Which hooks a script implements, found by evaluating it once.
#[derive(Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JsExports {
    pub search: bool,
    pub recommend: bool,
    pub resolve: bool,
    #[serde(default)]
    pub related: bool,
    #[serde(default)]
    pub collection: bool,
    #[serde(default, rename = "searchCollections")]
    pub search_collections: bool,
    #[serde(default)]
    pub feed: bool,
    #[serde(default)]
    pub suggest: bool,
    #[serde(default)]
    pub captions: bool,
}

impl JsExports {
    fn any(&self) -> bool {
        self.search
            || self.recommend
            || self.resolve
            || self.related
            || self.collection
            || self.search_collections
            || self.feed
    }
}

/// Everything a running script is allowed to touch.
struct HostEnv {
    plugin_id: String,
    /// `None` when the plugin lacks the `network` permission.
    allowed_hosts: Option<Vec<String>>,
    /// `None` when the plugin lacks the `storage` permission.
    storage_path: Option<PathBuf>,
    /// The plugin has `local_network`: private and loopback addresses are allowed.
    local_network: bool,
    /// The signed-in user's cookies, when the plugin may use them.
    account: Option<Arc<AccountCookies>>,
    /// The user's settings for the plugin, as JSON, read when the call starts.
    settings_json: String,
    /// The user's keys among them, which do not belong in the log.
    secrets: Vec<String>,
    deadline: Instant,
    requests: AtomicU32,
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
    /// Bytes to send, as base64 (in place of `body`).
    #[serde(default, rename = "bodyBase64")]
    body_base64: Option<String>,
    /// `"base64"` returns the body as base64, for binary responses.
    #[serde(default, rename = "responseType")]
    response_type: Option<String>,
    #[serde(default, rename = "timeoutMs")]
    timeout_ms: Option<u64>,
    /// Send it as the signed-in user.
    #[serde(default)]
    account: bool,
}

#[derive(Serialize)]
struct HttpResponse {
    status: u16,
    url: String,
    headers: HashMap<String, String>,
    body: String,
}

/// Requests of one `requestAll` sent at the same time.
const PARALLEL_REQUESTS: usize = 6;

/// Redirect hops a plugin request may take.
const MAX_REDIRECTS: u32 = 5;

/// Whether `ip` is an address on the internet, as opposed to this machine,
/// the local network, or a reserved range (cloud metadata at 169.254.169.254
/// included).
pub fn is_public_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || a == 0
                // Shared address space (carrier-grade NAT), 100.64.0.0/10.
                || (a == 100 && (b & 0xc0) == 64)
                // Between a network and its provider, 192.0.0.0/24. The range
                // for measurements (198.18.0.0/15) is let through: some
                // proxies answer every name with an address of it.
                || (a == 192 && b == 0 && c == 0)
                // Reserved for future use, 240.0.0.0/4.
                || a >= 240)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(v4));
            }
            // An IPv4 address behind a network's NAT64, 64:ff9b::/96.
            if let [0x64, 0xff9b, 0, 0, 0, 0, a, b] = v6.segments() {
                let v4 = (u32::from(a) << 16) | u32::from(b);
                return is_public_ip(IpAddr::V4(v4.into()));
            }
            // One inside an address of old tunnels, 2002::/16 and ::/96.
            if let [0x2002, a, b, ..] | [0, 0, 0, 0, 0, 0, a, b] = v6.segments() {
                let v4 = (u32::from(a) << 16) | u32::from(b);
                return is_public_ip(IpAddr::V4(v4.into()));
            }
            let first = v6.segments()[0];
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // Unique local, fc00::/7.
                || (first & 0xfe00) == 0xfc00
                // Link-local, fe80::/10, and the older fec0::/10.
                || (first & 0xff80) == 0xfe80)
        }
    }
}

/// A plugin may only reach http(s) URLs on the domains its manifest declares,
/// and, unless it has `local_network`, only addresses on the internet. Names
/// are held to that when they are resolved (`PublicOnlyResolver`); an address
/// written in the URL is checked here.
fn check_plugin_url(
    url: &reqwest::Url,
    allowed: &[String],
    local_network: bool,
) -> Result<(), String> {
    if !matches!(url.scheme(), "https" | "http") {
        return Err("Only http and https URLs are supported".into());
    }
    let host = url.host_str().unwrap_or_default();
    if !super::headers::host_allowed(host, allowed) {
        return Err(format!(
            "The plugin may not reach '{host}' (only: {})",
            allowed.join(", ")
        ));
    }
    // An IPv6 address comes in brackets, "[::1]".
    let literal = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<std::net::IpAddr>()
        .ok();
    if !local_network && literal.is_some_and(|ip| !is_public_ip(ip)) {
        return Err(local_network_refused(host));
    }
    Ok(())
}

fn local_network_refused(host: &str) -> String {
    format!("The plugin needs the 'local_network' permission to reach this computer or the local network ('{host}')")
}

/// Resolves names as usual but keeps only internet addresses, so a declared
/// domain that points at this machine or the local network (DNS rebinding)
/// cannot be reached. Checked at connect time, so a name cannot change
/// between a check and the request.
struct PublicOnlyResolver;

impl reqwest::dns::Resolve for PublicOnlyResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let lookup = host.clone();
            let addrs: Vec<std::net::SocketAddr> =
                tauri::async_runtime::spawn_blocking(move || {
                    std::net::ToSocketAddrs::to_socket_addrs(&(lookup.as_str(), 0))
                        .map(|a| a.collect::<Vec<_>>())
                })
                .await
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
                    e.to_string().into()
                })??;
            let public: Vec<_> = addrs.into_iter().filter(|a| is_public_ip(a.ip())).collect();
            if public.is_empty() {
                return Err(local_network_refused(&host).into());
            }
            Ok(Box::new(public.into_iter()) as reqwest::dns::Addrs)
        })
    }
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
/// `HostEnv::http`), and without `local_network` it only connects to
/// internet addresses (`PublicOnlyResolver`).
fn plugin_http_client(local_network: bool) -> &'static reqwest::blocking::Client {
    static PUBLIC: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    static LOCAL: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    let build = |public_only: bool| {
        let mut builder = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            // A proxy would resolve names itself, out of the resolver's reach.
            .no_proxy();
        if public_only {
            builder = builder.dns_resolver(Arc::new(PublicOnlyResolver));
        }
        // Never fall back to a client without the resolver.
        builder.build().map_err(|e| e.to_string())
    };
    let cell = if local_network { &LOCAL } else { &PUBLIC };
    // A client that cannot be built (no TLS backend) is a bug found at once in testing.
    cell.get_or_init(|| build(!local_network).expect("plugin HTTP client"))
}

impl HostEnv {
    fn http(&self, raw: &str) -> Result<String, String> {
        let req: HttpRequest =
            serde_json::from_str(raw).map_err(|e| format!("Invalid http options: {e}"))?;
        serde_json::to_string(&self.send(req)?).map_err(|e| e.to_string())
    }

    /// `requestAll`: the requests of a JSON array, a few at a time on their
    /// own threads, answered in order; one that fails is `{status: 0, error}`.
    fn http_all(&self, raw: &str) -> Result<String, String> {
        if self.allowed_hosts.is_none() {
            return Err("The plugin has not declared the 'network' permission".into());
        }
        let reqs: Vec<HttpRequest> =
            serde_json::from_str(raw).map_err(|e| format!("Invalid http options: {e}"))?;
        let mut out = Vec::with_capacity(reqs.len());
        let mut reqs = reqs.into_iter().peekable();
        while reqs.peek().is_some() {
            let batch: Vec<HttpRequest> = reqs.by_ref().take(PARALLEL_REQUESTS).collect();
            let answers: Vec<Result<HttpResponse, String>> = std::thread::scope(|scope| {
                let running: Vec<_> = batch
                    .into_iter()
                    .map(|req| scope.spawn(move || self.send(req)))
                    .collect();
                running
                    .into_iter()
                    .map(|h| {
                        h.join()
                            .unwrap_or_else(|_| Err("The request failed".into()))
                    })
                    .collect()
            });
            out.extend(answers.into_iter().map(|a| match a {
                Ok(resp) => serde_json::to_value(resp).unwrap_or_default(),
                Err(error) => serde_json::json!({ "status": 0, "error": error }),
            }));
        }
        serde_json::to_string(&out).map_err(|e| e.to_string())
    }

    fn send(&self, req: HttpRequest) -> Result<HttpResponse, String> {
        let Some(allowed) = &self.allowed_hosts else {
            return Err("The plugin has not declared the 'network' permission".into());
        };
        let url =
            reqwest::Url::parse(req.url.trim()).map_err(|_| format!("Invalid URL: {}", req.url))?;
        check_plugin_url(&url, allowed, self.local_network)?;
        if self.requests.fetch_add(1, Ordering::Relaxed) >= MAX_REQUESTS_PER_CALL {
            return Err("The plugin sent too many requests in one call".into());
        }
        if req.account && self.account.is_none() {
            return Err("The user is not signed in, or the plugin has not declared the 'account' permission".into());
        }
        let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(15_000).clamp(500, 20_000));

        let method = req.method.as_deref().unwrap_or("GET").to_ascii_uppercase();
        let method = match method.as_str() {
            "GET" => reqwest::Method::GET,
            "POST" => reqwest::Method::POST,
            "HEAD" => reqwest::Method::HEAD,
            other => return Err(format!("Unsupported HTTP method: {other}")),
        };
        // Redirects are followed here, one hop at a time, so every hop is held
        // to the declared domains. A client that followed them by itself
        // would let a page on an allowed domain send the plugin anywhere,
        // including this machine and the local network.
        let mut url = url;
        let mut method = method;
        let mut body: Option<Vec<u8>> = match &req.body_base64 {
            Some(b64) => Some(super::jsutil::base64_decode(b64)?),
            None => req.body.map(String::into_bytes),
        };
        let mut hops = 0;
        let resp = loop {
            // For each hop: several slow ones must not outlast the call.
            let remaining = self.deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("The plugin ran out of time".into());
            }
            let mut builder = plugin_http_client(self.local_network)
                .request(method.clone(), url.clone())
                .timeout(timeout.min(remaining));
            // Asked for each hop: a redirect may lead to another site.
            let cookies = self
                .account
                .as_ref()
                .filter(|_| req.account)
                .and_then(|a| a.header(&url, crate::utils::now_ms() / 1000));
            if let Some(cookies) = &cookies {
                let mut value = reqwest::header::HeaderValue::from_str(cookies)
                    .map_err(|_| "The account's cookies cannot be sent".to_string())?;
                value.set_sensitive(true);
                builder = builder.header(reqwest::header::COOKIE, value);
            }
            let mut has_ua = false;
            for (k, v) in &req.headers {
                let key = k.trim().to_ascii_lowercase();
                if matches!(
                    key.as_str(),
                    "host" | "content-length" | "connection" | "transfer-encoding"
                ) {
                    continue;
                }
                if req.account && key == "cookie" {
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
            let resp = builder.send().map_err(|e| {
                // The reason (a refused address, say) is in the error's sources.
                let mut text = format!("Request failed: {e}");
                let mut source = std::error::Error::source(&e);
                while let Some(cause) = source {
                    text.push_str(&format!(": {cause}"));
                    source = cause.source();
                }
                text
            })?;
            let Some(next) = redirect_target(&resp) else {
                break resp;
            };
            hops += 1;
            if hops > MAX_REDIRECTS {
                return Err("Too many redirects".into());
            }
            check_plugin_url(&next, allowed, self.local_network)?;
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
            // The script is not given the account's cookies this way either.
            .filter(|(k, _)| !req.account || *k != reqwest::header::SET_COOKIE)
            .filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string())))
            .collect();
        let mut bytes = Vec::new();
        // One byte over the limit tells a cut response from one that just fits.
        resp.take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Reading the response failed: {e}"))?;
        if bytes.len() as u64 > MAX_RESPONSE_BYTES {
            return Err(format!(
                "The response is larger than {} MB",
                MAX_RESPONSE_BYTES / (1024 * 1024)
            ));
        }
        let body = if req.response_type.as_deref() == Some("base64") {
            super::jsutil::base64_encode(&bytes)
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        };
        Ok(HttpResponse {
            status,
            url: final_url,
            headers,
            body,
        })
    }

    /// Held while a storage file is read or changed: several functions of one
    /// plugin run at the same time and share its file.
    fn storage_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn storage_map(path: &Path) -> HashMap<String, String> {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn storage_get(&self, key: &str) -> Result<String, String> {
        let Some(path) = &self.storage_path else {
            return Err("The plugin has not declared the 'storage' permission".into());
        };
        let _lock = Self::storage_lock();
        Ok(Self::storage_map(path).remove(key).unwrap_or_default())
    }

    fn storage_set(&self, key: &str, value: &str) -> Result<(), String> {
        let Some(path) = &self.storage_path else {
            return Err("The plugin has not declared the 'storage' permission".into());
        };
        if key.is_empty() || key.len() > 128 {
            return Err("A storage key must be 1–128 characters".into());
        }
        let _lock = Self::storage_lock();
        let mut map = Self::storage_map(path);
        if value.is_empty() {
            map.remove(key);
        } else {
            map.insert(key.to_string(), value.to_string());
        }
        let json = serde_json::to_vec(&map).map_err(|e| e.to_string())?;
        if json.len() > MAX_STORAGE_BYTES {
            return Err("Storage is over its 256 KB limit".into());
        }
        crate::utils::write_atomic(path, &json).map_err(|e| format!("Could not write storage: {e}"))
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
            err!("plugin.unknownError")
        } else {
            msg
        };
    }
    if let Some(s) = value.as_string().and_then(|s| s.to_string().ok()) {
        return s;
    }
    if value.is_null() || value.is_undefined() {
        // An uncatchable interrupt from the deadline handler surfaces this way.
        return err!("plugin.timeout");
    }
    ctx.json_stringify(value)
        .ok()
        .flatten()
        .and_then(|s| s.to_string().ok())
        .unwrap_or_else(|| err!("plugin.unknownError"))
}

fn install_host<'js>(ctx: &Ctx<'js>, env: Arc<HostEnv>) -> rquickjs::Result<()> {
    let host = rquickjs::Object::new(ctx.clone())?;
    host.set("pluginId", env.plugin_id.clone())?;
    host.set("settings", env.settings_json.clone())?;
    host.set("signedIn", env.account.is_some())?;

    let e = env.clone();
    host.set(
        "http",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, raw: String| {
            e.http(&raw).map_err(|m| Exception::throw_message(&ctx, &m))
        })?,
    )?;
    let e = env.clone();
    host.set(
        "httpAll",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, raw: String| {
            e.http_all(&raw)
                .map_err(|m| Exception::throw_message(&ctx, &m))
        })?,
    )?;
    install_web(ctx, &host)?;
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
    let (id, secrets) = (env.plugin_id.clone(), env.secrets.clone());
    host.set(
        "log",
        Function::new(ctx.clone(), move |msg: String| {
            super::logs::log(&id, &without(&secrets, &msg));
        })?,
    )?;
    ctx.globals().set("__annn_host", host)?;
    Ok(())
}

/// The host functions behind `URL`, `atob` and friends (see `jsutil`).
fn install_web<'js>(ctx: &Ctx<'js>, host: &rquickjs::Object<'js>) -> rquickjs::Result<()> {
    use super::jsutil;
    fn thrown<'js, T>(ctx: &Ctx<'js>, r: Result<T, String>) -> rquickjs::Result<T> {
        r.map_err(|m| Exception::throw_message(ctx, &m))
    }
    host.set(
        "urlParse",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, href: String, base: String| {
            thrown(&ctx, jsutil::url_parse(&href, &base))
        })?,
    )?;
    host.set(
        "btoa",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, s: String| {
            thrown(&ctx, jsutil::btoa(&s))
        })?,
    )?;
    host.set(
        "atob",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, s: String| {
            thrown(&ctx, jsutil::atob(&s))
        })?,
    )?;
    host.set(
        "b64enc",
        Function::new(ctx.clone(), |s: String| jsutil::base64_encode(s.as_bytes()))?,
    )?;
    host.set(
        "b64dec",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, s: String| {
            let bytes = thrown(&ctx, jsutil::base64_decode(&s))?;
            Ok::<_, rquickjs::Error>(String::from_utf8_lossy(&bytes).into_owned())
        })?,
    )?;
    host.set(
        "sha256",
        Function::new(ctx.clone(), |s: String| jsutil::sha256_hex(&s))?,
    )?;
    host.set(
        "hmac",
        Function::new(ctx.clone(), |key: String, s: String| {
            jsutil::hmac_sha256_hex(&key, &s)
        })?,
    )?;
    ctx.globals().set(
        "__annn_web",
        ctx.eval::<rquickjs::Function, _>(jsutil::WEB_PRELUDE)?,
    )?;
    Ok(())
}

/// A compiled-on-demand JS plugin script plus the permissions it was granted.
#[derive(Clone)]
pub struct JsScript {
    pub plugin_id: String,
    pub source: Arc<str>,
    pub allowed_hosts: Option<Vec<String>>,
    pub storage_path: Option<PathBuf>,
    pub local_network: bool,
    /// The plugin has `account`: it may send requests as the signed-in user.
    pub may_use_account: bool,
    account: Option<Arc<AccountCookies>>,
    /// The manifest's settings and the file their values are saved in.
    pub settings: Option<(Arc<Vec<super::settings::SettingField>>, PathBuf)>,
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
            local_network: m.permissions.iter().any(|p| p == PERM_LOCAL_NETWORK),
            may_use_account: m.permissions.iter().any(|p| p == PERM_ACCOUNT),
            account: None,
            settings: None,
        }
    }

    /// The keys and tokens the user saved for it, which no message may show.
    pub fn secrets(&self) -> Vec<String> {
        let Some((fields, path)) = &self.settings else {
            return Vec::new();
        };
        let values = super::settings::effective(fields, path);
        fields
            .iter()
            .filter(|f| f.kind == "secret")
            // Scripts trim what was pasted.
            .filter_map(|f| values.get(&f.key)?.as_str().map(str::trim))
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect()
    }

    /// `text` as it may be shown: an error can repeat the link that was asked,
    /// and a service what it was given, with a key of the user's in it.
    pub fn without_secrets(&self, text: &str) -> String {
        without(&self.secrets(), text)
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
            local_network: self.local_network,
            account: self.account.clone(),
            settings_json: match &self.settings {
                Some((fields, path)) => {
                    serde_json::Value::Object(super::settings::effective(fields, path)).to_string()
                }
                None => "{}".into(),
            },
            secrets: self.secrets(),
            deadline,
            requests: AtomicU32::new(0),
        });
        context.with(|ctx| {
            install_host(&ctx, env).map_err(|e| js_error(&ctx, e))?;
            ctx.eval::<(), _>(PRELUDE).map_err(|e| js_error(&ctx, e))?;
            ctx.eval::<(), _>(self.source.as_bytes().to_vec())
                .map_err(|e| err!("plugin.load", e = js_error(&ctx, e)))?;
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
        let out = self
            .call_unlogged(name, args, timeout)
            .map_err(|e| without(&self.secrets(), &e));
        if let Err(e) = &out {
            super::logs::error(&self.plugin_id, &format!("{name}(): {e}"));
        }
        out
    }

    fn call_unlogged(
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
                    format!("{name}() returned a Promise that never settles")
                }
                other => js_error(ctx, other),
            })
        })?;
        serde_json::from_str(&raw).map_err(|e| format!("{name}() returned invalid data: {e}"))
    }
}

/// What `encodeURIComponent` escapes.
const IN_LINK: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b'!')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// `text` with each of `secrets` blotted out, also as it is written in a link.
fn without(secrets: &[String], text: &str) -> String {
    let mut out = text.to_string();
    // One of a few letters is no key, and would blot out half the text.
    let mut keys: Vec<&String> = secrets.iter().filter(|s| s.len() >= 4).collect();
    // The longest first: one may be the beginning of another.
    keys.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for secret in keys {
        let in_link = utf8_percent_encode(secret, IN_LINK).to_string();
        out = out.replace(secret, "***").replace(&in_link, "***");
    }
    out
}

/// How long a script that could not be looked at is left alone. On a busy
/// computer the look may only have run out of time; one that never ends would
/// hold up all the app does if it were looked at each time.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// What a script has, and for one that could not be looked at, when to try again.
type Looked = (JsExports, Option<Instant>);

/// Cache of probed exports, keyed by plugin id + script hash.
fn exports_cache() -> &'static Mutex<HashMap<String, Looked>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Looked>>> = OnceLock::new();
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
    if let Some((exports, again)) = exports_cache()
        .lock()
        .ok()
        .and_then(|c| c.get(&key).copied())
    {
        if again.is_none_or(|at| Instant::now() < at) {
            return exports;
        }
    }
    let looked = match script.exports() {
        Ok(exports) => (exports, None),
        Err(err) => {
            super::logs::error(&script.plugin_id, &err);
            (JsExports::default(), Some(Instant::now() + LOOK_AGAIN))
        }
    };
    if let Ok(mut c) = exports_cache().lock() {
        c.insert(key, looked);
    }
    looked.0
}

/// A whole number from a script, or nothing when it gave something else.
fn lenient_u32<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_f64()
        .filter(|n| n.is_finite() && *n >= 0.0 && *n <= u32::MAX as f64)
        .map(|n| n as u32))
}

/// A text from a script, where a number is one too; nothing for anything else.
fn lenient_text<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

/// A number from a script, or nothing when it gave something else.
fn lenient_f64<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_f64())
}

/// The texts of a list from a script; none when it gave something else.
fn lenient_texts<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(texts_in(&serde_json::Value::deserialize(d)?))
}

/// The subtitles of a stream that can be read.
fn lenient_subtitles<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<JsSubtitle>, D::Error> {
    let all = Option::<Vec<serde_json::Value>>::deserialize(d)?.unwrap_or_default();
    Ok(all
        .into_iter()
        .filter_map(|s| serde_json::from_value(s).ok())
        .collect())
}

/// Item shape a plugin returns from `search` / `recommend`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsItem {
    #[serde(default, deserialize_with = "lenient_text")]
    id: Option<String>,
    title: String,
    url: String,
    #[serde(default, deserialize_with = "lenient_text")]
    thumbnail: Option<String>,
    #[serde(default, deserialize_with = "lenient_f64")]
    duration: Option<f64>,
    #[serde(default, deserialize_with = "lenient_text")]
    uploader: Option<String>,
    #[serde(default, deserialize_with = "lenient_texts")]
    tags: Vec<String>,
    /// `"video"` or `"short"`; guessed from URL/title/duration when absent.
    /// `"channel"`, `"playlist"` or `"series"` make it a collection that
    /// opens as a list (e.g. a series' seasons inside the series).
    #[serde(default, deserialize_with = "lenient_text")]
    kind: Option<String>,
    /// A collection's number of entries.
    #[serde(default, rename = "itemCount", deserialize_with = "lenient_u32")]
    item_count: Option<u32>,
    /// An episode's number.
    #[serde(default, deserialize_with = "lenient_u32")]
    episode: Option<u32>,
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
    #[serde(default, deserialize_with = "lenient_text")]
    title: Option<String>,
    #[serde(default)]
    referer: Option<String>,
    #[serde(default)]
    user_agent: Option<String>,
    #[serde(default, deserialize_with = "lenient_subtitles")]
    subtitles: Vec<JsSubtitle>,
    /// "video" or "short", when the script knows.
    #[serde(default)]
    kind: Option<String>,
    /// Extra headers for the streams (see `super::headers`); bad ones are dropped.
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default, deserialize_with = "lenient_text")]
    thumbnail: Option<String>,
    #[serde(default, deserialize_with = "lenient_f64")]
    duration: Option<f64>,
    #[serde(default, deserialize_with = "lenient_text")]
    uploader: Option<String>,
    #[serde(default, deserialize_with = "lenient_texts")]
    tags: Vec<String>,
    #[serde(flatten)]
    details: JsDetails,
}

fn is_http_url(u: &str) -> bool {
    let t = u.trim();
    crate::utils::is_web_link(t) && t.len() <= 4096
}

/// The texts in a list from outside; what is not one is left out.
fn texts_in(list: &serde_json::Value) -> Vec<String> {
    let texts = list.as_array().into_iter().flatten();
    texts
        .filter_map(|t| Some(t.as_str()?.to_string()))
        .collect()
}

/// The words the page of `spec` offers for `query`, asked under the rules a
/// script's own requests keep to, on `domains` only.
pub(super) fn suggested_by_page(
    plugin_id: &str,
    domains: &[String],
    spec: &super::registry::SuggestPage,
    query: &str,
    locale: &crate::platform::Locale,
) -> Result<Vec<String>, String> {
    let env = HostEnv {
        plugin_id: plugin_id.into(),
        allowed_hosts: Some(domains.to_vec()),
        storage_path: None,
        local_network: false,
        account: None,
        settings_json: "{}".into(),
        secrets: Vec::new(),
        deadline: Instant::now() + SUGGEST_TIMEOUT,
        requests: AtomicU32::new(0),
    };
    let url = spec.link(query, &locale.lang, &locale.region);
    let asked = serde_json::from_value(serde_json::json!({ "url": url }));
    let answer = env
        .send(asked.map_err(|e| e.to_string())?)
        .and_then(|r| match r.status {
            200 => serde_json::from_str(&r.body).map_err(|e| e.to_string()),
            other => Err(format!("status {other}")),
        });
    match answer {
        Ok(page) => Ok(texts_in(&spec.words(&page))),
        Err(e) => {
            super::logs::error(plugin_id, &format!("suggest: {e}"));
            Err(e)
        }
    }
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

    /// Calls a hook of the script, as the signed-in user when it may act so.
    fn call(
        &self,
        ctx: &PluginContext<'_>,
        name: &str,
        args: serde_json::Value,
        timeout: Duration,
    ) -> Result<serde_json::Value, String> {
        if !self.script.may_use_account {
            return self.script.call(name, args, timeout);
        }
        // Before the call's own time starts: the first look at the account in
        // a run takes a moment.
        let mut script = self.script.clone();
        script.account = ctx.cookies.account(ctx.app).map(Arc::new);
        script.call(name, args, timeout)
    }

    fn short_only(&self) -> bool {
        super::only_shorts(&self.manifest.media_types)
    }

    fn to_items(
        &self,
        value: serde_json::Value,
        limit: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        let raw: Vec<serde_json::Value> = match value {
            serde_json::Value::Array(a) => a,
            serde_json::Value::Null => Vec::new(),
            _ => return Err("The plugin must return an array of results".into()),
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
                                .map(|h| super::headers::host_allowed(h, &self.manifest.domains))
                        })
                        .unwrap_or(false)
            })
            .take(limit as usize)
            .map(|it| {
                let duration = it
                    .duration
                    .filter(|d| d.is_finite() && *d >= 0.0)
                    .unwrap_or(0.0);
                let collection_kind = it
                    .kind
                    .as_deref()
                    .and_then(super::CollectionKind::parse)
                    .map(|k| k.as_str().to_string());
                let media_kind = match it.kind.as_deref() {
                    _ if collection_kind.is_some() => "collection".to_string(),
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
                    collection_kind,
                    item_count: it.item_count,
                    episode: it.episode,
                    origin: None,
                    details: it.details.sanitize(details::SNIPPET_CHARS),
                }
            })
            .collect())
    }
}

impl JsSourcePlugin {
    /// Reads what `feed()` returned: `{ items, cursor }` or just the items
    /// (the end of the feed).
    fn to_feed_page(&self, out: serde_json::Value, limit: u32) -> Result<super::FeedPage, String> {
        match out {
            serde_json::Value::Object(mut o) => {
                let cursor = o
                    .get("cursor")
                    .and_then(|c| c.as_str())
                    .map(|c| c.chars().take(2000).collect::<String>())
                    .filter(|c| !c.is_empty());
                let items = self.to_items(o.remove("items").unwrap_or_default(), limit)?;
                Ok(super::FeedPage { items, cursor })
            }
            other => Ok(super::FeedPage {
                items: self.to_items(other, limit)?,
                cursor: None,
            }),
        }
    }

    /// Reads what `searchCollections()` returned: every entry is a list, a
    /// playlist unless it says what else.
    fn to_collection_items(
        &self,
        out: serde_json::Value,
        limit: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        let mut items = self.to_items(out, limit)?;
        for it in items.iter_mut() {
            if it.media_kind != "collection" {
                it.media_kind = "collection".into();
                it.collection_kind = Some("playlist".into());
                it.duration = 0.0;
            }
        }
        Ok(items)
    }

    /// Reads what `collection()` returned: `{ title?, description?,
    /// thumbnail?, itemCount?, channelUrl?, items }` or just the items.
    fn to_collection(
        &self,
        out: serde_json::Value,
        limit: u32,
    ) -> Result<super::RemoteCollection, String> {
        let text = |o: &serde_json::Map<String, serde_json::Value>, k: &str| {
            o.get(k)
                .and_then(|t| t.as_str())
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
        };
        let len = |items: Option<&serde_json::Value>| {
            items.and_then(|i| i.as_array()).map_or(0, Vec::len)
        };
        match out {
            serde_json::Value::Object(mut o) => Ok(super::RemoteCollection {
                title: text(&o, "title").unwrap_or_default(),
                description: text(&o, "description"),
                thumbnail: opt_http(text(&o, "thumbnail")),
                channel_url: opt_http(text(&o, "channelUrl")),
                item_count: o
                    .get("itemCount")
                    .and_then(|n| n.as_u64())
                    .and_then(|n| u32::try_from(n).ok()),
                listed: len(o.get("items")),
                items: self.to_items(o.remove("items").unwrap_or_default(), limit)?,
                ..Default::default()
            }),
            other => Ok(super::RemoteCollection {
                listed: len(Some(&other)),
                items: self.to_items(other, limit)?,
                ..Default::default()
            }),
        }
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
            related: ex.related || ex.search,
            collections: ex.collection,
            collection_search: ex.search_collections,
            feed: ex.feed,
            feed_login: ex.feed && self.manifest.feed_needs_login,
            own_related: ex.related,
            suggest: ex.suggest,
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
        let out = self.call(
            ctx,
            "search",
            serde_json::json!([query, { "limit": limit, "offset": offset, "kind": ctx.want.as_str(), "lang": ctx.locale.lang, "region": ctx.locale.region }]),
            SEARCH_TIMEOUT,
        )?;
        self.to_items(out, limit)
    }

    fn suggest(
        &self,
        ctx: &PluginContext<'_>,
        query: &str,
        limit: u32,
    ) -> Result<Vec<String>, String> {
        if !self.exports().suggest {
            return Ok(Vec::new());
        }
        // Never as the signed-in user: words being typed are not theirs to keep.
        let out = self.script.call(
            "suggest",
            serde_json::json!([query, { "limit": limit, "lang": ctx.locale.lang, "region": ctx.locale.region }]),
            SUGGEST_TIMEOUT,
        )?;
        Ok(texts_in(&out))
    }

    /// `recommend(seeds, { limit, offset, follow, kind, lang, region })`: the
    /// topics the app picked (`seeds`, the explore one last), where their
    /// results start, and the videos of this source the user really watched
    /// (`follow`: `{ url, title }`), for the script to recommend from as it
    /// sees fit. Without the hook, each topic is searched and the script's
    /// `related` asked for each video to follow.
    fn recommend(
        &self,
        ctx: &PluginContext<'_>,
        req: &super::RecRequest,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        let ex = self.exports();
        if !ex.recommend {
            if !ex.search && !ex.related {
                return Ok(Vec::new());
            }
            return super::default_recommend(self, ctx, req);
        }
        let seeds: Vec<&str> = req.queries.iter().map(|q| q.text.as_str()).collect();
        let offset = req.queries.first().map_or(0, |q| q.offset);
        let follow: Vec<serde_json::Value> = req
            .follow
            .iter()
            .map(|(url, title)| serde_json::json!({ "url": url, "title": title }))
            .collect();
        let out = self.call(
            ctx,
            "recommend",
            serde_json::json!([seeds, { "limit": req.limit, "offset": offset, "follow": follow, "kind": ctx.want.as_str(), "lang": ctx.locale.lang, "region": ctx.locale.region }]),
            SEARCH_TIMEOUT,
        )?;
        self.to_items(out, req.limit)
    }

    fn related(
        &self,
        ctx: &PluginContext<'_>,
        url: &str,
        title: &str,
        limit: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        if !self.exports().related {
            return super::default_related(self, ctx, url, title, limit);
        }
        let out = self.call(
            ctx,
            "related",
            serde_json::json!([url, { "limit": limit, "title": title, "lang": ctx.locale.lang, "region": ctx.locale.region }]),
            SEARCH_TIMEOUT,
        )?;
        self.to_items(out, limit)
    }

    /// `feed({ limit, cursor, kind, lang, region })` returns `{ items, cursor }`
    /// (a string or nothing at the end) or just the items. The cursor is the
    /// script's own: the app only gives back what it last returned.
    fn feed(
        &self,
        ctx: &PluginContext<'_>,
        limit: u32,
        cursor: Option<&str>,
    ) -> Result<super::FeedPage, String> {
        if !self.exports().feed {
            return Ok(super::FeedPage::default());
        }
        let out = self.call(
            ctx,
            "feed",
            serde_json::json!([{ "limit": limit, "cursor": cursor, "kind": ctx.want.as_str(), "lang": ctx.locale.lang, "region": ctx.locale.region }]),
            SEARCH_TIMEOUT,
        )?;
        self.to_feed_page(out, limit)
    }

    /// `collection(url, { kind, limit, offset, lang, region })` returns `{ title, items }` or
    /// just the items.
    fn collection(
        &self,
        ctx: &PluginContext<'_>,
        url: &str,
        kind: super::CollectionKind,
        limit: u32,
        offset: u32,
    ) -> Result<super::RemoteCollection, String> {
        if !self.exports().collection {
            return Err(err!("collections.unsupported", source = self.manifest.name));
        }
        let out = self.call(
            ctx,
            "collection",
            serde_json::json!([url, { "kind": kind.as_str(), "limit": limit, "offset": offset, "lang": ctx.locale.lang, "region": ctx.locale.region }]),
            SEARCH_TIMEOUT,
        )?;
        self.to_collection(out, limit)
    }

    /// `searchCollections(query, { limit, offset, lang, region })` returns channels,
    /// playlists or series, each with its `kind`.
    fn search_collections(
        &self,
        ctx: &PluginContext<'_>,
        query: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<RemoteVideoItem>, String> {
        if !self.exports().search_collections {
            return Ok(Vec::new());
        }
        let out = self.call(
            ctx,
            "searchCollections",
            serde_json::json!([query, { "limit": limit, "offset": offset, "lang": ctx.locale.lang, "region": ctx.locale.region }]),
            SEARCH_TIMEOUT,
        )?;
        self.to_collection_items(out, limit)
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
            let m = &self.manifest;
            let mut info = default_ytdlp_resolve(ctx, &m.id, url, None, &m.channel_url_rules)?;
            info.stream_headers = super::registry::with_manifest_headers(m, info.stream_headers);
            return Ok(info);
        }
        let out = self.call(ctx, "resolve", serde_json::json!([url]), RESOLVE_TIMEOUT)?;
        let s: JsStream = serde_json::from_value(out)
            .map_err(|e| format!("resolve() must return {{ streamUrl, ... }}: {e}"))?;
        if !is_http_url(&s.stream_url) {
            return Err("resolve() returned an invalid streamUrl".into());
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

/// Checks a downloaded script before it is installed: size, hash and that it
/// loads and implements at least one hook.
pub fn verify_script(
    m: &PluginManifest,
    bytes: &[u8],
    expected_sha256: Option<&str>,
) -> Result<String, String> {
    if bytes.len() > MAX_SCRIPT_BYTES {
        return Err(err!("plugin.tooBig"));
    }
    if let Some(expected) = expected_sha256 {
        let actual = sha256_hex(bytes);
        if !actual.eq_ignore_ascii_case(expected.trim()) {
            return Err(err!("plugin.hashMismatch"));
        }
    }
    let source =
        String::from_utf8(bytes.to_vec()).map_err(|_| "The plugin script must be UTF-8")?;
    let script = JsScript::from_manifest(m, source.clone(), std::env::temp_dir());
    let ex = script.exports()?;
    let useful = if m.kind == "captions" {
        ex.captions
    } else {
        ex.any()
    };
    if !useful {
        return Err("The plugin defines none of the functions the app calls".into());
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn plugin_http_does_not_follow_redirects_off_its_domains() {
        // Answers every request with a redirect to the given location.
        let serve = |location: &'static str| {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            std::thread::spawn(move || {
                for mut s in l.incoming().flatten().take(4) {
                    let mut buf = [0u8; 2048];
                    let _ = std::io::Read::read(&mut s, &mut buf);
                    let resp = if location.is_empty() {
                        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                            .to_string()
                    } else {
                        format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    };
                    let _ = s.write_all(resp.as_bytes());
                }
            });
            port
        };
        let env = |hosts: &[&str]| HostEnv {
            plugin_id: "demo".into(),
            allowed_hosts: Some(hosts.iter().map(|h| h.to_string()).collect()),
            storage_path: None,
            // The test server is on this machine.
            local_network: true,
            account: None,
            settings_json: "{}".into(),
            secrets: Vec::new(),
            deadline: Instant::now() + Duration::from_secs(10),
            requests: AtomicU32::new(0),
        };

        // 127.0.0.1 is allowed, localhost is not: the redirect must be refused.
        let off = serve("http://localhost:9/secret");
        let err = env(&["127.0.0.1"])
            .http(&format!(r#"{{"url":"http://127.0.0.1:{off}/"}}"#))
            .unwrap_err();
        assert!(err.contains("localhost"), "{err}");

        // A redirect that stays on an allowed host is followed.
        let target = serve("");
        let hop = Box::leak(format!("http://127.0.0.1:{target}/ok").into_boxed_str());
        let on = serve(hop);
        let body = env(&["127.0.0.1"])
            .http(&format!(r#"{{"url":"http://127.0.0.1:{on}/"}}"#))
            .unwrap();
        assert!(body.contains(r#""body":"ok""#), "{body}");
    }

    #[test]
    fn slow_redirects_do_not_outlast_the_call() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let _ = std::io::Read::read(&mut s, &mut [0u8; 2048]);
                std::thread::sleep(Duration::from_millis(400));
                let _ = s.write_all(b"HTTP/1.1 302 Found\r\nLocation: /again\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        let env = HostEnv {
            plugin_id: "demo".into(),
            allowed_hosts: Some(vec!["127.0.0.1".into()]),
            storage_path: None,
            local_network: true,
            account: None,
            settings_json: "{}".into(),
            secrets: Vec::new(),
            deadline: Instant::now() + Duration::from_millis(1000),
            requests: AtomicU32::new(0),
        };
        let err = env
            .http(&format!(r#"{{"url":"http://127.0.0.1:{port}/"}}"#))
            .unwrap_err();
        assert!(!err.contains("Too many redirects"), "all were waited for");
    }

    fn manifest(perms: &[&str]) -> PluginManifest {
        let mut m: PluginManifest = serde_json::from_value(serde_json::json!({
            "id": "demo",
            "name": "Demo",
            "version": "1.0.0",
            "author": "me",
            "description": "demo plugin",
            "domains": ["example.com"],
            "main_url": "https://example.com/main.js",
        }))
        .unwrap();
        m.permissions = perms.iter().map(|s| s.to_string()).collect();
        m
    }

    fn script(src: &str, perms: &[&str]) -> JsScript {
        // Nothing is stored there: these tests leave no file.
        let nowhere = std::env::temp_dir().join("annn-js-none/demo.storage.json");
        JsScript::from_manifest(&manifest(perms), src.into(), nowhere)
    }

    #[test]
    fn a_script_offers_words_to_search_for() {
        let s = script(
            "function suggest(q, { limit }) { return [q + ' live', 5, null, 'x'.repeat(limit)]; }",
            &[],
        );
        assert!(s.exports().unwrap().suggest);
        let out = s.call(
            "suggest",
            serde_json::json!(["a", { "limit": 2 }]),
            SUGGEST_TIMEOUT,
        );
        assert_eq!(texts_in(&out.unwrap()), ["a live", "xx"]);
        assert!(texts_in(&serde_json::json!({ "not": "a list" })).is_empty());
    }

    #[test]
    fn a_value_of_another_type_costs_only_itself() {
        let it: JsItem = serde_json::from_value(serde_json::json!({
            "id": 7, "title": "T", "url": "https://a.example/7", "thumbnail": false,
            "duration": "1:20", "uploader": 42, "tags": null, "kind": null,
        }))
        .unwrap();
        assert_eq!(it.id.as_deref(), Some("7"));
        assert_eq!(it.uploader.as_deref(), Some("42"));
        assert!(it.thumbnail.is_none() && it.duration.is_none() && it.tags.is_empty());
        let s: JsStream = serde_json::from_value(serde_json::json!({
            "streamUrl": "https://a.example/v.mp4", "title": null, "tags": ["a", 1],
            "subtitles": [{ "lang": "en" }, { "lang": "vi", "url": "https://a.example/vi.vtt" }],
        }))
        .unwrap();
        assert_eq!(s.tags, ["a"]);
        assert_eq!(s.subtitles.len(), 1);
        assert_eq!(s.subtitles[0].lang, "vi");
    }

    #[test]
    fn only_internet_addresses_without_local_network() {
        let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
        for private in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.10",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:192.168.1.1",
            "64:ff9b::192.168.1.1",
            "192.0.0.8",
            "::192.168.1.1",
            "2002:c0a8:101::1",
            "fec0::1",
        ] {
            assert!(!is_public_ip(ip(private)), "{private}");
        }
        for public in [
            "1.1.1.1",
            "142.250.0.1",
            "2606:4700::1111",
            "64:ff9b::1.1.1.1",
            "2002:101:101::1",
            "198.18.0.5",
        ] {
            assert!(is_public_ip(ip(public)), "{public}");
        }

        let url = |u: &str| reqwest::Url::parse(u).unwrap();
        let allowed = [
            "127.0.0.1".to_string(),
            "[::1]".to_string(),
            "example.com".to_string(),
        ];
        let err = check_plugin_url(&url("http://127.0.0.1:8096/"), &allowed, false).unwrap_err();
        assert!(err.contains("local_network"), "{err}");
        assert!(check_plugin_url(&url("http://[::1]/"), &allowed, false).is_err());
        assert!(check_plugin_url(&url("http://127.0.0.1:8096/"), &allowed, true).is_ok());
        assert!(check_plugin_url(&url("https://example.com/"), &allowed, false).is_ok());
    }

    #[test]
    fn a_name_that_resolves_to_this_machine_is_refused() {
        // "localhost" stands in for a declared domain rebound to 127.0.0.1.
        let env = HostEnv {
            plugin_id: "demo".into(),
            allowed_hosts: Some(vec!["localhost".into()]),
            storage_path: None,
            local_network: false,
            account: None,
            settings_json: "{}".into(),
            secrets: Vec::new(),
            deadline: Instant::now() + Duration::from_secs(10),
            requests: AtomicU32::new(0),
        };
        let err = env.http(r#"{"url":"http://localhost:9/"}"#).unwrap_err();
        assert!(err.contains("local_network"), "{err}");
    }

    #[test]
    fn detects_exports_and_calls_async_functions() {
        let s = script(
            "async function search(q, o) { return [{ title: q + o.limit, url: 'https://example.com/v/1' }]; }
             function resolve(u) { return { streamUrl: u + '.mp4' }; }",
            &[],
        );
        assert_eq!(
            s.exports().unwrap(),
            JsExports {
                search: true,
                recommend: false,
                resolve: true,
                related: false,
                collection: false,
                search_collections: false,
                feed: false,
                suggest: false,
                captions: false,
            }
        );
        let out = s
            .call(
                "search",
                serde_json::json!(["cat", {"limit": 3}]),
                SEARCH_TIMEOUT,
            )
            .unwrap();
        assert_eq!(out[0]["title"], "cat3");
        let out = s
            .call(
                "resolve",
                serde_json::json!(["https://example.com/v/1"]),
                SEARCH_TIMEOUT,
            )
            .unwrap();
        assert_eq!(out["streamUrl"], "https://example.com/v/1.mp4");
    }

    #[test]
    fn surfaces_errors_and_missing_functions() {
        let s = script("function search() { throw new Error('boom'); }", &[]);
        let err = s
            .call("search", serde_json::json!([]), SEARCH_TIMEOUT)
            .unwrap_err();
        assert!(err.contains("boom"), "{err}");
        let err = s
            .call("resolve", serde_json::json!([]), SEARCH_TIMEOUT)
            .unwrap_err();
        assert!(err.contains("resolve"), "{err}");
        let err = script("function (", &[]).exports().unwrap_err();
        assert!(err.contains("plugin.load"), "{err}");
    }

    #[test]
    fn infinite_loops_are_interrupted() {
        let s = script("function search() { for (;;) {} }", &[]);
        let start = Instant::now();
        let err = s
            .call("search", serde_json::json!([]), Duration::from_millis(300))
            .unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(!err.is_empty());
    }

    #[test]
    fn sandbox_has_no_host_escape_hatches() {
        let s = script(
            "function search() { return [typeof require, typeof std, typeof os, typeof __annn_host, typeof annn.http.get]; }",
            &[],
        );
        let out = s
            .call("search", serde_json::json!([]), SEARCH_TIMEOUT)
            .unwrap();
        assert_eq!(
            out,
            serde_json::json!([
                "undefined",
                "undefined",
                "undefined",
                "undefined",
                "function"
            ])
        );
    }

    #[test]
    fn network_requires_permission_and_allowed_host() {
        let no_perm = script(
            "function search() { return annn.http.get('https://example.com/'); }",
            &[],
        );
        let err = no_perm
            .call("search", serde_json::json!([]), SEARCH_TIMEOUT)
            .unwrap_err();
        assert!(err.contains("network"), "{err}");

        let other_host = script(
            "function search() { return annn.http.get('https://evil.test/'); }",
            &[PERM_NETWORK],
        );
        let err = other_host
            .call("search", serde_json::json!([]), SEARCH_TIMEOUT)
            .unwrap_err();
        assert!(err.contains("evil.test"), "{err}");
    }

    #[test]
    fn storage_keeps_what_functions_running_together_write() {
        let path = std::env::temp_dir().join(format!("annn-store-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::thread::scope(|s| {
            for i in 0..8 {
                let path = path.clone();
                s.spawn(move || {
                    let env = HostEnv {
                        plugin_id: "t".into(),
                        allowed_hosts: None,
                        local_network: false,
                        account: None,
                        settings_json: "{}".into(),
                        secrets: Vec::new(),
                        deadline: Instant::now() + Duration::from_secs(10),
                        requests: AtomicU32::new(0),
                        storage_path: Some(path),
                    };
                    for n in 0..10 {
                        env.storage_set(&format!("k{i}-{n}"), "v").unwrap();
                    }
                });
            }
        });
        assert_eq!(HostEnv::storage_map(&path).len(), 80);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn network_reaches_allowed_host() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_lowercase();
            let body = if req.contains("x-test: 1") {
                r#"{"ok":true}"#
            } else {
                r#"{"ok":false}"#
            };
            write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let mut m = manifest(&[PERM_NETWORK, PERM_LOCAL_NETWORK]);
        m.hosts = vec!["127.0.0.1".into()];
        let s = JsScript::from_manifest(
            &m,
            format!(
                "async function search() {{ return annn.http.getJson('http://127.0.0.1:{port}/x', {{ headers: {{ 'X-Test': '1' }} }}); }}"
            ),
            std::env::temp_dir(),
        );
        let out = s
            .call("search", serde_json::json!([]), SEARCH_TIMEOUT)
            .unwrap();
        server.join().unwrap();
        assert_eq!(out, serde_json::json!({"ok": true}));
    }

    #[test]
    fn a_failed_json_request_names_the_server_not_the_address() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf).unwrap();
            s.write_all(
                b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .unwrap();
        });
        let mut m = manifest(&[PERM_NETWORK, PERM_LOCAL_NETWORK]);
        m.hosts = vec!["127.0.0.1".into()];
        let s = JsScript::from_manifest(
            &m,
            format!(
                "function search() {{ return annn.http.getJson('http://127.0.0.1:{port}/find?q=a%20long%20query&rows=16'); }}"
            ),
            std::env::temp_dir(),
        );
        let err = s
            .call("search", serde_json::json!([]), SEARCH_TIMEOUT)
            .unwrap_err();
        server.join().unwrap();
        let v: serde_json::Value = serde_json::from_str(&err).expect("a coded message");
        assert_eq!(v["err"], "plugin.httpBusy");
        assert_eq!(v["p"]["host"], format!("127.0.0.1:{port}"));
        assert_eq!(v["p"]["status"], "502");
        assert!(!err.contains("long"), "the query stays out: {err}");
    }

    #[test]
    fn scripts_have_url_base64_and_hashes() {
        let s = script(
            r#"function search() {
                const u = new URL("../b?q=a+b&x=1#top", "https://Ex.com/a/c");
                u.searchParams.set("x", "2");
                u.searchParams.append("s", "ă é");
                return [
                    u.href, u.hostname, u.searchParams.get("q"),
                    new URLSearchParams({ a: "1 2", b: "&" }).toString(),
                    URL.canParse("nope"),
                    btoa("hi"), atob("aGk="),
                    annn.base64.encode("ăn"), annn.base64.decode("xINu"),
                    annn.crypto.sha256("abc").slice(0, 8),
                    annn.crypto.hmacSha256("Jefe", "what do ya want for nothing?").slice(0, 8),
                ];
            }"#,
            &[],
        );
        let out = s
            .call("search", serde_json::json!([]), SEARCH_TIMEOUT)
            .unwrap();
        assert_eq!(
            out,
            serde_json::json!([
                "https://ex.com/b?q=a+b&x=2&s=%C4%83+%C3%A9#top",
                "ex.com",
                "a b",
                "a=1+2&b=%26",
                false,
                "aGk=",
                "hi",
                "xINu",
                "ăn",
                "ba7816bf",
                "5bdcc146",
            ])
        );
    }

    #[test]
    fn scripts_read_the_users_settings() {
        let mut s = script(
            "function search() { return [annn.settings.get('server'), annn.settings.get('token'), annn.settings.all()]; }",
            &[],
        );
        let fields: Vec<crate::plugins::settings::SettingField> = serde_json::from_value(
            serde_json::json!([
                { "key": "server", "type": "text", "label": "Server", "default": "https://a.example" },
                { "key": "token", "type": "secret", "label": "Token" }
            ]),
        )
        .unwrap();
        let path =
            std::env::temp_dir().join(format!("annn_js_settings_{}.json", crate::utils::now_ms()));
        std::fs::write(&path, r#"{"token":"abc","stale":1}"#).unwrap();
        s.settings = Some((Arc::new(fields), path.clone()));
        let out = s
            .call("search", serde_json::json!([]), SEARCH_TIMEOUT)
            .unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            out,
            serde_json::json!([
                "https://a.example",
                "abc",
                { "server": "https://a.example", "token": "abc" }
            ])
        );
    }

    #[test]
    fn a_key_of_the_users_stays_out_of_errors_and_logs() {
        let mut s = script(
            "function search() {
                const key = annn.settings.get('key');
                annn.log('asking with ' + key);
                throw new Error('https://a.example/?k=' + encodeURIComponent(key) + ' ' + key);
            }",
            &[],
        );
        s.plugin_id = "keeps-keys".into();
        s.settings = Some((
            Arc::new(vec![serde_json::from_value(
                serde_json::json!({ "key": "key", "type": "secret", "label": "Key" }),
            )
            .unwrap()]),
            std::env::temp_dir().join(format!("annn_js_key_{}.json", crate::utils::now_ms())),
        ));
        let path = s.settings.as_ref().unwrap().1.clone();
        std::fs::write(&path, r#"{"key":"s3cret/+k"}"#).unwrap();
        let e = s
            .call("search", serde_json::json!([]), SEARCH_TIMEOUT)
            .unwrap_err();
        let _ = std::fs::remove_file(&path);
        assert!(e.contains("https://a.example/?k=*** ***"), "{e}");
        let lines = crate::plugins::logs::plugin_logs("keeps-keys".into());
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|l| !l.text.contains("s3cret")));
    }

    #[test]
    fn a_script_that_could_not_be_looked_at_is_looked_at_again_later() {
        let again = |s: &JsScript| {
            let key = format!("{}:{}", s.plugin_id, sha256_hex(s.source.as_bytes()));
            exports_cache().lock().unwrap()[&key].1
        };
        let broken = script("function (/* looked at later */", &[]);
        assert_eq!(cached_exports(&broken), JsExports::default());
        let first = again(&broken).unwrap();
        cached_exports(&broken);
        assert_eq!(again(&broken), Some(first), "left alone for a while");
        for looked in exports_cache().lock().unwrap().values_mut() {
            if looked.1 == Some(first) {
                looked.1 = Some(Instant::now());
            }
        }
        cached_exports(&broken);
        assert!(again(&broken).unwrap() > first);
        let fine = script("function search() { return ['looked at']; }", &[]);
        assert!(cached_exports(&fine).search);
        assert_eq!(again(&fine), None);
    }

    #[test]
    fn a_key_that_begins_another_leaves_nothing_of_it() {
        let keys = ["abcd".to_string(), "abcd1234".to_string()];
        assert_eq!(without(&keys, "k=abcd1234&l=abcd"), "k=***&l=***");
    }

    #[test]
    fn request_all_answers_in_order_and_carries_bytes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for mut s in listener.incoming().flatten().take(3) {
                // The whole request: its head, then Content-Length bytes.
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                let complete = |got: &[u8]| {
                    let text = String::from_utf8_lossy(got).to_lowercase();
                    let Some(end) = text.find("\r\n\r\n") else {
                        return false;
                    };
                    let len = text
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    got.len() >= end + 4 + len
                };
                while !complete(&got) {
                    let n = s.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    got.extend_from_slice(&buf[..n]);
                }
                let req = String::from_utf8_lossy(&got).to_string();
                let path = req.split(' ').nth(1).unwrap_or("").to_string();
                // The bytes 0xff 0x00 sent as bodyBase64 arrive as they are.
                let body: Vec<u8> = if path == "/echo" {
                    if got.ends_with(&[0xff, 0x00]) {
                        vec![0xff, 0x00, 0x01]
                    } else {
                        Vec::new()
                    }
                } else {
                    path.into_bytes()
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                s.write_all(head.as_bytes()).unwrap();
                s.write_all(&body).unwrap();
            }
        });
        let mut m = manifest(&[PERM_NETWORK, PERM_LOCAL_NETWORK]);
        m.hosts = vec!["127.0.0.1".into()];
        let s = JsScript::from_manifest(
            &m,
            format!(
                r#"function search() {{
                    const base = "http://127.0.0.1:{port}";
                    const r = annn.http.requestAll([
                        base + "/one",
                        {{ url: base + "/echo", method: "POST", bodyBase64: "/wA=", responseType: "base64" }},
                        base + "/two",
                        "https://elsewhere.example/",
                    ]);
                    return r.map((x) => x.status === 0 ? "refused" : x.body);
                }}"#
            ),
            std::env::temp_dir(),
        );
        let out = s
            .call("search", serde_json::json!([]), SEARCH_TIMEOUT)
            .unwrap();
        server.join().unwrap();
        assert_eq!(out, serde_json::json!(["/one", "/wAB", "/two", "refused"]));
    }

    #[test]
    fn storage_persists_between_calls_only_with_permission() {
        let dir = std::env::temp_dir().join(format!("annn_js_{}", crate::utils::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = "function search() { const n = (annn.storage.get('n') || 0) + 1; annn.storage.set('n', n); return n; }";
        let file = dir.join("demo.storage.json");
        let s = JsScript::from_manifest(&manifest(&[PERM_STORAGE]), src.into(), file);
        assert_eq!(
            s.call("search", serde_json::json!([]), SEARCH_TIMEOUT)
                .unwrap(),
            1
        );
        assert_eq!(
            s.call("search", serde_json::json!([]), SEARCH_TIMEOUT)
                .unwrap(),
            2
        );
        std::fs::remove_dir_all(&dir).unwrap();

        let denied = script("function search() { return annn.storage.get('n'); }", &[]);
        let err = denied
            .call("search", serde_json::json!([]), SEARCH_TIMEOUT)
            .unwrap_err();
        assert!(err.contains("storage"), "{err}");
    }

    #[test]
    fn plugin_results_are_validated_and_mapped() {
        let src = "function search(q, o) { return [
            { title: 'ok', url: 'https://www.example.com/watch/1', duration: 30, thumbnail: 'javascript:x' },
            { title: 'wrong host', url: 'https://other.com/v' },
            { title: 'bad scheme', url: 'file:///etc/passwd' },
            { url: 'https://example.com/missing-title' },
          ]; }
          function resolve(u) { return { streamUrl: 'https://cdn.example.com/a.m3u8', subtitles: [{ lang: 'vi', url: 'https://example.com/vi.vtt' }, { lang: 'x', url: 'data:,' }] }; }";
        let m = manifest(&[]);
        let plugin = JsSourcePlugin {
            script: JsScript::from_manifest(&m, src.into(), std::env::temp_dir()),
            manifest: m,
        };
        let items = plugin
            .to_items(
                plugin
                    .script
                    .call("search", serde_json::json!(["q", {}]), SEARCH_TIMEOUT)
                    .unwrap(),
                10,
            )
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "ok");
        assert_eq!(items[0].media_kind, "short");
        assert_eq!(items[0].thumbnail, None);
        assert_eq!(items[0].plugin_id, "demo");

        let info = plugin.info();
        assert_eq!(info.runtime, "js");
        assert!(info.capabilities.search && info.capabilities.recommend);
        assert!(info.capabilities.shorts);
        assert!(!info.needs_engine);
    }

    #[test]
    fn series_with_seasons_and_episodes() {
        // A film site: a series holds seasons, a season holds episodes.
        let src = "function searchCollections(q, o) {
            return [{ title: q + ' (TV)', url: 'https://example.com/s/1', kind: 'series', itemCount: 2 },
                    { title: 'loose', url: 'https://example.com/p/9' }];
          }
          function collection(u, o) {
            if (u.endsWith('/s/1')) return { title: 'Show', description: 'About', thumbnail: 'https://example.com/i.jpg', itemCount: 2,
              items: [{ title: 'Season 1', url: 'https://example.com/s/1/1', kind: 'playlist', itemCount: 'many' }] };
            return { title: 'Season 1', items: [1, 2].map(n => ({ title: 'Ep ' + n, url: 'https://example.com/e/' + n, episode: n, duration: 1500 })) };
          }";
        let m = manifest(&[]);
        let plugin = JsSourcePlugin {
            script: JsScript::from_manifest(&m, src.into(), std::env::temp_dir()),
            manifest: m,
        };
        let caps = plugin.info().capabilities;
        assert!(caps.collection_search && caps.collections && !caps.search);
        let out = plugin
            .script
            .call(
                "searchCollections",
                serde_json::json!(["Dark", { "limit": 5, "offset": 0 }]),
                SEARCH_TIMEOUT,
            )
            .unwrap();
        let found = plugin.to_collection_items(out, 5).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].media_kind, "collection");
        assert_eq!(found[0].collection_kind.as_deref(), Some("series"));
        assert_eq!(found[0].item_count, Some(2));
        assert_eq!(found[1].collection_kind.as_deref(), Some("playlist"));
        let call = |url: &str| {
            plugin
                .script
                .call(
                    "collection",
                    serde_json::json!([url, { "kind": "series" }]),
                    SEARCH_TIMEOUT,
                )
                .unwrap()
        };
        let show = plugin
            .to_collection(call("https://example.com/s/1"), 10)
            .unwrap();
        assert_eq!(show.description.as_deref(), Some("About"));
        assert_eq!(show.item_count, Some(2));
        assert_eq!(show.items[0].media_kind, "collection");
        assert_eq!(
            show.items[0].item_count, None,
            "a count that is not a number is left out"
        );
        let season = plugin
            .to_collection(call("https://example.com/s/1/1"), 10)
            .unwrap();
        let eps: Vec<(Option<u32>, &str)> = season
            .items
            .iter()
            .map(|i| (i.episode, i.media_kind.as_str()))
            .collect();
        assert_eq!(eps, vec![(Some(1), "video"), (Some(2), "video")]);
    }

    #[test]
    fn related_and_collection_hooks_are_read() {
        let src = "function search(q) { return []; }
          function related(u, o) { return [{ title: 'next ' + o.title, url: 'https://example.com/v/2' }]; }
          function collection(u, o) {
            const items = [{ title: o.kind, url: 'https://example.com/v/' + o.offset }, { title: 'x', url: 'https://evil.com/v' }];
            return o.kind === 'channel' ? { title: 'My channel', channelUrl: 'https://example.com/id/1', items } : items;
          }";
        let m = manifest(&[]);
        let plugin = JsSourcePlugin {
            script: JsScript::from_manifest(&m, src.into(), std::env::temp_dir()),
            manifest: m,
        };
        let caps = plugin.info().capabilities;
        assert!(caps.related && caps.collections);
        let rel = plugin
            .script
            .call(
                "related",
                serde_json::json!(["https://example.com/v/1", { "limit": 5, "title": "a" }]),
                SEARCH_TIMEOUT,
            )
            .unwrap();
        assert_eq!(plugin.to_items(rel, 5).unwrap()[0].title, "next a");
        let call = |kind: &str| {
            plugin
                .script
                .call(
                    "collection",
                    serde_json::json!(["https://example.com/c", { "kind": kind, "limit": 10, "offset": 20 }]),
                    SEARCH_TIMEOUT,
                )
                .unwrap()
        };
        let ch = plugin.to_collection(call("channel"), 10).unwrap();
        assert_eq!(ch.title, "My channel");
        assert_eq!(ch.channel_url.as_deref(), Some("https://example.com/id/1"));
        assert_eq!(ch.items.len(), 1, "links of other sites are dropped");
        assert_eq!(ch.listed, 2, "but count as entries of the page");
        assert_eq!(ch.items[0].webpage_url, "https://example.com/v/20");
        let pl = plugin.to_collection(call("playlist"), 10).unwrap();
        assert_eq!((pl.title.as_str(), pl.listed), ("", 2));
        assert_eq!(pl.items[0].title, "playlist");
        assert!(!caps.collection_search);

        // Without its own hooks a searching plugin still offers related videos.
        let m = manifest(&[]);
        let plain = JsSourcePlugin {
            script: JsScript::from_manifest(
                &m,
                "function search(q) { return []; }".into(),
                std::env::temp_dir(),
            ),
            manifest: m,
        };
        let caps = plain.info().capabilities;
        assert!(caps.related && !caps.collections);
    }

    #[test]
    fn requests_go_out_as_the_user_only_when_asked_and_where_allowed() {
        // Answers with the Cookie header it got, and a cookie of its own; the
        // first request is sent on to the other name of this machine.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut buf = [0u8; 2048];
                let n = std::io::Read::read(&mut s, &mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let got: Vec<&str> = req
                    .lines()
                    .filter(|l| l.to_ascii_lowercase().starts_with("cookie:"))
                    .collect();
                let body = got.join("|");
                let resp = if req.starts_with("GET /away") {
                    format!("HTTP/1.1 302 Found\r\nLocation: http://localhost:{port}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                } else {
                    format!("HTTP/1.1 200 OK\r\nSet-Cookie: SID=new\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                };
                let _ = s.write_all(resp.as_bytes());
            }
        });
        let mut m = manifest(&[PERM_NETWORK, PERM_LOCAL_NETWORK, PERM_ACCOUNT]);
        m.domains = vec!["127.0.0.1".into(), "localhost".into()];
        let src = format!(
            "function search(q) {{
               const at = (p, o) => annn.http.get('http://127.0.0.1:{port}' + p, o);
               const as = at('/', {{ account: true, headers: {{ Cookie: 'mine=1' }} }});
               const away = at('/away', {{ account: true }});
               const plain = at('/', {{ headers: {{ Cookie: 'mine=1' }} }});
               return [annn.account.signedIn, as.body, 'set-cookie' in as.headers,
                 away.body, plain.body, 'set-cookie' in plain.headers];
             }}"
        );
        let mut script = JsScript::from_manifest(&m, src, std::env::temp_dir());
        assert!(script.may_use_account);
        let site = Arc::new(super::super::SignInSite {
            id: "demo".into(),
            login_cookie: "SID".into(),
            domains: vec!["127.0.0.1".into()],
        });
        let text = "127.0.0.1\tFALSE\t/\tFALSE\t0\tSID\tsecret\n";
        script.account = Some(Arc::new(AccountCookies::parse(site, text)));
        let call = |s: &JsScript| s.call("search", serde_json::json!(["q"]), SEARCH_TIMEOUT);
        let out = call(&script).unwrap();
        let text = |i: usize| out[i].as_str().unwrap().to_ascii_lowercase();
        assert_eq!(out[0], true);
        assert_eq!(text(1), "cookie: sid=secret", "not the script's own");
        assert_eq!(out[2], false, "nor what the site sets");
        assert_eq!(text(3), "", "nothing to where the source has no say");
        assert_eq!(text(4), "cookie: mine=1");
        assert_eq!(out[5], true);

        script.account = None;
        assert!(call(&script).unwrap_err().contains("signed in"));
    }

    #[test]
    fn a_feed_may_need_the_account() {
        let mut m = manifest(&[PERM_NETWORK, PERM_ACCOUNT]);
        m.feed_needs_login = true;
        assert!(super::super::registry::validate_manifest(&m).is_err());
        m.login_url = Some("https://example.com/login".into());
        m.login_cookie = Some("SID".into());
        m.main_sha256 = Some("0".repeat(64));
        assert_eq!(super::super::registry::validate_manifest(&m), Ok(()));
        let info = |m: &PluginManifest, src: &str| {
            let script = JsScript::from_manifest(m, src.into(), std::env::temp_dir());
            let manifest = m.clone();
            JsSourcePlugin { script, manifest }.info().capabilities
        };
        assert!(info(&m, "function feed() { return []; }").feed_login);
        assert!(!info(&m, "function search() { return []; }").feed_login);
        m.permissions = vec![PERM_NETWORK.into()];
        assert!(super::super::registry::validate_manifest(&m).is_err());
    }

    #[test]
    fn a_script_may_have_its_own_feed() {
        let src = "function search(q) { return []; }
          function related(u, o) { return []; }
          function feed(o) {
            const n = o.cursor ? Number(o.cursor) : 0;
            const items = [{ title: 'pick ' + n, url: 'https://example.com/v/' + n }];
            return n < 1 ? { items, cursor: String(n + 1) } : items;
          }";
        let m = manifest(&[]);
        let plugin = JsSourcePlugin {
            script: JsScript::from_manifest(&m, src.into(), std::env::temp_dir()),
            manifest: m,
        };
        let caps = plugin.info().capabilities;
        assert!(caps.feed && caps.own_related && !caps.feed_login);
        let feed = |cursor: Option<&str>| {
            let out = plugin
                .script
                .call(
                    "feed",
                    serde_json::json!([{ "limit": 5, "cursor": cursor }]),
                    SEARCH_TIMEOUT,
                )
                .unwrap();
            plugin.to_feed_page(out, 5).unwrap()
        };
        let first = feed(None);
        assert_eq!(first.items[0].title, "pick 0");
        assert_eq!(first.cursor.as_deref(), Some("1"));
        let last = feed(first.cursor.as_deref());
        assert_eq!(last.items[0].title, "pick 1");
        assert_eq!(last.cursor, None, "a list alone is the end");

        // A plugin that only searches has no feed, and its related videos
        // are a search for the title.
        let m = manifest(&[]);
        let plain = JsSourcePlugin {
            script: JsScript::from_manifest(
                &m,
                "function search(q) { return []; }".into(),
                std::env::temp_dir(),
            ),
            manifest: m,
        };
        let caps = plain.info().capabilities;
        assert!(!caps.feed && !caps.own_related);
    }

    #[test]
    fn plugin_details_are_sanitized() {
        let src = "function search(q, o) { return [
            { title: 'a', url: 'https://example.com/v/1', uploadDate: '2025-09-24T00:00:00Z',
              viewCount: 8033, likeCount: -1, description: '  mô tả  ', channelUrl: 'javascript:x',
              channelVerified: true, liveStatus: 'is_live', concurrentViewers: 12.7,
              width: 1920, height: 99999, categories: ['Film', ''], language: 'en' },
            { title: 'b', url: 'https://example.com/v/2', uploadDate: 'yesterday', viewCount: 'lots' },
          ]; }";
        let m = manifest(&[]);
        let plugin = JsSourcePlugin {
            script: JsScript::from_manifest(&m, src.into(), std::env::temp_dir()),
            manifest: m,
        };
        let out = plugin
            .script
            .call("search", serde_json::json!(["q", {}]), SEARCH_TIMEOUT)
            .unwrap();
        let items = plugin.to_items(out, 10).unwrap();
        let d = &items[0].details;
        assert_eq!(d.upload_date.as_deref(), Some("2025-09-24"));
        assert_eq!((d.view_count, d.like_count), (Some(8033), None));
        assert_eq!(d.description.as_deref(), Some("mô tả"));
        assert_eq!(d.channel_url, None);
        assert!(d.channel_verified);
        assert_eq!(d.live_status.as_deref(), Some("is_live"));
        assert_eq!(d.concurrent_viewers, Some(12));
        assert_eq!((d.width, d.height), (Some(1920), None));
        assert_eq!(d.categories, vec!["Film"]);
        // A wrongly typed field drops the item's details, never the item.
        assert_eq!(items.len(), 2, "{items:?}");
        assert_eq!(items[1].details.upload_date, None);
    }

    #[test]
    fn verify_script_checks_hash_and_hooks() {
        let m = manifest(&[]);
        let src = b"function search() { return []; }";
        let good = sha256_hex(src);
        assert!(verify_script(&m, src, Some(&good)).is_ok());
        assert!(verify_script(&m, src, Some(&"0".repeat(64)))
            .unwrap_err()
            .contains("plugin.hashMismatch"));
        assert!(verify_script(&m, b"const x = 1;", None).is_err());
    }

    #[test]
    fn manifest_rules_for_js_plugins() {
        use super::super::registry::validate_manifest;
        let mut m = manifest(&[PERM_NETWORK]);
        assert!(validate_manifest(&m).unwrap_err().contains("main_sha256"));
        m.main_sha256 = Some("a".repeat(64));
        assert!(validate_manifest(&m).is_ok());

        m.main_url = Some("http://evil.com/x.js".into());
        assert!(validate_manifest(&m).is_err());
        m.main_url = Some("http://127.0.0.1:5500/main.js".into());
        m.main_sha256 = None;
        assert!(
            validate_manifest(&m).is_ok(),
            "local dev server allowed unsigned"
        );

        m.permissions = vec!["filesystem".into()];
        assert!(validate_manifest(&m).unwrap_err().contains("filesystem"));
        m.permissions = vec![];
        m.platforms = vec!["tv".into()];
        assert!(validate_manifest(&m).is_err());
        m.platforms = vec!["desktop".into()];
        m.hosts = vec!["api.example.com".into(), "bad/host".into()];
        assert!(validate_manifest(&m).unwrap_err().contains("bad/host"));

        let mut ytdlp = manifest(&[]);
        ytdlp.main_url = None;
        assert!(validate_manifest(&ytdlp).is_ok());
        ytdlp.permissions = vec![PERM_NETWORK.into()];
        assert!(
            validate_manifest(&ytdlp).is_err(),
            "permissions need a JS plugin"
        );
    }

    /// Live check of a plugin package on disk against its real site (needs
    /// network): runs every hook the script has, as the app would, and prints
    /// what each gave.
    ///
    /// `ANNN_PLUGIN_DIR=../../annntube-extensions/extensions/internet-archive ANNN_PLUGIN_QUERY=nasa cargo test live_plugin -- --ignored --nocapture`
    ///
    /// `ANNN_PLUGIN_SETTINGS='{"instance":"tilvids.com"}'` tries other settings.
    #[test]
    #[ignore]
    fn live_plugin_smoke() {
        let Ok(dir) = std::env::var("ANNN_PLUGIN_DIR") else {
            return;
        };
        let dir = PathBuf::from(dir);
        let query = std::env::var("ANNN_PLUGIN_QUERY").unwrap_or_else(|_| "music".into());
        let raw = std::fs::read_to_string(dir.join("manifest.json")).unwrap();
        let mut m: PluginManifest = serde_json::from_str(&raw).unwrap();
        m.main_url = Some("http://127.0.0.1/main.js".into());
        m.main_sha256 = Some("0".repeat(64));
        crate::plugins::registry::validate_manifest(&m).expect("manifest");
        let source = std::fs::read_to_string(dir.join("main.js")).unwrap();
        let tmp = std::env::temp_dir().join(format!("annn_live_{}", crate::utils::now_ms()));
        std::fs::create_dir_all(&tmp).unwrap();
        let settings_file = tmp.join("live.settings.json");
        if let Ok(values) = std::env::var("ANNN_PLUGIN_SETTINGS") {
            std::fs::write(&settings_file, values).unwrap();
        }
        let mut script = JsScript::from_manifest(&m, source, tmp.join("live.storage.json"));
        script.settings = Some((Arc::new(m.settings.clone()), settings_file));
        let plugin = JsSourcePlugin {
            script,
            manifest: m,
        };
        let ex = plugin.exports();
        println!("hooks: {ex:?}");
        let call = |name: &str, args: serde_json::Value| {
            let started = std::time::Instant::now();
            let out = plugin
                .script
                .call(name, args, SEARCH_TIMEOUT)
                .unwrap_or_else(|e| panic!("{name}(): {e}"));
            println!("{name}() took {:.2}s", started.elapsed().as_secs_f64());
            out
        };
        let show = |what: &str, items: &[RemoteVideoItem]| {
            println!("\n{what}: {} items", items.len());
            for it in items.iter().take(5) {
                println!(
                    "  [{}] {} | {} | {:.0}s | {:?} | {:?} | views {:?} | channel {:?}",
                    it.collection_kind.as_deref().unwrap_or(&it.media_kind),
                    it.title,
                    it.webpage_url,
                    it.duration,
                    it.uploader,
                    it.details.upload_date,
                    it.details.view_count,
                    it.details.channel_url,
                );
            }
        };
        let opts = serde_json::json!({ "limit": 6, "offset": 0, "kind": "all", "lang": "en", "region": "" });

        let items = plugin
            .to_items(call("search", serde_json::json!([query, opts])), 6)
            .unwrap();
        show("search", &items);
        assert!(!items.is_empty(), "search returned nothing");

        if ex.feed {
            let page = plugin
                .to_feed_page(
                    call(
                        "feed",
                        serde_json::json!([{ "limit": 6, "cursor": null, "kind": "all" }]),
                    ),
                    6,
                )
                .unwrap();
            show("feed", &page.items);
            println!("  next cursor: {:?}", page.cursor);
            if let Some(cursor) = page.cursor {
                let next = plugin
                    .to_feed_page(
                        call(
                            "feed",
                            serde_json::json!([{ "limit": 6, "cursor": cursor, "kind": "all" }]),
                        ),
                        6,
                    )
                    .unwrap();
                show("feed, page 2", &next.items);
                assert!(
                    next.items
                        .iter()
                        .all(|n| page.items.iter().all(|p| p.webpage_url != n.webpage_url)),
                    "page 2 repeats page 1"
                );
            }
        }
        if ex.related {
            let rel = plugin
                .to_items(call("related", serde_json::json!([items[0].webpage_url, { "limit": 6, "title": items[0].title }])), 6)
                .unwrap();
            show("related", &rel);
        }
        let mut lists = Vec::new();
        if ex.search_collections {
            lists = plugin
                .to_collection_items(
                    call("searchCollections", serde_json::json!([query, opts])),
                    6,
                )
                .unwrap();
            show("searchCollections", &lists);
        }
        if ex.collection {
            // A list found above, and the channel of the first video.
            let mut urls: Vec<(String, String)> = lists
                .iter()
                .take(2)
                .map(|l| {
                    (
                        l.webpage_url.clone(),
                        l.collection_kind.clone().unwrap_or_default(),
                    )
                })
                .collect();
            if let Some(ch) = items.iter().find_map(|i| i.details.channel_url.clone()) {
                urls.push((ch, "channel".into()));
            }
            for (url, kind) in urls {
                let page = plugin
                    .to_collection(
                        call(
                            "collection",
                            serde_json::json!([url, { "kind": kind, "limit": 6, "offset": 0 }]),
                        ),
                        6,
                    )
                    .unwrap();
                show(
                    &format!(
                        "collection {url} \"{}\" ({:?} entries)",
                        page.title, page.item_count
                    ),
                    &page.items,
                );
                if page.items.len() == 6 {
                    let next = plugin
                        .to_collection(
                            call(
                                "collection",
                                serde_json::json!([url, { "kind": kind, "limit": 6, "offset": 6 }]),
                            ),
                            6,
                        )
                        .unwrap();
                    show("  next page", &next.items);
                    assert!(
                        next.items
                            .iter()
                            .all(|n| page.items.iter().all(|p| p.webpage_url != n.webpage_url)),
                        "page 2 repeats page 1"
                    );
                }
            }
        }
        if ex.resolve {
            let out = plugin
                .script
                .call(
                    "resolve",
                    serde_json::json!([items[0].webpage_url]),
                    RESOLVE_TIMEOUT,
                )
                .unwrap();
            println!("\nresolve -> {}", out["streamUrl"]);
            println!(
                "  title {} | {}x{} | subtitles {}",
                out["title"], out["width"], out["height"], out["subtitles"]
            );
            assert!(out["streamUrl"].as_str().unwrap().starts_with("https://"));
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
