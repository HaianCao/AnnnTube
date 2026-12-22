use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const AUDIO_EXTS: &[&str] = &["mp3", "m4a", "opus", "ogg", "flac", "wav"];

pub const EXTS: &[&str] = &[
    "mp4", "mkv", "webm", "avi", "mov", "m4v", "mpg", "mpeg", "ts", "wmv", "flv", "3gp", "mp3",
    "m4a", "opus", "ogg", "flac", "wav",
];

pub fn is_audio_only_path(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    AUDIO_EXTS.contains(&ext.as_str())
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

pub fn ffprobe_path() -> PathBuf {
    find_tool("ffprobe")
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

pub fn run_output(mut cmd: Command) -> Option<String> {
    let out = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        None
    }
}

/// Spawn a subprocess and capture stdout/stderr without pipe deadlock, killing it on timeout.
pub fn run_output_with_timeout(mut cmd: Command, timeout: Duration) -> Result<Output, String> {
    let mut child = cmd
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
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(err!("source.timeout"));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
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

/// Downloads `url` into `dest` through a temp file so a failed download never
/// leaves a truncated executable behind. `on_progress` gets the bytes received
/// so far and the total size when the server sends one.
pub fn download_to_file(
    url: &str,
    dest: &Path,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), String> {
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
        on_progress(0, total);
        loop {
            let n = resp.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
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
