//! Desktop (Windows / macOS / Linux) implementation: bundled ffmpeg,
//! the system trash and the native file explorer.

use super::{
    parse_ffmpeg_banner, Capabilities, MediaInfo, MediaProbe, Platform, Storage, Thumbnailer,
};
use crate::utils::{check_ffmpeg_available, ffmpeg_path, run_output_with_timeout, silent_cmd};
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

struct FfmpegProbe;

impl MediaProbe for FfmpegProbe {
    fn duration(&self, path: &Path) -> f64 {
        self.info(path).duration
    }

    fn dimensions(&self, path: &Path) -> Option<(u32, u32)> {
        let info = self.info(path);
        Some((info.width?, info.height?))
    }

    fn info(&self, path: &Path) -> MediaInfo {
        let mut c = silent_cmd(ffmpeg_path());
        c.args(["-hide_banner", "-nostdin", "-i"]).arg(path);
        // It tells of the file, then ends with an error for want of an output.
        run_output_with_timeout(c, TOOL_TIMEOUT)
            .map(|out| parse_ffmpeg_banner(&String::from_utf8_lossy(&out.stderr)))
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
        probe: Box::new(FfmpegProbe),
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
            let info = FfmpegProbe.info(&out);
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
