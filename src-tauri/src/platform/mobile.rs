//! Mobile (Android / iOS) implementation.
//!
//! Placeholder services so the core compiles and runs on phones and TV boxes:
//! the library and player work, while features that need native media APIs
//! (durations, thumbnails, trash) report themselves as unavailable until the
//! Android/iOS plugins (MediaMetadataRetriever / AVFoundation, MediaStore/SAF)
//! are implemented.

use super::{Capabilities, MediaProbe, Platform, Storage, Thumbnailer};
use std::path::Path;

struct NoProbe;

impl MediaProbe for NoProbe {
    fn duration(&self, _path: &Path) -> f64 {
        0.0
    }

    fn dimensions(&self, _path: &Path) -> Option<(u32, u32)> {
        None
    }
}

struct NoThumbnailer;

impl Thumbnailer for NoThumbnailer {
    fn extract_frame(&self, _video: &Path, _at_secs: f64, _out: &Path) -> bool {
        false
    }
}

struct MobileStorage;

impl Storage for MobileStorage {
    fn move_to_trash(&self, _path: &Path) -> bool {
        false
    }
}

pub fn platform() -> Platform {
    Platform {
        probe: Box::new(NoProbe),
        thumbnailer: Box::new(NoThumbnailer),
        storage: Box::new(MobileStorage),
    }
}

pub fn capabilities() -> Capabilities {
    Capabilities {
        os: std::env::consts::OS.to_string(),
        desktop: false,
        media_tools: false,
        compress: false,
        external_engine: false,
        browser_cookies: false,
        sign_in_window: super::SIGN_IN_WINDOW,
        reveal_in_folder: false,
        trash: false,
        folder_picker: false,
        drag_drop: false,
        window_controls: false,
    }
}
