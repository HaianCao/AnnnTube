use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

pub const EXTS: &[&str] = &[
    "mp4", "mkv", "webm", "avi", "mov", "m4v", "mpg", "mpeg", "ts", "wmv", "flv", "3gp",
];

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Create a `Command` that suppresses console window flashes on Windows release builds.
pub fn silent_cmd(program: impl AsRef<std::ffi::OsStr>) -> Command {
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
    std::fs::remove_file(path).is_ok()
}
