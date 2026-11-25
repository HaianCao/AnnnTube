use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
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

    // 1. Sidecar next to the executable (for bundled/portable releases)
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sidecar = dir.join(&bin_name);
            if sidecar.exists() {
                return sidecar;
            }
            let bin_sidecar = dir.join("binaries").join(&bin_name);
            if bin_sidecar.exists() {
                return bin_sidecar;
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
        .map_err(|e| format!("Không chạy được tiến trình: {e}"))?;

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
                    return Err("Hết thời gian chờ phản hồi từ nguồn online (timeout)".into());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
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

pub fn recycle_delete(path: &Path) -> bool {
    #[cfg(windows)]
    {
        let p = path.to_string_lossy().replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('{p}', 'OnlyErrorDialogs', 'SendToRecycleBin')"
        );
        let ok = silent_cmd("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok && !path.exists() {
            return true;
        }
    }
    #[cfg(target_os = "macos")]
    {
        let p = path.to_string_lossy().replace('"', "\\\"");
        let script = format!("tell application \"Finder\" to delete POSIX file \"{p}\"");
        let ok = silent_cmd("osascript")
            .args(["-e", &script])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok && !path.exists() {
            return true;
        }
    }
    #[cfg(target_os = "linux")]
    {
        for (cmd, args) in [("gio", &["trash"][..]), ("trash-put", &[][..])] {
            let ok = silent_cmd(cmd)
                .args(args)
                .arg(path)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok && !path.exists() {
                return true;
            }
        }
    }
    // Do NOT silently fall back to permanent deletion when Trash fails.
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_only_detection_distinguishes_audio_and_video() {
        assert!(is_audio_only_path(Path::new("song.mp3")));
        assert!(is_audio_only_path(Path::new("track.FLAC")));
        assert!(is_audio_only_path(Path::new("podcast.m4a")));
        assert!(!is_audio_only_path(Path::new("movie.mp4")));
        assert!(!is_audio_only_path(Path::new("clip.mkv")));
    }
}
