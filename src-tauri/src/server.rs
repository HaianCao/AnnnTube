use crate::utils::EXTS;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static PORT: AtomicUsize = AtomicUsize::new(0);
static TOKEN: OnceLock<String> = OnceLock::new();
static THUMBS_DIR: OnceLock<PathBuf> = OnceLock::new();

fn auth_token() -> &'static str {
    TOKEN.get_or_init(|| {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id() as u128;
        let addr = (&PORT as *const AtomicUsize) as usize as u128;
        let mixed = nanos ^ (pid << 32) ^ (addr.wrapping_mul(0x9e3779b97f4a7c15));
        format!("{mixed:016x}")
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
    let _method = parts.next().unwrap_or("");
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
        if code != 416 {
            let _ = stream.write_all(body);
        }
    };

    if token_param != auth_token() {
        respond(403, &[], b"forbidden", &mut stream);
        return;
    }

    let is_file = path_part == "/file";
    let is_thumb = path_part == "/thumb";
    if !is_file && !is_thumb {
        respond(404, &[], b"not found", &mut stream);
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
    }
}
