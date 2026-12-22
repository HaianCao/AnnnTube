//! The cookies yt-dlp gets for a source: those of a browser the user picks.

use super::*;
use std::collections::HashMap;
use std::time::Instant;

/// Whose cookies a source's requests carry.
#[derive(Clone, Debug, Default)]
pub enum Cookies {
    #[default]
    None,
    /// Read by yt-dlp from this browser.
    Browser(String),
}

/// The cookies `info`'s requests carry.
pub(super) fn get_plugin_cookies(db: &DbState, info: &PluginInfo) -> Cookies {
    browser_cookies(&get_plugin_cookies_browser(db, &info.id))
}

fn browser_cookies(browser: &str) -> Cookies {
    let b = browser.trim().to_lowercase();
    // "none" and anything unknown mean no cookies.
    if is_allowed_cookies_browser(&b) && crate::platform::capabilities().browser_cookies {
        Cookies::Browser(b)
    } else {
        Cookies::None
    }
}

/// Browsers whose cookies yt-dlp could not read, and when. They are left alone
/// for a while, so public videos play without failing first each time.
static UNREADABLE: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);
const UNREADABLE_FOR: Duration = Duration::from_secs(60);

fn is_unreadable(browser: &str) -> bool {
    UNREADABLE.lock().is_ok_and(|m| {
        m.as_ref()
            .and_then(|m| m.get(browser))
            .is_some_and(|at| at.elapsed() < UNREADABLE_FOR)
    })
}

/// Why yt-dlp could not read a browser's cookies, from what it printed.
fn browser_problem(stderr: &str) -> Option<&'static str> {
    let e = stderr.to_lowercase();
    if e.contains("could not copy") && e.contains("cookie") {
        Some("locked")
    } else if e.contains("dpapi") || e.contains("failed to decrypt") {
        Some("encrypted")
    } else if e.contains("could not find") && e.contains("cookies database") {
        Some("missing")
    } else if e.contains("failed to load cookies") {
        Some("unknown")
    } else {
        None
    }
}

impl Cookies {
    /// Whether requests carry an account's cookies.
    pub fn any(&self) -> bool {
        match self {
            Cookies::None => false,
            Cookies::Browser(b) => !is_unreadable(b),
        }
    }

    /// Adds the cookies to a yt-dlp command.
    pub fn apply(&self, cmd: &mut std::process::Command) {
        if let Cookies::Browser(b) = self {
            if !is_unreadable(b) {
                cmd.args(["--cookies-from-browser", b]);
            }
        }
    }

    /// Whether yt-dlp failed because the browser's cookies cannot be read. The
    /// next `apply` leaves them out, so the same command is worth running again.
    pub fn failed_to_read(&self, stderr: &str) -> bool {
        let (Cookies::Browser(b), Some(_)) = (self, browser_problem(stderr)) else {
            return false;
        };
        if is_unreadable(b) {
            return false;
        }
        if let Ok(mut m) = UNREADABLE.lock() {
            m.get_or_insert_with(HashMap::new)
                .insert(b.clone(), Instant::now());
        }
        true
    }
}

/// Whether yt-dlp can read `browser`'s cookies: `ok`, `locked` (it is open),
/// `encrypted`, `missing` (not installed) or `unknown`.
#[tauri::command]
pub async fn plugin_check_browser(app: AppHandle, browser: String) -> Result<String, String> {
    let b = browser.trim().to_lowercase();
    if !is_allowed_cookies_browser(&b) {
        return Ok("unknown".into());
    }
    let bin = ytdlp_path(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let mut cmd = silent_cmd(&bin);
        cmd.args(["--cookies-from-browser", &b])
            .args(["--socket-timeout", "3", "--retries", "0"])
            .args(["--extractor-retries", "0", "--simulate"])
            // Cookies are read before a request is made; nothing answers here.
            .args(["--", "https://127.0.0.1:1/"]);
        let Ok(out) = run_output_with_timeout(cmd, Duration::from_secs(20)) else {
            return "unknown".to_string();
        };
        let problem = browser_problem(&String::from_utf8_lossy(&out.stderr));
        if let Ok(mut m) = UNREADABLE.lock() {
            let map = m.get_or_insert_with(HashMap::new);
            match problem {
                Some(_) => map.insert(b.clone(), Instant::now()),
                None => map.remove(&b),
            };
        }
        problem.unwrap_or("ok").to_string()
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_known_browser_counts_as_cookies() {
        assert!(browser_cookies("Firefox").any());
        // What "disconnect" saves: an extension's own feed must not take it
        // for a signed-in user.
        assert!(!browser_cookies("none").any());
        assert!(!browser_cookies("").any());
        assert!(!browser_cookies("chrome; rm -rf /").any());
    }

    #[test]
    fn a_browser_that_cannot_be_read_is_left_out_once_known() {
        let vivaldi = Cookies::Browser("vivaldi".into());
        assert!(vivaldi.any());
        assert!(!vivaldi.failed_to_read("ERROR: HTTP Error 404"));
        let locked = "ERROR: Could not copy Chrome cookie database. See …";
        assert!(vivaldi.failed_to_read(locked));
        assert!(!vivaldi.any());
        assert!(!vivaldi.failed_to_read(locked), "tried again only once");
    }

    #[test]
    fn reasons_a_browser_cannot_be_read() {
        assert_eq!(
            browser_problem("ERROR: Could not copy Chrome cookie database."),
            Some("locked")
        );
        assert_eq!(
            browser_problem("ERROR: Failed to decrypt with DPAPI."),
            Some("encrypted")
        );
        assert_eq!(
            browser_problem("ERROR: could not find firefox cookies database in 'C:\\x'"),
            Some("missing")
        );
        assert_eq!(browser_problem("ERROR: Unable to connect"), None);
    }
}
