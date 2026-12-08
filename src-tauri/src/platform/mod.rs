//! Platform abstraction layer.
//!
//! Every OS-specific capability the core needs (probing media, generating
//! thumbnails, listing/trashing files, opening links) goes through the traits
//! below. Desktop builds implement them with bundled tools (ffmpeg/ffprobe,
//! the system trash, the file explorer); mobile builds get their own
//! implementations. The frontend asks [`get_capabilities`] what the current
//! device supports and hides anything that is unavailable.

#[cfg(desktop)]
mod desktop;
#[cfg(mobile)]
mod mobile;
pub mod webview_memory;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

use crate::utils::EXTS;

/// Technical metadata of a media file, read in one probe.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct MediaInfo {
    pub duration: f64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
}

/// Reads technical metadata from a media file.
pub trait MediaProbe: Send + Sync {
    /// Duration in seconds, or `0.0` when it cannot be determined.
    fn duration(&self, path: &Path) -> f64;
    /// Width and height of the first video stream, if any.
    fn dimensions(&self, path: &Path) -> Option<(u32, u32)>;
    /// Everything at once; implementations should override this with a single probe.
    fn info(&self, path: &Path) -> MediaInfo {
        let dims = self.dimensions(path);
        MediaInfo {
            duration: self.duration(path),
            width: dims.map(|d| d.0),
            height: dims.map(|d| d.1),
            ..Default::default()
        }
    }
}

/// Parses `ffprobe -show_entries format=duration:stream=codec_type,codec_name,width,height
/// -of json`. Cover art (an attached picture) is not counted as the video stream.
pub fn parse_ffprobe_json(raw: &str) -> MediaInfo {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
        return MediaInfo::default();
    };
    let mut info = MediaInfo {
        duration: v["format"]["duration"]
            .as_str()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|d| d.is_finite() && *d >= 0.0)
            .unwrap_or(0.0),
        ..Default::default()
    };
    for s in v["streams"].as_array().into_iter().flatten() {
        let codec = s["codec_name"].as_str().map(String::from);
        let cover = s["disposition"]["attached_pic"].as_i64() == Some(1);
        match s["codec_type"].as_str() {
            Some("video") if info.video_codec.is_none() && !cover => {
                let px = |k: &str| {
                    s[k].as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .filter(|n| *n > 0)
                };
                info.video_codec = codec;
                info.width = px("width");
                info.height = px("height");
            }
            Some("audio") if info.audio_codec.is_none() => info.audio_codec = codec,
            _ => {}
        }
    }
    info
}

/// Extracts a still frame from a video into an image file.
/// Width of library thumbnails. Cards show them about 340 px wide, so a full-size
/// frame (1280x720 or larger) only cost memory: every decoded image is kept as raw
/// pixels, 3.7 MB for 720p against 0.5 MB at this width.
pub const THUMB_WIDTH: u32 = 480;

pub trait Thumbnailer: Send + Sync {
    /// Writes a JPEG frame taken at `at_secs` into `out`, at most `THUMB_WIDTH`
    /// wide. Returns `true` on success.
    fn extract_frame(&self, video: &Path, at_secs: f64, out: &Path) -> bool;
}

/// A media file found while scanning the library.
pub struct MediaFile {
    pub path: PathBuf,
    pub ext: String,
    pub size: u64,
    pub modified_ms: i64,
}

/// Access to the device's file system for the media library.
pub trait Storage: Send + Sync {
    /// Lists every supported media file under `root`, skipping temp and internal files.
    fn list_media_files(&self, root: &Path) -> Vec<MediaFile> {
        walk_media_files(root)
    }
    /// Moves a file to the system trash/recycle bin. Never deletes permanently.
    fn move_to_trash(&self, path: &Path) -> bool;
}

/// The set of platform services used by the core.
pub struct Platform {
    pub probe: Box<dyn MediaProbe>,
    pub thumbnailer: Box<dyn Thumbnailer>,
    pub storage: Box<dyn Storage>,
}

/// What the current device can do; sent to the frontend as-is.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Capabilities {
    /// `windows`, `macos`, `linux`, `android`, `ios`, ...
    pub os: String,
    pub desktop: bool,
    /// Durations and thumbnails can be read from media files.
    pub media_tools: bool,
    /// AV1 compression queue is available.
    pub compress: bool,
    /// External engines (yt-dlp) can be installed and run as subprocesses.
    pub external_engine: bool,
    /// yt-dlp can reuse a desktop browser's login session.
    pub browser_cookies: bool,
    pub reveal_in_folder: bool,
    pub trash: bool,
    pub folder_picker: bool,
    pub drag_drop: bool,
    pub window_controls: bool,
}

static PLATFORM: OnceLock<Platform> = OnceLock::new();
static CAPABILITIES: OnceLock<Capabilities> = OnceLock::new();

/// The platform services for this build.
pub fn get() -> &'static Platform {
    PLATFORM.get_or_init(|| {
        #[cfg(desktop)]
        {
            desktop::platform()
        }
        #[cfg(mobile)]
        {
            mobile::platform()
        }
    })
}

pub fn capabilities() -> &'static Capabilities {
    CAPABILITIES.get_or_init(|| {
        #[cfg(desktop)]
        {
            desktop::capabilities()
        }
        #[cfg(mobile)]
        {
            mobile::capabilities()
        }
    })
}

