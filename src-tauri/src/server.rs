use crate::utils::{is_media_path, is_web_link, url_encode};
use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

static PORT: AtomicUsize = AtomicUsize::new(0);
static TOKEN: OnceLock<String> = OnceLock::new();
static THUMBS_DIR: OnceLock<PathBuf> = OnceLock::new();

/// The secret every request to this server must carry. Other programs and web
/// pages can reach 127.0.0.1 too, so it has to be unguessable: it comes from
/// the OS random keys that seed std's `RandomState` (128 bits), not from the
/// clock or the process id.
fn auth_token() -> &'static str {
    TOKEN.get_or_init(|| {
        use std::hash::{BuildHasher, Hasher};
        let word = |salt: u64| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u64(salt);
            h.finish()
        };
        format!("{:016x}{:016x}", word(1), word(2))
    })
}

pub fn set_thumbs_dir(dir: PathBuf) {
    let _ = THUMBS_DIR.set(dir);
}

#[tauri::command]
pub fn stream_url(path: String) -> String {
    let port = PORT.load(Ordering::SeqCst);
    let tok = auth_token();
    let enc = url_encode(&path);
    format!("http://127.0.0.1:{port}/file?t={tok}&p={enc}")
}

#[tauri::command]
pub fn thumb_url(path: String) -> String {
    let port = PORT.load(Ordering::SeqCst);
    let tok = auth_token();
    let enc = url_encode(&path);
    format!("http://127.0.0.1:{port}/thumb?t={tok}&p={enc}")
}

#[tauri::command]
pub fn remote_proxy_url(
    url: String,
    referer: Option<String>,
    user_agent: Option<String>,
    session: Option<String>,
) -> String {
    let port = PORT.load(Ordering::SeqCst);
    let tok = auth_token();
    let enc = url_encode(&url);
    let mut out = format!(
        "http://127.0.0.1:{port}/remote{}?t={tok}&u={enc}",
        proxy_name_hint(&url)
    );
    if let Some(r) = referer.filter(|s| !s.is_empty()) {
        let er = url_encode(&r);
        out.push_str(&format!("&r={er}"));
    }
    if let Some(ua) = user_agent.filter(|s| !s.is_empty()) {
        let eua = url_encode(&ua);
        out.push_str(&format!("&ua={eua}"));
    }
    if let Some(sid) = session.filter(|s| is_session_id(s)) {
        out.push_str(&format!("&s={sid}"));
    }
    out
}

/// Whether `url` is an address this server gave out for something to play.
pub fn is_own_url(url: &str) -> bool {
    let port = PORT.load(Ordering::SeqCst);
    url.strip_prefix(&format!("http://127.0.0.1:{port}/"))
        .and_then(|rest| rest.split_once('?'))
        .is_some_and(|(path, query)| {
            (path == "file" || path.starts_with("remote"))
                && query_param(query, "t").is_some_and(|t| tokens_match(&t, auth_token()))
        })
}

/// The picture and the sound to download from an HLS address of this proxy,
/// also addresses of this proxy. ffmpeg given a master playlist opens every
/// size, sound and subtitle in it before it starts, which takes minutes with
/// sources that list dozens. None when there is nothing to choose.
pub fn best_hls_streams(proxied: &str) -> Option<(String, Option<String>)> {
    crate::hls::best_streams(&playlist(proxied)?)
}

/// The text of an HLS playlist at an address of this proxy; None for what is
/// not one.
pub fn playlist(proxied: &str) -> Option<String> {
    if !url_path_is_playlist(proxied) {
        return None;
    }
    let resp = proxy_client()
        .get(proxied)
        .timeout(SMALL_REQUEST_TIMEOUT)
        .send()
        .ok()
        .filter(|r| r.status().is_success())?;
    let mut body = String::new();
    // Larger than what it was rewritten from: each address names the proxy.
    resp.take(4 * MAX_PLAYLIST_BYTES)
        .read_to_string(&mut body)
        .ok()?;
    Some(body)
}

/// The address of a playlist at this proxy, given out from the segment on that
/// holds the second `from`, and where that segment starts. None for one that
/// cannot be.
pub fn playlist_from(proxied: &str, from: f64) -> Option<(String, f64)> {
    let (start, _) = crate::hls::from_segment(&playlist(proxied)?, from)?;
    Some((format!("{proxied}&f={from:.3}"), start))
}

/// `/media.<ext>` when the target's path ends in a media extension, so tools
/// that judge a link by its extension (ffmpeg's HLS reader refuses segments
/// without a known one) see the same one through the proxy. The server
/// ignores the name.
fn proxy_name_hint(url: &str) -> String {
    let Ok(u) = reqwest::Url::parse(url) else {
        return String::new();
    };
    let last = u.path().rsplit('/').next().unwrap_or("");
    match last.rsplit_once('.') {
        Some((_, ext))
            if (1..=6).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            format!("/media.{}", ext.to_ascii_lowercase())
        }
        _ => String::new(),
    }
}

fn proxy_name_hint_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
}

/// Headers a resolved stream needs (see `plugins::headers`), kept here so they
/// never travel in a URL. A proxy URL names its session with `s=`.
struct StreamSession {
    headers: Vec<(String, String)>,
    credential_hosts: Vec<String>,
}

const MAX_SESSIONS: usize = 256;

type Sessions = Mutex<VecDeque<(String, Arc<StreamSession>)>>;

fn sessions() -> &'static Sessions {
    static S: OnceLock<Sessions> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn is_session_id(s: &str) -> bool {
    s.len() == 16 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Keeps `headers` for later proxy requests and returns the session's id, or
/// None when there is nothing to keep. Old sessions are dropped past
/// `MAX_SESSIONS`.
pub fn register_stream_session(
    headers: Vec<(String, String)>,
    credential_hosts: Vec<String>,
) -> Option<String> {
    if headers.is_empty() {
        return None;
    }
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_usize(COUNTER.fetch_add(1, Ordering::SeqCst));
    let id = format!("{:016x}", h.finish());
    let mut list = sessions().lock().ok()?;
    while list.len() >= MAX_SESSIONS {
        list.pop_front();
    }
    list.push_back((
        id.clone(),
        Arc::new(StreamSession {
            headers,
            credential_hosts,
        }),
    ));
    Some(id)
}

fn stream_session(id: Option<&str>) -> Option<Arc<StreamSession>> {
    let id = id.filter(|s| is_session_id(s))?;
    let list = sessions().lock().ok()?;
    list.iter().find(|(k, _)| k == id).map(|(_, s)| s.clone())
}

#[tauri::command]
pub fn subtitle_url(path: String) -> String {
    let port = PORT.load(Ordering::SeqCst);
    let tok = auth_token();
    let enc = url_encode(&path);
    format!("http://127.0.0.1:{port}/sub?t={tok}&p={enc}")
}

/// Text of a subtitle file. Most are UTF-8; Windows tools also save UTF-16
/// (told by its byte-order mark). Anything else is read as Windows-1252, the
/// usual encoding of old subtitles, rather than not shown at all.
fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |pair: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].as_chunks().0.iter().copied().map(pair).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, ..] => utf16(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => utf16(u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
        },
    }
}

