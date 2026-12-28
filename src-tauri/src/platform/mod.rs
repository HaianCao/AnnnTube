//! Platform abstraction layer.
//!
//! Every OS-specific capability the core needs (probing media, generating
//! thumbnails, listing/trashing files, opening links) goes through the traits
//! below. Desktop builds implement them with bundled tools (ffmpeg,
//! the system trash, the file explorer); mobile builds get their own
//! implementations. The frontend asks [`get_capabilities`] what the current
//! device supports and hides anything that is unavailable.

#[cfg(desktop)]
mod desktop;
#[cfg(desktop)]
pub mod mini_window;
#[cfg(mobile)]
mod mobile;
pub mod webview_memory;
#[cfg(windows)]
pub mod window_corners;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

use crate::utils::{ext_of, is_media_path};

/// Technical metadata of a media file, read in one probe.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct MediaInfo {
    pub duration: f64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    /// The codec of every audio and subtitle track, in order; empty when
    /// unknown. Only a fresh probe has them: the library does not keep them.
    #[serde(skip)]
    pub audio_tracks: Vec<String>,
    #[serde(skip)]
    pub subtitle_tracks: Vec<String>,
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

/// Reads what ffmpeg says of a file it is given (`ffmpeg -i <file>`). The app
/// ships without ffprobe, which is as large as ffmpeg itself. Cover art (an
/// attached picture) is not counted as the video stream.
pub fn parse_ffmpeg_banner(raw: &str) -> MediaInfo {
    let mut info = MediaInfo::default();
    for line in raw.lines() {
        // Titles and other tags are indented further, so none passes for these.
        if let Some(rest) = line.strip_prefix("  Duration: ") {
            info.duration = rest.split(',').next().and_then(clock).unwrap_or(0.0);
        } else if let Some(rest) = line.strip_prefix("  Stream #0:") {
            add_stream(&mut info, rest);
        }
    }
    info
}

/// `HH:MM:SS.cc` in seconds.
fn clock(text: &str) -> Option<f64> {
    text.trim().split(':').try_fold(0.0, |sum, part| {
        let n = part.parse::<f64>().ok().filter(|n| *n >= 0.0)?;
        Some(sum * 60.0 + n)
    })
}

/// Adds a stream told as `1[0x2](eng): Audio: aac (LC) (mp4a / 0x6134706D), ...`.
fn add_stream(info: &mut MediaInfo, line: &str) {
    let Some((_, (kind, about))) = line
        .split_once(": ")
        .and_then(|(id, rest)| Some((id, rest.split_once(": ")?)))
    else {
        return;
    };
    let codec = about
        .split([' ', ','])
        .next()
        .filter(|c| !c.is_empty() && *c != "none")
        .map(String::from);
    match kind {
        "Video" if info.video_codec.is_none() && !about.contains("(attached pic)") => {
            let size = about.split(", ").skip(1).find_map(|part| {
                let (w, h) = part.split(' ').next()?.split_once('x')?;
                Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
                    .filter(|(w, h)| *w > 0 && *h > 0)
            });
            info.video_codec = codec;
            info.width = size.map(|s| s.0);
            info.height = size.map(|s| s.1);
        }
        "Audio" => {
            info.audio_tracks.push(codec.clone().unwrap_or_default());
            info.audio_codec = info.audio_codec.take().or(codec);
        }
        "Subtitle" => info.subtitle_tracks.push(codec.unwrap_or_default()),
        _ => {}
    }
}

/// Width of library thumbnails. Cards show them about 340 px wide, so a full-size
/// frame (1280x720 or larger) only cost memory: every decoded image is kept as raw
/// pixels, 3.7 MB for 720p against 0.5 MB at this width.
pub const THUMB_WIDTH: u32 = 480;

/// Extracts a still frame from a video into an image file.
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

/// Whether sources can be signed in to in a window of the app. It needs a
/// browser profile per window, tried on Windows only so far.
pub const SIGN_IN_WINDOW: bool = cfg!(windows);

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
    /// Sources can be signed in to in a window of the app.
    pub sign_in_window: bool,
    pub reveal_in_folder: bool,
    pub trash: bool,
    pub folder_picker: bool,
    pub drag_drop: bool,
    pub window_controls: bool,
}

/// A language and a region, e.g. `vi` and `VN`. Either may be empty when unknown.
#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Locale {
    /// Lower-case ISO 639 code: `vi`, `en`, `ja`.
    pub lang: String,
    /// Upper-case ISO 3166 code: `VN`, `US`.
    pub region: String,
}