/// Returns `Err(msg)` when a capability is missing, for guarding commands.
pub fn require(supported: bool, feature: &str) -> Result<(), String> {
    if supported {
        Ok(())
    } else {
        Err(format!("{feature} chưa được hỗ trợ trên thiết bị này"))
    }
}

#[tauri::command]
pub fn get_capabilities() -> Capabilities {
    capabilities().clone()
}

/// Opens an `https://` URL in the system browser (or the default app on mobile).
pub fn open_url(app: &AppHandle, url: &str) -> Result<(), String> {
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| format!("Không mở được trình duyệt: {e}"))
}

/// Shows a file selected in the system file explorer.
pub fn reveal_in_folder(app: &AppHandle, path: &Path) -> Result<(), String> {
    require(capabilities().reveal_in_folder, "Mở thư mục chứa file")?;
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|e| format!("Không mở được thư mục: {e}"))
}

pub fn is_temp_file(p: &Path) -> bool {
    let s = p.to_string_lossy().to_lowercase();
    s.ends_with(".crdownload")
        || s.ends_with(".part")
        || s.ends_with(".download")
        || s.ends_with(".tmp")
        || s.ends_with(".!qbes")
}

pub fn is_internal_path(p: &Path) -> bool {
    for comp in p.components() {
        let s = comp.as_os_str().to_string_lossy();
        if s == ".annntube-work" || s.starts_with(".annntube-tmp") {
            return true;
        }
    }
    let lower = p.to_string_lossy().to_lowercase();
    lower.ends_with(".annntube.mp4.part")
        || lower.ends_with(".ai720.mp4.part")
        || lower.ends_with(".ai1080.mp4.part")
        || lower.contains(".annntube-tmp")
}

/// Recursively lists supported media files with `walkdir`.
pub fn walk_media_files(root: &Path) -> Vec<MediaFile> {
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.file_name().to_string_lossy() != ".annntube-work")
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if is_temp_file(path) || is_internal_path(path) {
            continue;
        }
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !EXTS.contains(&ext.as_str()) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        out.push(MediaFile {
            path: path.to_path_buf(),
            ext,
            size: meta.len(),
            modified_ms: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffprobe_output() {
        let raw = r#"{"streams":[
            {"codec_name":"mjpeg","codec_type":"video","width":600,"height":600,"disposition":{"attached_pic":1}},
            {"codec_name":"h264","codec_type":"video","width":720,"height":1280,"disposition":{"attached_pic":0}},
            {"codec_name":"aac","codec_type":"audio","disposition":{"attached_pic":0}}],
            "format":{"duration":"59.861000"}}"#;
        let i = parse_ffprobe_json(raw);
        assert!((i.duration - 59.861).abs() < 1e-6);
        assert_eq!((i.width, i.height), (Some(720), Some(1280)));
        assert_eq!(i.video_codec.as_deref(), Some("h264"));
        assert_eq!(i.audio_codec.as_deref(), Some("aac"));

        let audio = parse_ffprobe_json(
            r#"{"streams":[{"codec_name":"mp3","codec_type":"audio"}],"format":{"duration":"N/A"}}"#,
        );
        assert_eq!(audio.duration, 0.0);
        assert_eq!(audio.width, None);
        assert_eq!(parse_ffprobe_json("garbage"), MediaInfo::default());
    }

    #[test]
    fn internal_and_temp_paths_detected() {
        assert!(is_temp_file(Path::new("movie.mp4.part")));
        assert!(is_temp_file(Path::new("clip.crdownload")));
        assert!(!is_temp_file(Path::new("movie.mp4")));

        assert!(is_internal_path(
            &Path::new("v")
                .join(".annntube-work")
                .join("a")
                .join("seg-0000.mp4")
        ));
        assert!(is_internal_path(
            &Path::new("v").join("movie.annntube.mp4.part")
        ));
        assert!(!is_internal_path(
            &Path::new("v").join("movie.annntube.mp4")
        ));
        assert!(!is_internal_path(&Path::new("v").join("my-seg-clip.mp4")));
    }

    #[test]
    fn walk_media_files_skips_unsupported_temp_and_work_files() {
        let root = std::env::temp_dir().join(format!("annntube_walk_{}", crate::utils::now_ms()));
        let work = root.join(".annntube-work").join("x");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.mp4"), b"a").unwrap();
        std::fs::write(root.join("sub").join("b.MKV"), b"bb").unwrap();
        std::fs::write(root.join("notes.txt"), b"x").unwrap();
        std::fs::write(root.join("c.mp4.part"), b"x").unwrap();
        std::fs::write(work.join("seg-0000.mp4"), b"x").unwrap();

        let mut found: Vec<(String, String, u64)> = walk_media_files(&root)
            .into_iter()
            .map(|f| {
                (
                    f.path.file_name().unwrap().to_string_lossy().to_string(),
                    f.ext,
                    f.size,
                )
            })
            .collect();
        found.sort();
        assert_eq!(
            found,
            vec![
                ("a.mp4".to_string(), "mp4".to_string(), 1),
                ("b.MKV".to_string(), "mkv".to_string(), 2),
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn require_reports_missing_capability() {
        assert!(require(true, "X").is_ok());
        assert!(require(false, "Nén AV1").unwrap_err().contains("Nén AV1"));
    }
}