fn convert_srt_to_vtt(srt: &str) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for line in srt.trim_start_matches('\u{FEFF}').replace('\r', "").lines() {
        if line.contains("-->") {
            out.push_str(&line.replace(',', "."));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn sanitize_header_value(v: &str) -> String {
    v.chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect()
}

pub fn url_decode(s: &str) -> String {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn query_param(q: &str, key: &str) -> Option<String> {
    for part in q.split('&') {
        if let Some((k, v)) = part.split_once('=') {
            if k == key {
                return Some(url_decode(v));
            }
        }
    }
    None
}

pub fn content_type(path: &str) -> &'static str {
    let lower = path.to_lowercase();
    if lower.ends_with(".mp4") || lower.ends_with(".m4v") {
        "video/mp4"
    } else if lower.ends_with(".webm") {
        "video/webm"
    } else if lower.ends_with(".mkv") {
        "video/x-matroska"
    } else if lower.ends_with(".mov") {
        "video/quicktime"
    } else if lower.ends_with(".mp3") {
        "audio/mpeg"
    } else if lower.ends_with(".m4a") {
        "audio/mp4"
    } else if lower.ends_with(".opus") || lower.ends_with(".ogg") {
        "audio/ogg"
    } else if lower.ends_with(".flac") {
        "audio/flac"
    } else if lower.ends_with(".wav") {
        "audio/wav"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".png") {
        "image/png"
    } else {
        "application/octet-stream"
    }
}

fn is_allowed_thumb(p: &Path) -> bool {
    let Some(base) = THUMBS_DIR.get() else {
        return false;
    };
    match (std::fs::canonicalize(p), std::fs::canonicalize(base)) {
        (Ok(cp), Ok(cb)) => cp.starts_with(cb),
        _ => false,
    }
}

/// Compares a token taking the same time wherever the first difference is,
/// so timing answers cannot tell a page how much of a guess was right.
fn tokens_match(given: &str, expected: &str) -> bool {
    let (a, b) = (given.as_bytes(), expected.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Connections served at once. A player opens a few for one video; past
/// this, more are refused instead of each taking a thread of its own.
const MAX_CLIENTS: usize = 64;
static ACTIVE_CLIENTS: AtomicUsize = AtomicUsize::new(0);

/// Holds one of `max` places counted in `count` while a connection is served.
struct ClientSlot(&'static AtomicUsize);

impl ClientSlot {
    fn take(count: &'static AtomicUsize, max: usize) -> Option<Self> {
        count
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < max).then_some(n + 1)
            })
            .ok()
            .map(|_| ClientSlot(count))
    }
}

impl Drop for ClientSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A request line may carry a long signed link, percent-encoded.
const MAX_REQUEST_HEAD: usize = 64 * 1024;

/// Reads the request line and headers, which may arrive in several pieces.
/// `None` when the connection fails or the head is too long.
fn read_request_head(stream: &mut impl Read) -> Option<String> {
    let mut head = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = stream.read(&mut buf).ok()?;
        // The end of the head may be split between two reads.
        let from = head.len().saturating_sub(3);
        head.extend_from_slice(&buf[..n]);
        if n == 0 || head[from..].windows(4).any(|w| w == b"\r\n\r\n") {
            return Some(String::from_utf8_lossy(&head).into_owned());
        }
        if head.len() > MAX_REQUEST_HEAD {
            return None;
        }
    }
}

fn handle_client(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
    let Some(req) = read_request_head(&mut stream) else {
        return;
    };
    let mut lines = req.lines();
    let first = lines.next().unwrap_or_default();
    let mut range_hdr: Option<String> = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        let lower = line.to_lowercase();
        if let Some(v) = lower.strip_prefix("range:") {
            range_hdr = Some(v.trim().to_string());
        }
    }
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("");
    let is_head = method.eq_ignore_ascii_case("HEAD");
    let target = parts.next().unwrap_or("/");
    let (path_part, query) = target.split_once('?').unwrap_or((target, ""));
    let token_param = query_param(query, "t").unwrap_or_default();
    let file_param = query_param(query, "p").unwrap_or_default();

    let respond = |code: u16, extra: &[(&str, String)], body: &[u8], stream: &mut TcpStream| {
        let reason = match code {
            200 => "OK",
            206 => "Partial Content",
            403 => "Forbidden",
            404 => "Not Found",
            416 => "Range Not Satisfiable",
            _ => "Error",
        };
        let mut head = format!(
            "HTTP/1.1 {code} {reason}\r\nContent-Length: {}\r\n",
            body.len()
        );
        for (k, v) in extra {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("Connection: close\r\n\r\n");
        let _ = stream.write_all(head.as_bytes());
        if code != 416 && !is_head {
            let _ = stream.write_all(body);
        }
    };

    if !tokens_match(&token_param, auth_token()) {
        respond(403, &[], b"forbidden", &mut stream);
        return;
    }

    let is_file = path_part == "/file";
    let is_thumb = path_part == "/thumb";
    let is_remote = path_part == "/remote"
        || path_part
            .strip_prefix("/remote/")
            .is_some_and(proxy_name_hint_ok);
    let is_sub = path_part == "/sub";
    if !is_file && !is_thumb && !is_remote && !is_sub {
        respond(404, &[], b"not found", &mut stream);
        return;
    }

    if is_sub {
        let fpath = PathBuf::from(&file_param);
        let ext = fpath
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        if (ext != "srt" && ext != "vtt") || !fpath.is_file() {
            respond(404, &[], b"not found", &mut stream);
            return;
        }
        let Ok(raw) = std::fs::read(&fpath).map(|b| decode_text(&b)) else {
            respond(404, &[], b"not found", &mut stream);
            return;
        };
        let vtt = if ext == "vtt" {
            raw.trim_start_matches('\u{FEFF}').to_string()
        } else {
            convert_srt_to_vtt(&raw)
        };
        respond(
            200,
            &[
                ("Content-Type", "text/vtt; charset=utf-8".into()),
                ("Access-Control-Allow-Origin", "*".into()),
            ],
            vtt.as_bytes(),
            &mut stream,
        );
        return;
    }

    if is_remote {
        let remote_url = query_param(query, "u").unwrap_or_default();
        if !is_web_link(&remote_url) {
            respond(403, &[], b"forbidden", &mut stream);
            return;
        }
        let link = Link {
            referer: query_param(query, "r"),
            user_agent: query_param(query, "ua"),
            session: query_param(query, "s"),
            behind: query_param(query, "b").and_then(|b| b.parse().ok()),
            from: query_param(query, "f").and_then(|f| f.parse().ok()),
        };
        if let Some(key_url) = query_param(query, "k") {
            let up = Upstream::new(&link);
            let iv = query_param(query, "iv").and_then(|v| crate::hls::parse_iv(&v));
            stream_decrypted(
                &up,
                &remote_url,
                &key_url,
                iv.unwrap_or(0),
                is_head,
                range_hdr.as_deref(),
                &mut stream,
            );
            return;
        }
        stream_remote_proxy(
            &remote_url,
            is_head,
            range_hdr.as_deref(),
            &link,
            &mut stream,
        );
        return;
    }

    let fpath = PathBuf::from(&file_param);
    if is_file && !is_media_path(&fpath) {
        respond(403, &[], b"forbidden", &mut stream);
        return;
    }
    if is_thumb && !is_allowed_thumb(&fpath) {
        respond(403, &[], b"forbidden", &mut stream);
        return;
    }

    let mut file = match std::fs::File::open(&fpath) {
        Ok(f) => f,
        Err(_) => {
            respond(404, &[], b"not found", &mut stream);
            return;
        }
    };
    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    let ctype = content_type(&file_param);

    if is_thumb {
        let mut data = Vec::new();
        let _ = file.read_to_end(&mut data);
        respond(
            200,
            &[
                ("Content-Type", ctype.to_string()),
                ("Access-Control-Allow-Origin", "*".to_string()),
            ],
            &data,
            &mut stream,
        );
        return;
    }

    let asked = range_hdr.as_deref().and_then(|r| parse_range(r, total));
    let partial = asked.is_some();
    let (start, end) = asked.unwrap_or((0, total.saturating_sub(1)));

    let cors = [
        ("Access-Control-Allow-Origin", "*".to_string()),
        ("Access-Control-Allow-Headers", "Range".to_string()),
        ("Accept-Ranges", "bytes".to_string()),
        ("Content-Type", ctype.to_string()),
    ];

    if total == 0 || start >= total || end < start {
        let cr = if total == 0 {
            "bytes */0".to_string()
        } else {
            format!("bytes */{total}")
        };
        let mut extra: Vec<(&str, String)> = cors.to_vec();
        extra.push(("Content-Range", cr));
        respond(416, &extra, &[], &mut stream);
        return;
    }

    let len = end - start + 1;
    let _ = file.seek(SeekFrom::Start(start));
    let reason = if partial { 206 } else { 200 };
    let mut head = format!(
        "HTTP/1.1 {reason} {}\r\n",
        if partial { "Partial Content" } else { "OK" }
    );
    head.push_str(&format!("Content-Length: {len}\r\n"));
    for (k, v) in &cors {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if partial {
        head.push_str(&format!("Content-Range: bytes {start}-{end}/{total}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    let _ = stream.write_all(head.as_bytes());
    if is_head {
        return;
    }

    let mut remaining = len;
    let mut chunk = vec![0u8; 64 * 1024];
    while remaining > 0 {
        let to_read = chunk.len().min(remaining as usize);
        match file.read(&mut chunk[..to_read]) {
            Ok(0) => break,
            Ok(r) => {
                if stream.write_all(&chunk[..r]).is_err() {
                    break;
                }
                remaining -= r as u64;
            }
            Err(_) => break,
        }
    }
}

const MAX_PLAYLIST_BYTES: u64 = 8 * 1024 * 1024;
/// Redirect hops the proxy follows for one request.
const MAX_PROXY_REDIRECTS: u32 = 5;
/// Longest a request of known size may take, so a server that stops
/// answering does not hold a connection forever. Generous: a whole chunk
/// (`CHUNK_BYTES`) is read within it, also on a slow line.
const BOUNDED_REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
/// The same for a HEAD request or a playlist.
const SMALL_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The client the proxy fetches streams with. It follows no redirect by
/// itself (`fetch_following_redirects` does, choosing the headers again for
/// each host), and keeps connections alive with TCP keep-alive so a peer that
/// is gone is noticed even while a long stream has no deadline.
fn proxy_client() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(None::<Duration>)
            .tcp_keepalive(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new())
    })
}

/// First and last byte a `Range` header asks for in a body of `total` bytes:
/// `bytes=a-b`, `bytes=a-` or the last `bytes=-n`. The start may lie past the
/// end, which the caller answers with 416.
fn parse_range(range: &str, total: u64) -> Option<(u64, u64)> {
    let last = total.saturating_sub(1);
    let spec = range.trim().strip_prefix("bytes=")?.split(',').next()?;
    let (from, to) = spec.split_once('-')?;
    if from.is_empty() {
        let suffix: u64 = to.parse().ok().filter(|n| *n > 0 && total > 0)?;
        return Some((total.saturating_sub(suffix), last));
    }
    let end = to.parse().map_or(last, |e: u64| e.min(last));
    Some((from.parse().ok()?, end))
}

/// Whether a `Range` header asks for a closed range, `bytes=a-b`.
fn is_closed_range(range: &str) -> bool {
    range
        .trim()
        .strip_prefix("bytes=")
        .and_then(|r| r.split_once('-'))
        .is_some_and(|(a, b)| !a.trim().is_empty() && !b.trim().is_empty())
}

/// Sends a request and follows its redirects one hop at a time. Each hop is
/// sent with the headers allowed for its own host (`headers::for_url`), so a
/// credential meant for the stream's host never reaches another one it is
/// sent on to.
fn fetch_following_redirects(
    url: &str,
    is_head: bool,
    timeout: Option<Duration>,
    headers_for: &dyn Fn(&str) -> Vec<(String, String)>,
) -> Option<reqwest::blocking::Response> {
    let mut url = reqwest::Url::parse(url).ok()?;
    for _ in 0..=MAX_PROXY_REDIRECTS {
        let mut req = if is_head {
            proxy_client().head(url.clone())
        } else {
            proxy_client().get(url.clone())
        };
        if let Some(t) = timeout {
            req = req.timeout(t);
        }
        for (name, value) in headers_for(url.as_str()) {
            let clean = sanitize_header_value(&value);
            if !clean.is_empty() {
                req = req.header(name.as_str(), clean);
            }
        }
        let resp = req.send().ok()?;
        if !resp.status().is_redirection() {
            return Some(resp);
        }
        let next = resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|l| l.to_str().ok())
            .and_then(|l| resp.url().join(l).ok())?;
        if !matches!(next.scheme(), "http" | "https") {
            return None;
        }
        url = next;
    }
    None
}
const CHUNK_BYTES: u64 = 8 * 1024 * 1024;
const FIRST_PROBE_BYTES: u64 = 64 * 1024;

/// Where a request with no end wants to start: `bytes=N-`, or no Range at all.
fn open_range_start(range: Option<&str>) -> Option<u64> {
    let Some(r) = range else {
        return Some(0);
    };
    let (start, end) = r.trim().strip_prefix("bytes=")?.split_once('-')?;
    if !end.trim().is_empty() {
        return None;
    }
    start.trim().parse().ok()
}

/// `bytes A-B/TOTAL` → (A, TOTAL).
fn content_range_start_total(resp: &reqwest::blocking::Response) -> Option<(u64, u64)> {
    let v = resp.headers().get("content-range")?.to_str().ok()?;
    let (span, total) = v.trim().strip_prefix("bytes ")?.split_once('/')?;
    let (start, _) = span.split_once('-')?;
    Some((start.trim().parse().ok()?, total.trim().parse().ok()?))
}

/// Waits before asking a server again that did not answer, or broke off
/// before it gave anything more.
const PROXY_RETRIES: [Duration; 4] = [
    Duration::from_millis(300),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

/// Passes on at most `max` bytes of `from`. How many, and whether the player
/// is still there; a server that breaks off is no error here.
fn pass_on(from: &mut dyn Read, max: u64, stream: &mut TcpStream) -> (u64, bool) {
    let mut buf = vec![0u8; 64 * 1024];
    let mut passed = 0;
    while passed < max {
        let want = buf.len().min((max - passed) as usize);
        match from.read(&mut buf[..want]) {
            Ok(0) => break,
            Ok(n) => {
                if stream.write_all(&buf[..n]).is_err() {
                    return (passed, false);
                }
                passed += n as u64;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    (passed, true)
}

/// Answers an open range from `start` with one response, fetched upstream in
/// bounded chunks. False when the first chunk is refused too; nothing has been
/// written then.
fn stream_in_chunks(
    send: &dyn Fn(Option<&str>) -> Option<reqwest::blocking::Response>,
    start: u64,
    ranged: bool,
    stream: &mut TcpStream,
) -> bool {
    let range = |from: u64, to: u64| {
        send(Some(&format!("bytes={from}-{to}"))).filter(|r| r.status().as_u16() == 206)
    };
    // A chunk reaching past the end is refused too (YouTube, Bilibili), and
    // the size is not known yet: a small first piece tells it.
    let whole = send(Some(&format!("bytes={start}-{}", start + CHUNK_BYTES - 1)));
    if whole.as_ref().is_some_and(|r| r.status().as_u16() == 200) {
        // This server has no ranges (radio stations): smaller ones would only
        // keep the listener waiting.
        return false;
    }
    let Some(first) = whole
        .filter(|r| r.status().as_u16() == 206)
        .or_else(|| range(start, start + FIRST_PROBE_BYTES - 1))
        .or_else(|| range(start, start))
    else {
        return false;
    };
    let Some((_, total)) = content_range_start_total(&first) else {
        return false;
    };
    let ctype = first
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(sanitize_header_value)
        .unwrap_or_else(|| "application/octet-stream".into());
    if ctype.to_ascii_lowercase().contains("mpegurl") {
        // A playlist without .m3u8 in its path: it is rewritten whole instead.
        return false;
    }
    let mut head = if ranged {
        format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{total}\r\n",
            total.saturating_sub(1)
        )
    } else {
        "HTTP/1.1 200 OK\r\n".to_string()
    };
    head.push_str(&format!(
        "Content-Type: {ctype}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        total.saturating_sub(start)
    ));
    if stream.write_all(head.as_bytes()).is_err() {
        return true;
    }
    // A chunk may break off half way: the network did, or whoever reads takes
    // it so slowly (captions, a paused player) that its time ran out. The rest
    // is then asked for from there on, as nobody else would notice: ffmpeg
    // takes a stream that is cut for one that is over.
    let mut at = start;
    let mut failures = 0;
    let mut next = Some(first);
    while at < total {
        let (passed, listening) = match next.take() {
            Some(mut chunk) => pass_on(&mut chunk, total - at, stream),
            None => (0, true),
        };
        // The player hangs up on every seek.
        if !listening {
            return true;
        }
        at += passed;
        if at >= total {
            break;
        }
        if passed > 0 {
            failures = 0;
        } else {
            let Some(wait) = PROXY_RETRIES.get(failures) else {
                break;
            };
            failures += 1;
            std::thread::sleep(*wait);
        }
        let to = (at + CHUNK_BYTES - 1).min(total - 1);
        match send(Some(&format!("bytes={at}-{to}"))) {
            Some(r) if r.status().as_u16() == 206 => {
                // Another file by now, or not what was asked for.
                if content_range_start_total(&r) != Some((at, total)) {
                    break;
                }
                next = Some(r);
            }
            // It will not change its mind, as when a link has run out.
            Some(r) if r.status().is_client_error() && r.status().as_u16() != 429 => break,
            _ => {}
        }
    }
    let _ = stream.flush();
    true
}

fn url_path_is_playlist(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.to_ascii_lowercase().ends_with(".m3u8")
}

/// Points every address in an HLS playlist (segments, keys, init sections,
/// variant playlists) back at this proxy, absolute and with the same headers,
/// since the player would otherwise resolve relative ones against the proxy.
fn rewrite_playlist(body: &str, base: &reqwest::Url, link: &Link) -> String {
    let lists = body.contains("#EXT-X-STREAM-INF");
    let held = link
        .behind
        .and_then(|secs| crate::hls::held_back(body, secs));
    let cut = link
        .from
        .and_then(|secs| crate::hls::from_segment(body, secs));
    let cut = held.or(cut.map(|(_, list)| list));
    let body = cut.as_deref().unwrap_or(body);
    let proxy = |u: &str| -> String {
        match base.join(u.trim()) {
            Ok(abs) if matches!(abs.scheme(), "http" | "https") => {
                let mut out = remote_proxy_url(
                    abs.to_string(),
                    link.referer.clone(),
                    link.user_agent.clone(),
                    link.session.clone(),
                );
                if let Some(secs) = link.behind.filter(|_| lists) {
                    out.push_str(&format!("&b={secs}"));
                }
                out
            }
            _ => u.to_string(),
        }
    };
    let keys = crate::hls::segment_keys(body);
    let mut out = String::with_capacity(body.len() * 2);
    for (n, line) in body.lines().enumerate() {
        let t = line.trim();
        if keys.is_some() && t.starts_with("#EXT-X-KEY") {
            continue;
        }
        // Encrypted, and the player could not decrypt it: we do.
        let key = keys.as_ref().and_then(|k| k.get(n)?.as_ref());
        let proxy = |u: &str| match key.and_then(|(uri, iv)| Some((base.join(uri).ok()?, iv))) {
            Some((k, iv)) => format!("{}&k={}&iv={iv:x}", proxy(u), url_encode(k.as_str())),
            None => proxy(u),
        };
        if t.is_empty() {
        } else if !t.starts_with('#') {
            out.push_str(&proxy(t));
        } else if let Some(i) = line.find("URI=\"") {
            let start = i + 5;
            match line[start..].find('"') {
                Some(len) => {
                    out.push_str(&line[..start]);
                    out.push_str(&proxy(&line[start..start + len]));
                    out.push_str(&line[start + len..]);
                }
                None => out.push_str(line),
            }
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// What an address of this proxy says besides the target's.
#[derive(Default)]
struct Link {
    referer: Option<String>,
    user_agent: Option<String>,
    session: Option<String>,
    /// A live stream is given out as it was this many seconds ago.
    behind: Option<f64>,
    /// A playlist is given out from the segment on that holds this second.
    from: Option<f64>,
}

/// How the proxy asks a stream's server: with the headers its source needs.
struct Upstream<'a> {
    referer: Option<&'a str>,
    user_agent: Option<&'a str>,
    session: Option<Arc<StreamSession>>,
}

impl<'a> Upstream<'a> {
    fn new(link: &'a Link) -> Self {
        Upstream {
            referer: link.referer.as_deref(),
            user_agent: link.user_agent.as_deref(),
            session: stream_session(link.session.as_deref()),
        }
    }

    fn fetch(
        &self,
        url: &str,
        is_head: bool,
        range: Option<&str>,
        timeout: Option<Duration>,
    ) -> Option<reqwest::blocking::Response> {
        // The headers for one hop: the source's own ones its host may get,
        // then the range, referer and user agent of this request.
        let headers_for = |url: &str| -> Vec<(String, String)> {
            let mut out: Vec<(String, String)> = self
                .session
                .as_ref()
                .map(|s| {
                    crate::plugins::headers::for_url(&s.headers, &s.credential_hosts, url)
                        .into_iter()
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            for (name, value) in [
                ("Range", range),
                ("Referer", self.referer),
                ("User-Agent", self.user_agent),
            ] {
                if let Some(v) = value {
                    out.push((name.to_string(), v.to_string()));
                }
            }
            out
        };
        fetch_following_redirects(url, is_head, timeout, &headers_for)
    }

    /// The whole body of a successful answer of at most `max` bytes.
    fn bytes(&self, url: &str, timeout: Duration, max: u64) -> Option<Vec<u8>> {
        let resp = self
            .fetch(url, false, None, Some(timeout))
            .filter(|r| r.status().is_success())?;
        let mut out = Vec::new();
        resp.take(max + 1).read_to_end(&mut out).ok()?;
        (out.len() as u64 <= max).then_some(out)
    }
}

/// Longer than any segment of a few seconds.
const MAX_SEGMENT_BYTES: u64 = 128 * 1024 * 1024;
/// A video and its sound have a key each, and may change them as they go.
const MAX_KEYS: usize = 16;

/// The key at `url`, kept since every segment asks for the same one.
fn segment_key(up: &Upstream<'_>, url: &str) -> Option<Vec<u8>> {
    static KEYS: Mutex<VecDeque<(String, Vec<u8>)>> = Mutex::new(VecDeque::new());
    let known = KEYS.lock().ok().and_then(|keys| {
        let (_, key) = keys.iter().find(|(u, _)| u == url)?;
        Some(key.clone())
    });
    if known.is_some() {
        return known;
    }
    // Anything else is not a key (a short error, say), and must not be kept.
    let key = up
        .bytes(url, SMALL_REQUEST_TIMEOUT, 16)
        .filter(|k| k.len() == 16)?;
    if let Ok(mut keys) = KEYS.lock() {
        keys.truncate(MAX_KEYS - 1);
        keys.push_front((url.to_string(), key.clone()));
    }
    Some(key)
}

/// Serves an encrypted segment in the clear (see hls.rs).
fn stream_decrypted(
    up: &Upstream<'_>,
    url: &str,
    key_url: &str,
    iv: u128,
    is_head: bool,
    range_hdr: Option<&str>,
    stream: &mut TcpStream,
) {
    let clear = Some(key_url)
        .filter(|u| is_web_link(u))
        .and_then(|u| segment_key(up, u))
        .and_then(|key| {
            let data = up.bytes(url, BOUNDED_REQUEST_TIMEOUT, MAX_SEGMENT_BYTES)?;
            crate::hls::decrypt(&key, iv, &data)
        });
    let Some(clear) = clear else {
        let _ = stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    let total = clear.len() as u64;
    let asked = range_hdr
        .and_then(|r| parse_range(r, total))
        .filter(|(start, end)| start <= end && *end < total);
    let (status, start, end) = match asked {
        Some((start, end)) => ("206 Partial Content", start, end),
        None => ("200 OK", 0, total.saturating_sub(1)),
    };
    let part = &clear[start as usize..(end as usize + 1).min(clear.len())];
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n",
        part.len()
    );
    if status.starts_with("206") {
        head.push_str(&format!("Content-Range: bytes {start}-{end}/{total}\r\n"));
    }
    head.push_str("\r\n");
    if stream.write_all(head.as_bytes()).is_ok() && !is_head {
        let _ = stream.write_all(part);
    }
}

fn stream_remote_proxy(
    remote_url: &str,
    is_head: bool,
    range_hdr: Option<&str>,
    link: &Link,
    stream: &mut TcpStream,
) {
    let up = Upstream::new(link);
    // A playlist is rewritten whole, so it is never fetched in parts.
    let playlist_url = url_path_is_playlist(remote_url);
    let range_hdr = if playlist_url { None } else { range_hdr };
    let send = |range: Option<&str>| {
        // A stream of unknown length has no deadline; anything of known size has.
        let timeout = if is_head || playlist_url {
            Some(SMALL_REQUEST_TIMEOUT)
        } else if range.is_some_and(is_closed_range) {
            Some(BOUNDED_REQUEST_TIMEOUT)
        } else {
            None
        };
        up.fetch(remote_url, is_head, range, timeout)
    };

    // A range with no end is fetched in bounded chunks: YouTube slows such
    // requests to a crawl and Bilibili refuses them, while every server that
    // supports ranges serves bounded ones at full speed. Servers that answer
    // without ranges get the plain request below.
    let open_start = if playlist_url || is_head {
        None
    } else {
        open_range_start(range_hdr)
    };
    if let Some(start) = open_start {
        if stream_in_chunks(&send, start, range_hdr.is_some(), stream) {
            return;
        }
    }

    // Without an answer a piece of a stream would be passed over for good. A
    // server that let us wait long enough already is not asked again.
    let began = std::time::Instant::now();
    let answer = send(range_hdr).or_else(|| {
        PROXY_RETRIES[..2].iter().find_map(|wait| {
            if began.elapsed() > Duration::from_secs(5) {
                return None;
            }
            std::thread::sleep(*wait);
            send(range_hdr)
        })
    });
    let Some(mut resp) = answer else {
        let _ = stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
        return;
    };

    let is_playlist = playlist_url
        || resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.to_ascii_lowercase().contains("mpegurl"));
    if is_playlist && resp.status().is_success() && !is_head {
        let base = resp.url().clone();
        let mut body = String::new();
        let read = resp
            .take(MAX_PLAYLIST_BYTES)
            .read_to_string(&mut body)
            .is_ok();
        if read && body.trim_start().starts_with("#EXTM3U") {
            let out = rewrite_playlist(&body, &base, link);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
                out.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(out.as_bytes());
        } else {
            let _ = stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
        }
        return;
    }

    let status = resp.status();
    let reason = status.canonical_reason().unwrap_or("OK");
    let mut head = format!(
        "HTTP/1.1 {} {reason}\r\nAccess-Control-Allow-Origin: *\r\n",
        status.as_u16()
    );
    let mut has_accept_ranges = false;
    for name in [
        "content-type",
        "content-length",
        "content-range",
        "accept-ranges",
    ] {
        if let Some(v) = resp.headers().get(name).and_then(|v| v.to_str().ok()) {
            if name == "accept-ranges" {
                has_accept_ranges = true;
            }
            head.push_str(&format!("{name}: {}\r\n", sanitize_header_value(v)));
        }
    }
    if !has_accept_ranges {
        head.push_str("Accept-Ranges: bytes\r\n");
    }
    head.push_str("Connection: close\r\n\r\n");

    if stream.write_all(head.as_bytes()).is_ok() {
        if !is_head {
            let _ = resp.copy_to(stream);
        }
        let _ = stream.flush();
    }
}

pub fn start_server() {
    let _ = auth_token();
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(e) => {
            eprintln!("[server] cannot listen for the player: {e}");
            return;
        }
    };
    if let Ok(addr) = listener.local_addr() {
        PORT.store(addr.port() as usize, Ordering::SeqCst);
    }
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let Some(slot) = ClientSlot::take(&ACTIVE_CLIENTS, MAX_CLIENTS) else {
                let _ = s.write_all(
                    b"HTTP/1.1 503 Service Unavailable\r\nRetry-After: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                continue;
            };
            std::thread::spawn(move || {
                let _slot = slot;
                handle_client(s);
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_do_not_follow_a_redirect_to_another_host() {
        // Answers one request: `reply` is the status line and headers after it;
        // the request it got is sent back through the channel.
        let serve = |reply: String| {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            let (tx, rx) = std::sync::mpsc::channel::<String>();
            std::thread::spawn(move || {
                if let Some(mut s) = l.incoming().flatten().next() {
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).unwrap_or(0);
                    let _ = tx.send(String::from_utf8_lossy(&buf[..n]).to_lowercase());
                    let _ = s.write_all(reply.as_bytes());
                }
            });
            (port, rx)
        };
        // B is reached as "localhost", a host the credential is not meant for.
        let (b_port, b_got) =
            serve("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".into());
        let (a_port, a_got) = serve(format!(
            "HTTP/1.1 302 Found\r\nLocation: http://localhost:{b_port}/b\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ));
        let headers = vec![
            ("X-Api-Key".to_string(), "secret".to_string()),
            ("Accept".to_string(), "video/*".to_string()),
        ];
        let credential_hosts = vec!["127.0.0.1".to_string()];
        let headers_for = |url: &str| -> Vec<(String, String)> {
            crate::plugins::headers::for_url(&headers, &credential_hosts, url)
                .into_iter()
                .cloned()
                .collect()
        };
        let resp = fetch_following_redirects(
            &format!("http://127.0.0.1:{a_port}/a"),
            false,
            Some(Duration::from_secs(10)),
            &headers_for,
        )
        .expect("the redirect is followed");
        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(resp.url().as_str(), format!("http://localhost:{b_port}/b"));
        let a = a_got.recv().unwrap();
        let b = b_got.recv().unwrap();
        assert!(
            a.contains("x-api-key: secret") && a.contains("accept: video/*"),
            "{a}"
        );
        assert!(
            !b.contains("x-api-key") && b.contains("accept: video/*"),
            "{b}"
        );
    }

    #[test]
    fn tokens_are_compared_whole() {
        assert!(tokens_match("abc123", "abc123"));
        assert!(!tokens_match("abc124", "abc123"));
        assert!(!tokens_match("abc12", "abc123"));
        assert!(!tokens_match("", "abc123"));
    }

    #[test]
    fn connections_past_the_limit_are_refused() {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let slots: Vec<ClientSlot> = std::iter::from_fn(|| ClientSlot::take(&COUNT, 3))
            .take(10)
            .collect();
        assert_eq!(slots.len(), 3);
        assert!(ClientSlot::take(&COUNT, 3).is_none());
        drop(slots);
        assert_eq!(COUNT.load(Ordering::SeqCst), 0);
        assert!(ClientSlot::take(&COUNT, 3).is_some());
    }

    #[test]
    fn closed_ranges_are_told_apart() {
        assert!(is_closed_range("bytes=0-1023"));
        assert!(!is_closed_range("bytes=1024-"));
        assert!(!is_closed_range("bytes=-500"));
        assert!(!is_closed_range("items=0-1"));
    }

    #[test]
    fn auth_token_is_long_and_stable() {
        let t = auth_token();
        assert_eq!(t.len(), 32);
        assert!(t.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(t, auth_token());
    }

    #[test]
    fn url_decode_handles_utf8_and_spaces() {
        assert_eq!(
            url_decode("D%3A%5CAnnnTube%5CT%E1%BA%ADp+1.mp4"),
            "D:\\AnnnTube\\Tập 1.mp4"
        );
    }

    #[test]
    fn query_param_extracts_key() {
        let q = "t=abc123&p=D%3A%5Cvideo.mp4";
        assert_eq!(query_param(q, "t").as_deref(), Some("abc123"));
        assert_eq!(query_param(q, "p").as_deref(), Some("D:\\video.mp4"));
        assert_eq!(query_param(q, "missing"), None);
    }

    #[test]
    fn content_type_mapping() {
        assert_eq!(content_type("movie.MP4"), "video/mp4");
        assert_eq!(content_type("clip.mkv"), "video/x-matroska");
        assert_eq!(content_type("thumb.jpg"), "image/jpeg");
        assert_eq!(content_type("song.mp3"), "audio/mpeg");
    }

    #[test]
    fn srt_to_vtt_converts_timestamps() {
        let srt = "1\r\n00:00:01,250 --> 00:00:03,500\r\nHello world\r\n";
        let vtt = convert_srt_to_vtt(srt);
        assert!(vtt.starts_with("WEBVTT\n\n"));
        assert!(vtt.contains("00:00:01.250 --> 00:00:03.500"));
        assert!(vtt.contains("Hello world"));
    }

    #[test]
    fn http_server_handles_auth_range_and_head() {
        start_server();
        let port = PORT.load(Ordering::SeqCst);
        assert!(port > 0);
        let tok = auth_token();

        let dir =
            std::env::temp_dir().join(format!("annntube_srv_test_{}", crate::utils::now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let sample = dir.join("sample.mp4");
        std::fs::write(&sample, b"0123456789ABCDEF").unwrap();
        let enc = percent_encoding::utf8_percent_encode(
            &sample.to_string_lossy(),
            percent_encoding::NON_ALPHANUMERIC,
        )
        .to_string();

        let send = |raw: &str| -> String {
            let mut s = TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
            s.write_all(raw.as_bytes()).unwrap();
            let mut resp = String::new();
            let _ = s.read_to_string(&mut resp);
            resp
        };

        // 403 on wrong token
        let r403 = send(&format!(
            "GET /file?t=wrong&p={enc} HTTP/1.1\r\nHost: localhost\r\n\r\n"
        ));
        assert!(r403.starts_with("HTTP/1.1 403"));

        // 206 Partial Content
        let r206 = send(&format!(
            "GET /file?t={tok}&p={enc} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=2-5\r\n\r\n"
        ));
        assert!(r206.starts_with("HTTP/1.1 206"));
        assert!(r206.contains("Content-Range: bytes 2-5/16"));
        assert!(r206.ends_with("2345"));

        // 416 Out of range
        let r416 = send(&format!(
            "GET /file?t={tok}&p={enc} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=99-120\r\n\r\n"
        ));
        assert!(r416.starts_with("HTTP/1.1 416"));

        // HEAD returns headers with no body
        let rhead = send(&format!(
            "HEAD /file?t={tok}&p={enc} HTTP/1.1\r\nHost: localhost\r\n\r\n"
        ));
        assert!(rhead.starts_with("HTTP/1.1 200"));
        assert!(rhead.ends_with("\r\n\r\n"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remote_proxy_forwards_range_and_headers_without_curl() {
        start_server();
        let port = PORT.load(Ordering::SeqCst);
        let tok = auth_token();

        // Fake upstream CDN: echoes back what it received in the body.
        let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
        let up_port = upstream.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut s, _) = upstream.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_lowercase();
            let ok = req.contains("range: bytes=2-5")
                && req.contains("referer: https://example.com/")
                && req.contains("user-agent: annn-test");
            let body = if ok { "2345" } else { "BAD!" };
            let resp = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nContent-Length: 4\r\nContent-Range: bytes 2-5/16\r\nX-Secret: nope\r\nConnection: close\r\n\r\n{body}"
            );
            s.write_all(resp.as_bytes()).unwrap();
        });

        let upstream_url = format!("http://127.0.0.1:{up_port}/v.mp4");
        let raw = format!(
            "GET /remote?t={tok}&u={}&r={}&ua={} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=2-5\r\n\r\n",
            url_encode(&upstream_url),
            url_encode("https://example.com/"),
            url_encode("annn-test"),
        );
        let mut s = TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut resp = String::new();
        let _ = s.read_to_string(&mut resp);
        handle.join().unwrap();

        assert!(resp.starts_with("HTTP/1.1 206"), "{resp}");
        let lower = resp.to_lowercase();
        assert!(lower.contains("content-range: bytes 2-5/16"));
        assert!(lower.contains("access-control-allow-origin: *"));
        assert!(!lower.contains("x-secret"));
        assert!(resp.ends_with("2345"), "{resp}");
    }

    #[test]
    fn open_ranges_are_fetched_in_chunks() {
        start_server();
        let port = PORT.load(Ordering::SeqCst);
        let tok = auth_token();
        let file: Vec<u8> = (0..20u8).collect();
        let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
        let up_port = upstream.local_addr().unwrap().port();
        let data = file.clone();
        std::thread::spawn(move || {
            for s in upstream.incoming() {
                let mut s = s.unwrap();
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                let range = req
                    .lines()
                    .find_map(|l| l.strip_prefix("range: bytes="))
                    .map(|r| r.trim().to_string());
                let resp = match range.as_deref().and_then(|r| r.split_once('-')) {
                    // Like YouTube: open ranges and ranges past the end are refused.
                    Some((a, b)) if !b.is_empty() && b.parse::<usize>().unwrap() < data.len() => {
                        let a: usize = a.parse().unwrap();
                        let b: usize = b.parse().unwrap();
                        let mut out = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nContent-Range: bytes {a}-{b}/{}\r\nConnection: close\r\n\r\n",
                            b + 1 - a,
                            data.len()
                        )
                        .into_bytes();
                        out.extend_from_slice(&data[a..=b]);
                        out
                    }
                    _ => {
                        b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_vec()
                    }
                };
                let _ = s.write_all(&resp);
            }
        });
        let upstream_url = format!("http://127.0.0.1:{up_port}/v.m4s");
        for _ in 0..2 {
            let raw = format!(
                "GET /remote?t={tok}&u={} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=3-\r\n\r\n",
                url_encode(&upstream_url)
            );
            let mut s = TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
            s.write_all(raw.as_bytes()).unwrap();
            let mut resp = Vec::new();
            let _ = s.read_to_end(&mut resp);
            let text = String::from_utf8_lossy(&resp).to_string();
            assert!(text.starts_with("HTTP/1.1 206"), "{text}");
            assert!(text.contains("Content-Range: bytes 3-19/20"), "{text}");
            let body = &resp[resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4..];
            assert_eq!(body, &file[3..]);
        }
        assert_eq!(open_range_start(Some("bytes=0-99")), None);
        assert_eq!(open_range_start(None), Some(0));
    }

    /// What the app's server gives out of `file` from byte 3 on, when the
    /// server it comes from answers the n-th request as `how(n)` says: with
    /// so many bytes of what was asked for, or with a refusal. And how often
    /// that one was asked.
    fn through_a_shaky_server(
        file: &[u8],
        how: impl Fn(usize) -> Result<usize, &'static str> + Send + 'static,
    ) -> (Vec<u8>, usize) {
        start_server();
        let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
        let up_port = upstream.local_addr().unwrap().port();
        let asked = Arc::new(AtomicUsize::new(0));
        let (count, data) = (asked.clone(), file.to_vec());
        std::thread::spawn(move || {
            for s in upstream.incoming() {
                let mut s = s.unwrap();
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                let range = req.lines().find_map(|l| l.strip_prefix("range: bytes="));
                let (a, b) = range.and_then(|r| r.trim().split_once('-')).unwrap();
                let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
                let b = b.min(data.len() - 1);
                match how(count.fetch_add(1, Ordering::SeqCst)) {
                    Ok(bytes) => {
                        let head = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {a}-{b}/{}\r\nConnection: close\r\n\r\n",
                            b + 1 - a,
                            data.len()
                        );
                        let _ = s.write_all(head.as_bytes());
                        let _ = s.write_all(&data[a..a.saturating_add(bytes).min(b + 1)]);
                    }
                    Err(status) => {
                        let _ = s.write_all(
                            format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                .as_bytes(),
                        );
                    }
                }
            }
        });
        let raw = format!(
            "GET /remote?t={}&u=http%3A%2F%2F127.0.0.1%3A{up_port}%2Fv.mp4 HTTP/1.1\r\nHost: localhost\r\nRange: bytes=3-\r\n\r\n",
            auth_token()
        );
        let mut s = TcpStream::connect(("127.0.0.1", PORT.load(Ordering::SeqCst) as u16)).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut resp = Vec::new();
        let _ = s.read_to_end(&mut resp);
        let body = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        (resp.split_off(body), asked.load(Ordering::SeqCst))
    }

    #[test]
    fn a_stream_that_breaks_off_goes_on_from_there() {
        let file: Vec<u8> = (0..200u8).collect();
        // Cut after 50 bytes, then no more than the head, busy, and well again.
        let (got, asked) = through_a_shaky_server(&file, |n| match n {
            0 => Ok(50),
            1 => Ok(0),
            2 => Err("503 Service Unavailable"),
            _ => Ok(usize::MAX),
        });
        assert_eq!(got, &file[3..]);
        assert_eq!(asked, 4);
    }

    #[test]
    fn a_link_that_has_run_out_is_not_asked_for_again() {
        let file: Vec<u8> = (0..200u8).collect();
        let (got, asked) = through_a_shaky_server(&file, |n| match n {
            0 => Ok(50),
            _ => Err("403 Forbidden"),
        });
        assert_eq!(got, &file[3..53]);
        assert_eq!(asked, 2);
    }

    #[test]
    fn a_server_without_ranges_is_asked_only_once_more() {
        start_server();
        let port = PORT.load(Ordering::SeqCst);
        let tok = auth_token();
        let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
        let up_port = upstream.local_addr().unwrap().port();
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for s in upstream.incoming() {
                let mut s = s.unwrap();
                let _ = s.read(&mut [0u8; 4096]);
                count.fetch_add(1, Ordering::SeqCst);
                // Like Icecast: the sound from now on, whatever is asked for.
                let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: audio/mpeg\r\n\r\nsound");
            }
        });
        let raw = format!(
            "GET /remote?t={tok}&u=http%3A%2F%2F127.0.0.1%3A{up_port}%2Flive HTTP/1.1\r\nHost: localhost\r\nRange: bytes=0-\r\n\r\n"
        );
        let mut s = TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut resp = String::new();
        let _ = s.read_to_string(&mut resp);
        assert!(resp.starts_with("HTTP/1.1 200"), "{resp}");
        assert!(resp.ends_with("sound"), "{resp}");
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn session_headers_reach_only_allowed_hosts() {
        start_server();
        let port = PORT.load(Ordering::SeqCst);
        let tok = auth_token();
        let fetch = |session: &str| -> String {
            let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
            let up_port = upstream.local_addr().unwrap().port();
            let handle = std::thread::spawn(move || {
                let (mut s, _) = upstream.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
                req
            });
            let u = percent_encoding::utf8_percent_encode(
                &format!("http://127.0.0.1:{up_port}/v.mp4"),
                percent_encoding::NON_ALPHANUMERIC,
            )
            .to_string();
            let raw = format!(
                "GET /remote?t={tok}&u={u}&s={session} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=0-1\r\n\r\n"
            );
            let mut s = TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
            s.write_all(raw.as_bytes()).unwrap();
            let mut resp = String::new();
            let _ = s.read_to_string(&mut resp);
            handle.join().unwrap()
        };
        let headers = vec![
            ("Origin".to_string(), "https://site.example".to_string()),
            ("Cookie".to_string(), "sid=secret".to_string()),
        ];
        let elsewhere =
            register_stream_session(headers.clone(), vec!["site.example".into()]).unwrap();
        let req = fetch(&elsewhere);
        assert!(req.contains("origin: https://site.example"), "{req}");
        assert!(!req.contains("sid=secret"), "{req}");
        let here = register_stream_session(headers, vec!["127.0.0.1".into()]).unwrap();
        let req = fetch(&here);
        assert!(req.contains("cookie: sid=secret"), "{req}");
        assert!(register_stream_session(vec![], vec![]).is_none());
    }

    #[test]
    fn proxy_links_keep_the_media_extension() {
        assert_eq!(
            proxy_name_hint("https://a.com/x/seg-1.TS?sig=1"),
            "/media.ts"
        );
        assert_eq!(
            proxy_name_hint("https://a.com/live/index.m3u8"),
            "/media.m3u8"
        );
        assert_eq!(proxy_name_hint("https://a.com/videoplayback?x=1"), "");
        assert_eq!(proxy_name_hint("https://a.com/a.b/c"), "");
        assert!(proxy_name_hint_ok("media.ts"));
        assert!(!proxy_name_hint_ok("../x"));
        assert!(!proxy_name_hint_ok(""));
    }

    #[test]
    fn playlists_point_back_at_the_proxy() {
        let base = reqwest::Url::parse("https://cdn.example.com/v/1080/index.m3u8?sig=a").unwrap();
        let body = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXT-X-KEY:METHOD=AES-128,URI=\"/k/key.bin\"\n#EXTINF:3.0,\n0.m4s\n\n#EXTINF:3.0,\nhttps://other.example.com/1.m4s\n#EXT-X-ENDLIST\n";
        let out = rewrite_playlist(
            body,
            &base,
            &Link {
                referer: Some("https://example.com/".into()),
                session: Some("00112233aabbccdd".into()),
                ..Link::default()
            },
        );
        assert!(out.starts_with("#EXTM3U\n"));
        assert!(out.contains("URI=\"http://127.0.0.1:"));
        assert!(out.contains(&url_encode("https://cdn.example.com/v/1080/init.mp4")));
        assert!(out.contains(&url_encode("https://cdn.example.com/k/key.bin")));
        assert!(out.contains(&url_encode("https://cdn.example.com/v/1080/0.m4s")));
        assert!(out.contains(&url_encode("https://other.example.com/1.m4s")));
        assert!(out.contains(&format!("&r={}", url_encode("https://example.com/"))));
        assert!(!out.contains("#EXTINF:3.0,\n#EXT"));
        assert!(out.ends_with("#EXT-X-ENDLIST\n"));
        assert!(out.contains("&s=00112233aabbccdd"));
        assert!(url_path_is_playlist("https://a.b/x/index.M3U8?sig=1"));
        assert!(!url_path_is_playlist("https://a.b/x.mp4?f=.m3u8"));
    }

    #[test]
    fn a_live_stream_is_given_out_as_it_was() {
        let base = reqwest::Url::parse("https://a.b/x.m3u8").unwrap();
        let link = Link {
            behind: Some(6.0),
            ..Link::default()
        };
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=5\nhd.m3u8\n";
        assert!(rewrite_playlist(master, &base, &link).ends_with("&b=6\n"));
        let list: String = (0..8).map(|n| format!("#EXTINF:4,\n{n}.ts\n")).collect();
        let out = rewrite_playlist(&format!("#EXTM3U\n{list}"), &base, &link);
        assert_eq!(out.matches("#EXTINF").count(), 6);
        assert!(!out.contains("&b="));
    }

    #[test]
    fn remote_proxy_rejects_non_http_urls() {
        start_server();
        let port = PORT.load(Ordering::SeqCst);
        let tok = auth_token();
        let mut s = TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
        s.write_all(
            format!("GET /remote?t={tok}&u=file%3A%2F%2F%2Fetc%2Fpasswd HTTP/1.1\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        let mut resp = String::new();
        let _ = s.read_to_string(&mut resp);
        assert!(resp.starts_with("HTTP/1.1 403"));
    }

    #[test]
    fn a_request_head_in_pieces_is_read_whole() {
        struct Pieces(VecDeque<Vec<u8>>);
        impl Read for Pieces {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let Some(p) = self.0.pop_front() else {
                    return Ok(0);
                };
                buf[..p.len()].copy_from_slice(&p);
                Ok(p.len())
            }
        }
        let long = "a".repeat(8000);
        let parts = [
            format!("GET /remote?u={long}"),
            format!("{long} HTTP/1.1\r\nRange: bytes=5-\r\n\r"),
            "\n".to_string(),
        ];
        let whole = parts.concat();
        let mut s = Pieces(parts.into_iter().map(String::into_bytes).collect());
        assert_eq!(read_request_head(&mut s), Some(whole));

        let endless = (0..20).map(|_| vec![b'a'; 8192]).collect();
        assert_eq!(read_request_head(&mut Pieces(endless)), None);
    }

    #[test]
    fn subtitles_in_other_encodings_are_readable() {
        assert_eq!(decode_text("Tiếng Việt".as_bytes()), "Tiếng Việt");
        assert_eq!(decode_text(&[0xFF, 0xFE, b'H', 0, b'i', 0]), "Hi");
        assert_eq!(decode_text(&[0xFE, 0xFF, 0, b'H', 0, b'i']), "Hi");
        assert_eq!(decode_text(b"caf\xE9"), "café");
        assert_eq!(decode_text(b""), "");
    }

    #[test]
    fn ranges_are_read_within_the_body() {
        assert_eq!(parse_range("bytes=2-5", 16), Some((2, 5)));
        assert_eq!(parse_range("bytes=2-", 16), Some((2, 15)));
        assert_eq!(parse_range("bytes=2-99", 16), Some((2, 15)));
        assert_eq!(parse_range("bytes=-4", 16), Some((12, 15)));
        assert_eq!(parse_range("bytes=20-", 16), Some((20, 15)));
        assert_eq!(parse_range("bytes=x-", 16), None);
        assert_eq!(parse_range("items=1-2", 16), None);
    }

    #[test]
    fn an_answer_that_is_no_key_is_not_kept() {
        let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/k", upstream.local_addr().unwrap());
        std::thread::spawn(move || {
            let answers: [&[u8]; 2] = [b"denied", b"0123456789abcdef"];
            for (s, body) in upstream.incoming().zip(answers) {
                let mut s = s.unwrap();
                let _ = s.read(&mut [0u8; 4096]);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(&[head.as_bytes(), body].concat());
            }
        });
        let link = Link::default();
        let up = Upstream::new(&link);
        assert_eq!(segment_key(&up, &url), None);
        let key = Some(b"0123456789abcdef".to_vec());
        assert_eq!(segment_key(&up, &url), key);
        // The server is gone by now: this one is the kept key.
        assert_eq!(segment_key(&up, &url), key);
    }

    #[test]
    fn encrypted_mp4_playlists_leave_decrypting_to_the_proxy() {
        let base = reqwest::Url::parse("https://cdn.example.com/v/index.m3u8").unwrap();
        let body = "#EXTM3U\n#EXT-X-MAP:URI=\"i.mp4\"\n#EXT-X-KEY:METHOD=AES-128,URI=\"/k.key\",IV=0x1F\n#EXTINF:6,\n0.m4s\n";
        let out = rewrite_playlist(body, &base, &Link::default());
        assert!(!out.contains("EXT-X-KEY"));
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[1].starts_with("#EXT-X-MAP") && !lines[1].contains("&k="));
        let key = url_encode("https://cdn.example.com/k.key");
        assert!(
            lines[3].ends_with(&format!("&k={key}&iv=1f")),
            "{}",
            lines[3]
        );
    }
}
