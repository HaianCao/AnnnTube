use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const AUDIO_EXTS: &[&str] = &["mp3", "m4a", "opus", "ogg", "flac", "wav"];

pub const EXTS: &[&str] = &[
    "mp4", "mkv", "webm", "avi", "mov", "m4v", "mpg", "mpeg", "ts", "wmv", "flv", "3gp", "mp3",
    "m4a", "opus", "ogg", "flac", "wav",
];

/// A file's extension in lowercase; empty when it has none.
pub fn ext_of(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Whether the name is of a video or audio file the app plays.
pub fn is_media_path(path: &Path) -> bool {
    EXTS.contains(&ext_of(path).as_str())
}

pub fn is_audio_only_path(path: &Path) -> bool {
    AUDIO_EXTS.contains(&ext_of(path).as_str())
}

/// Whether `s` is a web address rather than a file or anything else.
pub fn is_web_link(s: &str) -> bool {
    s.starts_with("https://") || s.starts_with("http://")
}

/// `s` as one part of a link: everything but letters and digits is escaped.
pub fn url_encode(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

/// Shared HTTP client (redirects limited to 5, no overall timeout so streams
/// can run indefinitely; set per-request timeouts where needed).
pub fn http_client() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(None::<Duration>)
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new())
    })
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Create a `Command` that suppresses console window flashes on Windows release builds.
pub fn silent_cmd(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Lets `kill_tree` end what the program starts too: elsewhere than on Windows
/// that takes a process group of its own.
pub fn own_group(cmd: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd
}

/// Ends the process `pid`, started with `own_group`, and those it started.
/// yt-dlp needs it: its single-file build is a launcher around the real
/// program, which starts ffmpeg in turn, and both would outlive the launcher.
pub fn kill_tree(pid: u32) {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = silent_cmd("taskkill");
        c.args(["/PID", &pid.to_string(), "/T", "/F"]);
        c
    };
    #[cfg(unix)]
    let mut cmd = {
        let mut c = silent_cmd("kill");
        c.args(["-9", "--", &format!("-{pid}")]);
        c
    };
    let _ = cmd.stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// Writes a file through a temporary one beside it, so a crash or a full disk
/// midway leaves the old content, and nobody reads half of the new.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}-{n}.tmp", std::process::id()));
    let tmp = path.with_file_name(name);
    let result = std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// The bytes of all files in a folder.
pub fn dir_size(path: &Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    walkdir::WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok().map(|m| m.len()))
        .sum()
}

fn find_tool(name: &str) -> PathBuf {
    #[cfg(windows)]
    let bin_name = format!("{name}.exe");
    #[cfg(not(windows))]
    let bin_name = name.to_string();

    // 1. Bundled with the app: next to the executable (Windows, portable
    // builds), or where the installer puts resources (`bundle.resources` in
    // tauri.<os>.conf.json): the app's Resources on macOS, lib/<product>
    // beside bin on Linux (.deb, .rpm and AppImage alike).
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let mut places = vec![dir.to_path_buf(), dir.join("binaries")];
            if cfg!(target_os = "macos") {
                places.push(dir.join("../Resources/binaries"));
            }
            if cfg!(target_os = "linux") {
                places.push(dir.join("../lib/AnnnTube/binaries"));
            }
            for place in places {
                let tool = place.join(&bin_name);
                if tool.is_file() {
                    return tool;
                }
            }
        }
    }
    // 2. System PATH
    PathBuf::from(name)
}

pub fn ffmpeg_path() -> PathBuf {
    find_tool("ffmpeg")
}

