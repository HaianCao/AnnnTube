//! Desktop (Windows / macOS / Linux) implementation: bundled ffmpeg/ffprobe,
//! the system trash and the native file explorer.

use super::{
    parse_ffprobe_json, Capabilities, MediaInfo, MediaProbe, Platform, Storage, Thumbnailer,
};
use crate::utils::{
    check_ffmpeg_available, ffmpeg_path, ffprobe_path, run_output_with_timeout, silent_cmd,
};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// Reading a file's header or one frame takes well under a second. A damaged
/// file, or a disk that went away, must not hold up the scan for good.
const TOOL_TIMEOUT: Duration = Duration::from_secs(60);

/// What `cmd` printed, when it ended well.
fn output_of(cmd: Command) -> Option<String> {
    let out = run_output_with_timeout(cmd, TOOL_TIMEOUT).ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

struct FfprobeProbe;

impl MediaProbe for FfprobeProbe {
    fn duration(&self, path: &Path) -> f64 {
        let mut c = silent_cmd(ffprobe_path());
        c.args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(path);
        output_of(c)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .unwrap_or(0.0)
    }

    fn dimensions(&self, path: &Path) -> Option<(u32, u32)> {
        let mut c = silent_cmd(ffprobe_path());
        c.args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0",
        ])
        .arg(path);
        let out = output_of(c)?;
        let mut it = out.trim().split(',');
        let w = it.next()?.trim().parse().ok()?;
        let h = it.next()?.trim().parse().ok()?;
        Some((w, h))
    }

    fn info(&self, path: &Path) -> MediaInfo {
        let mut c = silent_cmd(ffprobe_path());
        c.args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:stream=codec_type,codec_name,width,height:stream_disposition=attached_pic",
            "-of",
            "json",
        ])
        .arg(path);
        output_of(c)
            .map(|s| parse_ffprobe_json(&s))
            .unwrap_or_default()
    }
}

struct FfmpegThumbnailer;

impl Thumbnailer for FfmpegThumbnailer {
    fn extract_frame(&self, video: &Path, at_secs: f64, out: &Path) -> bool {
        // One left from an earlier version of the video must not pass for new.
        let _ = std::fs::remove_file(out);
        let mut c = silent_cmd(ffmpeg_path());
        c.args(["-y", "-nostdin", "-v", "error"]);
        if at_secs > 1.0 {
            c.arg("-ss").arg(format!("{at_secs:.2}"));
        }
        c.arg("-i")
            .arg(video)
            .args(["-frames:v", "1", "-q:v", "4", "-vf"])
            .arg(format!(
                "scale='min({w},iw)':-2:flags=lanczos",
                w = super::THUMB_WIDTH
            ))
            .arg(out);
        output_of(c).is_some() && out.exists()
    }
}

struct DesktopStorage;

impl Storage for DesktopStorage {
    fn move_to_trash(&self, path: &Path) -> bool {
        // Never fall back to permanent deletion when the trash is unavailable.
        trash::delete(path).is_ok() && !path.exists()
    }
}

pub fn platform() -> Platform {
    Platform {
        probe: Box::new(FfprobeProbe),
        thumbnailer: Box::new(FfmpegThumbnailer),
        storage: Box::new(DesktopStorage),
    }
}

pub fn capabilities() -> Capabilities {
    let ffmpeg = check_ffmpeg_available();
    Capabilities {
        os: std::env::consts::OS.to_string(),
        desktop: true,
        media_tools: ffmpeg,
        compress: ffmpeg,
        external_engine: true,
        browser_cookies: true,
        sign_in_window: super::SIGN_IN_WINDOW,
        reveal_in_folder: true,
        trash: true,
        folder_picker: true,
        drag_drop: true,
        window_controls: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_are_scaled_down_to_card_width() {
        if !check_ffmpeg_available() {
            eprintln!("ffmpeg not found; skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("annntube-thumb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (size, want) in [
            ("1280x720", (480, 270)),
            ("720x1280", (480, 854)),
            ("320x180", (320, 180)),
        ] {
            let video = dir.join(format!("{size}.mp4"));
            let made = silent_cmd(ffmpeg_path())
                .args(["-y", "-v", "error", "-f", "lavfi", "-i"])
                .arg(format!("testsrc2=s={size}:d=1"))
                .arg(&video)
                .status()
                .is_ok_and(|s| s.success());
            assert!(made, "could not make a test video");
            let out = dir.join(format!("{size}.jpg"));
            assert!(FfmpegThumbnailer.extract_frame(&video, 0.5, &out));
            let info = FfprobeProbe.info(&out);
            assert_eq!(
                (info.width, info.height),
                (Some(want.0), Some(want.1)),
                "{size}"
            );
        }
        // The video was replaced by something that is none.
        let broken = dir.join("broken.mp4");
        std::fs::write(&broken, b"not a video").unwrap();
        let old = dir.join("320x180.jpg");
        assert!(!FfmpegThumbnailer.extract_frame(&broken, 0.5, &old));
        assert!(!old.exists(), "the old picture does not stay for it");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
