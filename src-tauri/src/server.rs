use crate::utils::EXTS;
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
    let enc = percent_encoding::utf8_percent_encode(&path, percent_encoding::NON_ALPHANUMERIC)
        .to_string();
    format!("http://127.0.0.1:{port}/file?t={tok}&p={enc}")
}

#[tauri::command]
pub fn thumb_url(path: String) -> String {
    let port = PORT.load(Ordering::SeqCst);
    let tok = auth_token();
    let enc = percent_encoding::utf8_percent_encode(&path, percent_encoding::NON_ALPHANUMERIC)
        .to_string();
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
    let enc =
        percent_encoding::utf8_percent_encode(&url, percent_encoding::NON_ALPHANUMERIC).to_string();
    let mut out = format!(
        "http://127.0.0.1:{port}/remote{}?t={tok}&u={enc}",
        proxy_name_hint(&url)
    );
    if let Some(r) = referer.filter(|s| !s.is_empty()) {
        let er = percent_encoding::utf8_percent_encode(&r, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
        out.push_str(&format!("&r={er}"));
    }
    if let Some(ua) = user_agent.filter(|s| !s.is_empty()) {
        let eua = percent_encoding::utf8_percent_encode(&ua, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
        out.push_str(&format!("&ua={eua}"));
    }
    if let Some(sid) = session.filter(|s| is_session_id(s)) {
        out.push_str(&format!("&s={sid}"));
    }
    out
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
    let enc = percent_encoding::utf8_percent_encode(&path, percent_encoding::NON_ALPHANUMERIC)
        .to_string();
    format!("http://127.0.0.1:{port}/sub?t={tok}&p={enc}")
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

fn is_allowed_video(p: &Path) -> bool {
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    EXTS.contains(&ext.as_str())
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

fn handle_client(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
    let mut buf = [0u8; 8192];
    let n = match stream.read(&mut buf) {
        Ok(n) => n,
        Err(_) => return,
    };
    let req = String::from_utf8_lossy(&buf[..n]).to_string();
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

    if token_param != auth_token() {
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
        let Ok(raw) = std::fs::read_to_string(&fpath) else {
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
        if !(remote_url.starts_with("http://") || remote_url.starts_with("https://")) {
            respond(403, &[], b"forbidden", &mut stream);
            return;
        }
        let referer = query_param(query, "r");
        let ua = query_param(query, "ua");
        let session = query_param(query, "s");
        stream_remote_proxy(
            &remote_url,
            is_head,
            range_hdr.as_deref(),
            referer.as_deref(),
            ua.as_deref(),
            session.as_deref(),
            &mut stream,
        );
        return;
    }

    let fpath = PathBuf::from(&file_param);
    if is_file && !is_allowed_video(&fpath) {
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

    // Parse Range: bytes=start-end
    let mut start: u64 = 0;
    let mut end: u64 = total.saturating_sub(1);
    let mut partial = false;
    if let Some(r) = &range_hdr {
        if let Some(spec) = r.strip_prefix("bytes=") {
            let spec = spec.split(',').next().unwrap_or("");
            if let Some((a, b)) = spec.split_once('-') {
                if a.is_empty() {
                    if let Ok(suffix) = b.parse::<u64>() {
                        if suffix > 0 && total > 0 {
                            start = total.saturating_sub(suffix);
                            partial = true;
                        }
                    }
                } else if let Ok(s) = a.parse::<u64>() {
                    start = s;
                    partial = true;
                    if !b.is_empty() {
                        if let Ok(e) = b.parse::<u64>() {
                            end = e.min(total.saturating_sub(1));
                        }
                    }
                }
            }
        }
    }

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

fn stream_remote_proxy(
    remote_url: &str,
    range_hdr: Option<&str>,
    referer: Option<&str>,
    user_agent: Option<&str>,
    stream: &mut TcpStream,
) {
    use crate::utils::silent_cmd;
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let mut cmd = silent_cmd("curl");
    cmd.args([
        "-s",
        "-L",
        "-D",
        "-",
        "--connect-timeout",
        "10",
        "--max-redirs",
        "5",
    ]);
    if let Some(r) = range_hdr {
        cmd.args(["-H", &format!("Range: {r}")]);
    }
    if let Some(rf) = referer {
        cmd.args(["-H", &format!("Referer: {rf}")]);
    }
    if let Some(ua) = user_agent {
        cmd.args(["-H", &format!("User-Agent: {ua}")]);
    }
    cmd.arg(remote_url)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let Ok(mut child) = cmd.spawn() else {
        let _ = stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        return;
    };

    let mut reader = BufReader::new(stdout);
    let mut status_code: u16;
    let mut headers: Vec<(String, String)> = Vec::new();

    loop {
        headers.clear();
        let mut status_line = String::new();
        if reader.read_line(&mut status_line).unwrap_or(0) == 0 {
            let _ = child.kill();
            return;
        }
        status_code = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(200);

        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                break;
            }
            let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
            if trimmed.is_empty() {
                break;
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                let kl = k.trim().to_lowercase();
                if matches!(
                    kl.as_str(),
                    "content-type" | "content-length" | "content-range" | "accept-ranges"
                ) {
                    headers.push((k.trim().to_string(), v.trim().to_string()));
                }
            }
        }

        if !(300..400).contains(&status_code) {
            break;
        }
    }

    let reason = if status_code == 206 {
        "Partial Content"
    } else {
        "OK"
    };
    let mut head = format!("HTTP/1.1 {status_code} {reason}\r\nAccess-Control-Allow-Origin: *\r\n");
    let mut has_accept_ranges = false;
    for (k, v) in &headers {
        if k.eq_ignore_ascii_case("accept-ranges") {
            has_accept_ranges = true;
        }
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if !has_accept_ranges {
        head.push_str("Accept-Ranges: bytes\r\n");
    }
    head.push_str("Connection: close\r\n\r\n");

    if stream.write_all(head.as_bytes()).is_ok() {
        let _ = std::io::copy(&mut reader, stream);
        let _ = stream.flush();
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn start_server() {
    let _ = auth_token();
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(_) => return,
    };
    if let Ok(addr) = listener.local_addr() {
        PORT.store(addr.port() as usize, Ordering::SeqCst);
    }
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            std::thread::spawn(move || handle_client(s));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