pub fn check_ffmpeg_available() -> bool {
    silent_cmd(ffmpeg_path())
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// The lines a program writes, also those that are not UTF-8 (ffmpeg repeats
/// what a file says of itself): one such line must not end the reading.
pub fn lines_of(output: impl Read) -> impl Iterator<Item = String> {
    BufReader::new(output)
        .split(b'\n')
        .map_while(Result::ok)
        .map(|line| {
            String::from_utf8_lossy(&line)
                .trim_end_matches('\r')
                .to_string()
        })
}

/// Spawn a subprocess and capture stdout/stderr without pipe deadlock, killing it on timeout.
pub fn run_output_with_timeout(mut cmd: Command, timeout: Duration) -> Result<Output, String> {
    let mut child = own_group(&mut cmd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| err!("process.start", e = e))?;

    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = out_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = err_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    // With all it started: one left would keep the pipes
                    // open, and reading them to the end would wait for it.
                    kill_tree(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(err!("source.timeout"));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                kill_tree(child.id());
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(e.to_string());
            }
        }
    };

    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Whether `url` is a plain http link to a server on this machine, the only
/// place http is accepted from: a developer's test server. Parsed rather than
/// compared by prefix, as `http://localhost:@evil.com/` leads to evil.com.
pub fn is_local_http(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "http"
            && matches!(u.host_str(), Some("127.0.0.1" | "localhost"))
            && u.username().is_empty()
            && u.password().is_none()
    })
}

/// The whole of `from`, refused when it holds more than `max` bytes.
pub fn read_limited(from: impl Read, max: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    from.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err(format!("larger than {max} bytes"));
    }
    Ok(bytes)
}