impl Locale {
    /// Reads a locale tag such as `vi-VN`, `en_US.UTF-8` or `sr-Latn-RS`,
    /// keeping only a well-formed language and region.
    pub fn parse(tag: &str) -> Self {
        let mut parts = tag.split(['-', '_', '.', '@']).filter(|p| !p.is_empty());
        let lang = parts
            .next()
            .filter(|l| (2..=3).contains(&l.len()) && l.chars().all(|c| c.is_ascii_alphabetic()))
            .map(|l| l.to_ascii_lowercase())
            .unwrap_or_default();
        let region = parts
            .find(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic()))
            .map(|r| r.to_ascii_uppercase())
            .unwrap_or_default();
        Self { lang, region }
    }
}

/// The language and region the system is set to, read once.
///
/// On Windows the language comes from the user's regional format and the
/// country from their home location: many people keep a format such as
/// `en-US` while living elsewhere, and the home location says where.
pub fn system_locale() -> &'static Locale {
    static LOCALE: OnceLock<Locale> = OnceLock::new();
    LOCALE.get_or_init(|| {
        let mut locale = Locale::parse(&system_locale_tag().unwrap_or_default());
        if let Some(region) = system_home_region() {
            locale.region = region;
        }
        locale
    })
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetUserDefaultLocaleName(name: *mut u16, len: i32) -> i32;
    fn GetUserDefaultGeoName(name: *mut u16, len: i32) -> i32;
    fn GetDiskFreeSpaceExW(
        directory: *const u16,
        free_to_caller: *mut u64,
        total: *mut u64,
        total_free: *mut u64,
    ) -> i32;
}

/// What the user calls this computer; "" when the system does not tell.
#[cfg(windows)]
pub fn computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

/// What the user calls this computer; "" when the system does not tell.
#[cfg(unix)]
pub fn computer_name() -> String {
    let mut name = [0u8; 256];
    // SAFETY: the buffer is writable and its length, less a last NUL, is
    // passed with it.
    let ok = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) } == 0;
    let end = name.iter().position(|b| *b == 0).unwrap_or(0);
    let name = String::from_utf8_lossy(&name[..if ok { end } else { 0 }]);
    name.trim_end_matches(".local").to_string()
}

/// Bytes the user may still write on the disk holding `path` (an existing
/// folder); `None` when the system cannot tell.
#[cfg(windows)]
pub fn free_space(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is NUL-terminated and outlives the call; the call writes
    // one u64 through the pointer it is given and ignores the null ones.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}

/// Bytes the user may still write on the disk holding `path` (an existing
/// folder); `None` when the system cannot tell.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // the field types differ between systems
pub fn free_space(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs is plain data, so zeroes are a valid value; the call
    // reads the NUL-terminated path and fills the struct it is given.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    Some(stat.f_bavail as u64 * stat.f_frsize as u64)
}

/// Calls a Windows function that writes a NUL-terminated name into a buffer
/// and returns its length counting the NUL (0 on failure).
#[cfg(windows)]
fn windows_name(get: unsafe extern "system" fn(*mut u16, i32) -> i32) -> Option<String> {
    // LOCALE_NAME_MAX_LENGTH, more than any locale or geo name.
    let mut buf = [0u16; 85];
    // SAFETY: the buffer is writable and its length is passed with it; the
    // call writes at most that many UTF-16 units and returns how many.
    let n = unsafe { get(buf.as_mut_ptr(), buf.len() as i32) };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
}

#[cfg(windows)]
fn system_locale_tag() -> Option<String> {
    windows_name(GetUserDefaultLocaleName)
}

/// The two-letter country of the user's home location (Windows 10 1709+).
#[cfg(windows)]
fn system_home_region() -> Option<String> {
    windows_name(GetUserDefaultGeoName)
        .filter(|g| g.len() == 2 && g.chars().all(|c| c.is_ascii_alphabetic()))
        .map(|g| g.to_ascii_uppercase())
}

#[cfg(not(windows))]
fn system_locale_tag() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty() && v != "C" && v != "POSIX")
}

