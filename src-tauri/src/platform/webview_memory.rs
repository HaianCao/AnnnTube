//! Lets the page give memory back while the window is minimized.
//!
//! WebView2 keeps decoded images, GPU tiles and caches around while hidden.
//! Its "low" memory target makes it drop what it can rebuild; scripts and
//! playing media keep running, so background audio is not interrupted.
//! Other platforms manage this themselves, so it does nothing there.

use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{Runtime, Window};

/// Whether the low target is on now, so dragging the window edge (many resize
/// events) does not call into WebView2 each time.
static LOW: AtomicBool = AtomicBool::new(false);

pub fn on_window_resized<R: Runtime>(window: &Window<R>) {
    let low = window.is_minimized().unwrap_or(false);
    if LOW.swap(low, Ordering::SeqCst) == low {
        return;
    }
    for wv in window.webviews() {
        set_low_memory(&wv, low);
    }
}

#[cfg(windows)]
fn set_low_memory<R: Runtime>(webview: &tauri::Webview<R>, low: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;
    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    let _ = webview.with_webview(move |pw| {
        // SAFETY: plain COM calls on the controller wry hands out, made on the UI thread.
        unsafe {
            if let Ok(core) = pw.controller().CoreWebView2() {
                // ICoreWebView2_19 needs runtime 114+; older runtimes keep the default.
                if let Ok(v19) = core.cast::<ICoreWebView2_19>() {
                    let _ = v19.SetMemoryUsageTargetLevel(level);
                }
            }
        }
    });
}

#[cfg(not(windows))]
fn set_low_memory<R: Runtime>(_webview: &tauri::Webview<R>, _low: bool) {}