/// Downloads the program at `url` into `dest` through a temp file, so that one
/// cut short or not of this `sha256` never takes its place. `on_progress` gets
/// the bytes received so far and the total size when the server sends one.
pub fn download_to_file(
    url: &str,
    dest: &Path,
    sha256: &str,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let mut resp = http_client()
        .get(url)
        // An installer of tens of megabytes over a slow link.
        .timeout(Duration::from_secs(3600))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let total = resp.content_length();
    let tmp = dest.with_extension("download");
    let result = (|| {
        let mut file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 64 * 1024];
        let mut got = 0u64;
        let mut hasher = Sha256::new();
        on_progress(0, total);
        loop {
            let n = resp.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            hasher.update(&buf[..n]);
            got += n as u64;
            on_progress(got, total);
        }
        if total.is_some_and(|t| t != got) {
            return Err(err!(
                "download.incomplete",
                got = got,
                total = total.unwrap_or(0)
            ));
        }
        drop(file);
        let hash: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if !hash.eq_ignore_ascii_case(sha256) {
            return Err(err!("update.hashMismatch"));
        }
        if dest.exists() && std::fs::remove_file(dest).is_err() {
            // Windows cannot delete a program that is running (yt-dlp during a
            // search) but can rename it; `remove_stale_copies` deletes it later.
            let old = dest.with_file_name(format!(
                "{}.old-{}",
                dest.file_name().unwrap_or_default().to_string_lossy(),
                now_ms()
            ));
            std::fs::rename(dest, &old).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Deletes the copies `download_to_file` set aside because they were running.
pub fn remove_stale_copies(dest: &Path) {
    let (Some(dir), Some(name)) = (dest.parent(), dest.file_name()) else {
        return;
    };
    let prefix = format!("{}.old-", name.to_string_lossy());
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Payload of the download progress events (`engine-download`,
/// `update-download`) that the progress corner of the window shows.
#[derive(Clone, serde::Serialize)]
pub struct DownloadProgress {
    /// "progress", "done" or "error".
    pub phase: &'static str,
    pub received: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
    /// What is downloaded, when the event is shared (an extension's name).
    pub label: Option<String>,
}

/// Sends download progress to the window, at most about five times a second.
pub struct ProgressEmitter {
    app: tauri::AppHandle,
    event: &'static str,
    last: Option<Instant>,
    received: u64,
    total: Option<u64>,
    label: Option<String>,
}

impl ProgressEmitter {
    pub fn new(app: &tauri::AppHandle, event: &'static str) -> Self {
        Self {
            app: app.clone(),
            event,
            last: None,
            received: 0,
            total: None,
            label: None,
        }
    }

    pub fn with_label(mut self, label: &str) -> Self {
        self.label = Some(label.to_string());
        self
    }

    pub fn update(&mut self, received: u64, total: Option<u64>) {
        self.received = received;
        self.total = total;
        if self
            .last
            .is_some_and(|t| t.elapsed() < Duration::from_millis(200))
        {
            return;
        }
        self.last = Some(Instant::now());
        self.emit("progress", None);
    }

    pub fn finish(&mut self, error: Option<&String>) {
        match error {
            Some(e) => self.emit("error", Some(e.clone())),
            None => self.emit("done", None),
        }
    }

    fn emit(&self, phase: &'static str, error: Option<String>) {
        use tauri::Emitter;
        let _ = self.app.emit(
            self.event,
            DownloadProgress {
                phase,
                received: self.received,
                total: self.total,
                error,
                label: self.label.clone(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_is_not_utf8_does_not_end_the_reading() {
        let lines: Vec<String> = lines_of(&b"one\r\nt\xe9l\xe9\n\nlast"[..]).collect();
        assert_eq!(lines, ["one", "t\u{fffd}l\u{fffd}", "", "last"]);
    }

    #[test]
    fn plain_http_is_only_for_this_machine() {
        assert!(is_local_http("http://127.0.0.1:8080/registry.json"));
        assert!(is_local_http("http://localhost/main.js"));
        for bad in [
            "http://localhost:@evil.com/main.js",
            "http://localhost:80@evil.com/",
            "http://localhost.evil.com/",
            "http://example.com/",
            "https://localhost/",
            "localhost",
        ] {
            assert!(!is_local_http(bad), "{bad}");
        }
    }

    #[test]
    fn a_timeout_ends_what_the_program_started_too() {
        // A shell that waits for another program, as yt-dlp's launcher does.
        #[cfg(windows)]
        let cmd = {
            let mut c = silent_cmd("cmd");
            c.args(["/C", "ping -n 20 127.0.0.1 & echo done"]);
            c
        };
        #[cfg(unix)]
        let cmd = {
            let mut c = silent_cmd("sh");
            c.args(["-c", "sleep 20; echo done"]);
            c
        };
        let start = Instant::now();
        let out = run_output_with_timeout(cmd, Duration::from_secs(1));
        assert!(out.is_err());
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "waited {:?} for the program it started",
            start.elapsed()
        );
    }

    #[test]
    fn a_file_is_replaced_whole() {
        let dir = std::env::temp_dir().join(format!("annntube-atomic-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.json");
        write_atomic(&file, b"one").unwrap();
        write_atomic(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert!(write_atomic(&dir.join("missing").join("a.json"), b"x").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn more_than_the_limit_is_refused_not_cut() {
        assert_eq!(read_limited(&b"1234"[..], 4).unwrap(), b"1234");
        assert!(read_limited(&b"12345"[..], 4).is_err());
    }

    #[test]
    fn a_program_takes_its_place_only_with_the_right_checksum() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/tool.exe", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let _ = s.read(&mut [0u8; 2048]);
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nnew",
                );
            }
        });
        let dir = std::env::temp_dir().join(format!("annntube-sum-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("tool.exe");
        std::fs::write(&dest, b"old").unwrap();
        let wrong = download_to_file(&url, &dest, &"0".repeat(64), &mut |_, _| {});
        assert!(wrong.unwrap_err().contains("update.hashMismatch"));
        assert_eq!(std::fs::read(&dest).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let right = crate::plugins::js::sha256_hex(b"new").to_uppercase();
        download_to_file(&url, &dest, &right, &mut |_, _| {}).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_engine_copies_are_removed() {
        let dir = std::env::temp_dir().join(format!("annntube-stale-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("yt-dlp.exe");
        for name in [
            "yt-dlp.exe",
            "yt-dlp.exe.old-1",
            "yt-dlp.exe.old-2",
            "other.exe.old-1",
        ] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        remove_stale_copies(&dest);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["other.exe.old-1", "yt-dlp.exe"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_only_detection_distinguishes_audio_and_video() {
        assert!(is_audio_only_path(Path::new("song.mp3")));
        assert!(is_audio_only_path(Path::new("track.FLAC")));
        assert!(is_audio_only_path(Path::new("podcast.m4a")));
        assert!(!is_audio_only_path(Path::new("movie.mp4")));
        assert!(!is_audio_only_path(Path::new("clip.mkv")));
    }
}