#[cfg(not(windows))]
fn system_home_region() -> Option<String> {
    None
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

/// Returns an error when a capability is missing, for guarding commands.
/// `feature` names it for the message: `err.feature.<feature>` in the
/// interface's dictionaries.
pub fn require(supported: bool, feature: &str) -> Result<(), String> {
    if supported {
        Ok(())
    } else {
        let name = crate::errors::coded(&format!("feature.{feature}"), &[]);
        Err(err!("unsupported", feature = name))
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
        .map_err(|e| err!("browser.open", e = e))
}

/// Shows a file selected in the system file explorer.
pub fn reveal_in_folder(app: &AppHandle, path: &Path) -> Result<(), String> {
    require(capabilities().reveal_in_folder, "reveal")?;
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|e| err!("folder.open", e = e))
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
        if !is_media_path(path) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        out.push(MediaFile {
            path: path.to_path_buf(),
            ext: ext_of(path),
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
    fn the_free_space_of_a_disk_is_read() {
        let free = free_space(&std::env::temp_dir()).expect("free space of the temp folder");
        assert!(free > 0);
        assert_eq!(free_space(Path::new("/no/such/folder/annntube")), None);
    }

    #[test]
    fn reads_locale_tags() {
        let l = |lang: &str, region: &str| Locale {
            lang: lang.into(),
            region: region.into(),
        };
        assert_eq!(Locale::parse("vi-VN"), l("vi", "VN"));
        assert_eq!(Locale::parse("en_US.UTF-8"), l("en", "US"));
        assert_eq!(Locale::parse("sr-Latn-RS"), l("sr", "RS"));
        assert_eq!(Locale::parse("ja"), l("ja", ""));
        assert_eq!(Locale::parse(""), l("", ""));
        assert_eq!(Locale::parse("not a locale"), l("", ""));
    }

    #[test]
    fn system_locale_is_well_formed() {
        // Whatever this machine is set to, what comes out is usable as is.
        let l = system_locale();
        assert!(
            l.lang.is_empty() || (2..=3).contains(&l.lang.len()),
            "{l:?}"
        );
        assert!(l.region.is_empty() || l.region.len() == 2, "{l:?}");
        assert!(l.lang.chars().all(|c| c.is_ascii_lowercase()), "{l:?}");
        assert!(l.region.chars().all(|c| c.is_ascii_uppercase()), "{l:?}");
        eprintln!("system locale: {l:?}");
    }

    #[test]
    fn reads_what_ffmpeg_says_of_a_file() {
        let raw = "Input #0, matroska,webm, from 'a, 9x9.mkv':
  Metadata:
    title           : first line
                    :   Stream #0:9: Video: fake, yuv420p, 1x1
    ENCODER         : Lavf62
  Duration: 01:02:59.86, start: 0.000000, bitrate: 2842 kb/s
  Chapters:
    Chapter #0:0: start 0.000000, end 9.000000
  Stream #0:0: Video: mjpeg (Baseline), yuvj420p(pc, bt470bg/unknown/unknown), 600x600 [SAR 1:1 DAR 1:1], 90k tbr (attached pic)
  Stream #0:1[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 720x1280 [SAR 1:1 DAR 9:16], 2701 kb/s, 30 fps (default)
    Metadata:
      handler_name    : VideoHandler
  Stream #0:2[0x2](eng): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, stereo, fltp, 128 kb/s (default)
  Stream #0:3: Audio: none, 48000 Hz
  Stream #0:4(vie): Subtitle: ass (ssa)
  Stream #0:5: Attachment: ttf
At least one output file must be specified
";
        let i = parse_ffmpeg_banner(raw);
        assert!((i.duration - 3779.86).abs() < 1e-6);
        assert_eq!((i.width, i.height), (Some(720), Some(1280)));
        assert_eq!(i.video_codec.as_deref(), Some("h264"));
        assert_eq!(i.audio_codec.as_deref(), Some("aac"));
        assert_eq!(i.audio_tracks, ["aac", ""]);
        assert_eq!(i.subtitle_tracks, ["ass"]);

        let audio = parse_ffmpeg_banner(
            "  Duration: N/A, bitrate: 128 kb/s\r\n  Stream #0:0: Audio: mp3, 44100 Hz\r\n",
        );
        assert_eq!(audio.duration, 0.0);
        assert_eq!(audio.width, None);
        assert_eq!(audio.audio_codec.as_deref(), Some("mp3"));
        assert_eq!(parse_ffmpeg_banner("garbage"), MediaInfo::default());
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
        let e = require(false, "compress").unwrap_err();
        assert_eq!(crate::errors::code_of(&e).as_deref(), Some("unsupported"));
        assert!(e.contains("feature.compress"), "{e}");
    }
}
