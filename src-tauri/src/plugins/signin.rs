//! Signing in to a source, and the cookies yt-dlp gets for it.
//!
//! The site's own sign-in page opens in a window of the app with a browser
//! profile of its own, one per source. The app never sees the password: it
//! waits for the cookie the extension names (`login_cookie`), hides the window
//! as soon as the user is done, and keeps the cookies of the source's domains
//! in memory. The profile holds them between runs, encrypted by the web view.
//! yt-dlp reads them from a file that exists only while it runs.
//!
//! Where that window is not available, or for a source without `login_cookie`,
//! yt-dlp can read the cookies of a browser the user picks instead.

use super::*;
use crate::db::{remove_setting, setting, write_setting};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// Whose cookies a source's requests carry.
#[derive(Clone, Debug, Default)]
pub enum Cookies {
    #[default]
    None,
    /// Read by yt-dlp from this browser.
    Browser(String),
    /// The account signed in to in the app's own window.
    Session(Arc<SignInSite>),
}

/// What the app needs to know to find a source's session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInSite {
    pub id: String,
    /// The cookie the site sets once the user is signed in.
    pub login_cookie: String,
    /// Only cookies of these domains leave the window.
    pub domains: Vec<String>,
}

impl SignInSite {
    /// The site of `info`, when its extension supports signing in in the app.
    fn of(info: &PluginInfo) -> Option<Self> {
        Some(Self {
            id: info.id.clone(),
            login_cookie: info.login_cookie.clone()?,
            domains: info.domains.clone(),
        })
    }

    /// Whether `url` is a secure page of the site.
    fn has_page(&self, url: &str) -> bool {
        reqwest::Url::parse(url)
            .is_ok_and(|u| u.scheme() == "https" && u.host_str().is_some_and(|h| self.owns(h)))
    }

    pub(super) fn owns(&self, host: &str) -> bool {
        let host = host.trim_start_matches('.');
        self.domains
            .iter()
            .any(|d| host == d || host.ends_with(&format!(".{d}")))
    }
}

pub(super) fn signed_in_key(id: &str) -> String {
    format!("plugin.{id}.signed_in")
}

/// The cookies `info`'s requests carry: the account signed in to in the app,
/// else the browser the user picked.
pub(super) fn get_plugin_cookies(db: &DbState, info: &PluginInfo) -> Cookies {
    if crate::platform::SIGN_IN_WINDOW {
        if let Some(site) = SignInSite::of(info) {
            let signed_in =
                db.0.lock()
                    .is_ok_and(|c| setting(&c, &signed_in_key(&site.id)).as_deref() == Some("1"));
            if signed_in {
                return Cookies::Session(Arc::new(site));
            }
        }
    }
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

/// yt-dlp's cookie file; gone once this is dropped.
pub struct CookieFile(PathBuf);

impl Drop for CookieFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Cookies {
    /// Whether requests carry an account's cookies.
    pub fn any(&self) -> bool {
        match self {
            Cookies::None => false,
            Cookies::Browser(b) => !is_unreadable(b),
            Cookies::Session(_) => true,
        }
    }

    /// The account's cookies for a script source. Those of a browser are not
    /// for it: only yt-dlp can read them.
    pub(super) fn account(&self, app: &AppHandle) -> Option<account::AccountCookies> {
        let Cookies::Session(site) = self else {
            return None;
        };
        let text = session(app, site)?;
        Some(account::AccountCookies::parse(site.clone(), &text))
    }

    /// Has the site renew the session, for one it seems to take no longer: its
    /// `homepage` is opened out of sight with the account's own profile, as a
    /// browser would, and the cookies are read again. Returns whether there
    /// are new ones; tried once in `RENEW_EVERY` for each source.
    pub(super) fn renew(&self, app: &AppHandle, homepage: Option<&str>) -> bool {
        let Cookies::Session(site) = self else {
            return false;
        };
        let Some(url) = homepage.filter(|h| site.has_page(h)) else {
            return false;
        };
        if under_way(&site.id).is_some() || !may_renew(&site.id) {
            return false;
        }
        let before = session(app, site);
        match window::visit(app, site, url) {
            Ok(Some(text)) => {
                let old: std::collections::HashSet<&str> =
                    before.as_deref().unwrap_or("").lines().collect();
                let new = text.lines().filter(|l| !old.contains(l)).count();
                // Signed out of meanwhile: nothing is kept.
                if signed_in(app, &site.id) {
                    keep_session(&site.id, Some(text));
                }
                logs::error(
                    &site.id,
                    &format!("the site was visited to renew the sign-in; {new} cookies are new"),
                );
                new > 0
            }
            Ok(None) => {
                logs::error(&site.id, "the site no longer takes the sign-in");
                false
            }
            Err(e) => {
                logs::error(&site.id, &format!("renewing the sign-in: {e}"));
                false
            }
        }
    }

    /// Adds the cookies to a yt-dlp command. Keep what it returns until
    /// yt-dlp has ended.
    pub fn apply(&self, app: &AppHandle, cmd: &mut std::process::Command) -> Option<CookieFile> {
        match self {
            Cookies::Browser(b) if !is_unreadable(b) => {
                cmd.args(["--cookies-from-browser", b]);
                None
            }
            Cookies::Session(site) => {
                let text = session(app, site)?;
                let file = write_cookie_file(app, &text)
                    .inspect_err(|e| logs::error(&site.id, &format!("cookie file: {e}")))
                    .ok()?;
                cmd.arg("--cookies").arg(&file.0);
                Some(file)
            }
            _ => None,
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

const RENEW_EVERY: Duration = Duration::from_secs(30 * 60);

/// Whether a source's session may be renewed now; if so, not again for a while.
fn may_renew(id: &str) -> bool {
    static LAST: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);
    let Ok(mut guard) = LAST.lock() else {
        return false;
    };
    let last = guard.get_or_insert_with(HashMap::new);
    if last.get(id).is_some_and(|at| at.elapsed() < RENEW_EVERY) {
        return false;
    }
    last.insert(id.to_string(), Instant::now());
    true
}

fn signed_in(app: &AppHandle, id: &str) -> bool {
    app.state::<DbState>()
        .0
        .lock()
        .is_ok_and(|c| setting(&c, &signed_in_key(id)).as_deref() == Some("1"))
}

fn cookie_file_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join("cookie-files"))
}

/// Deletes cookie files left by a run that ended abruptly.
pub fn clear_cookie_files(app: &AppHandle) {
    if let Ok(dir) = cookie_file_dir(app) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn write_cookie_file(app: &AppHandle, text: &str) -> Result<CookieFile, String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = cookie_file_dir(app)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let file = CookieFile(dir.join(format!("{}-{n}.txt", std::process::id())));
    std::fs::write(&file.0, text).map_err(|e| e.to_string())?;
    Ok(file)
}

/// One cookie as yt-dlp's file has it.
struct FileCookie<'a> {
    domain: &'a str,
    path: &'a str,
    secure: bool,
    http_only: bool,
    /// Unix seconds; 0 for one without an expiry.
    expires: i64,
    name: &'a str,
    value: &'a str,
}

/// A line of a Netscape cookie file; `None` for a cookie that would break it.
fn cookie_line(c: &FileCookie<'_>) -> Option<String> {
    let broken = |s: &str| s.chars().any(char::is_control);
    if c.name.is_empty() || [c.domain, c.path, c.name, c.value].into_iter().any(broken) {
        return None;
    }
    let yes_no = |b: bool| if b { "TRUE" } else { "FALSE" };
    Some(format!(
        "{}{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        if c.http_only { "#HttpOnly_" } else { "" },
        c.domain,
        yes_no(c.domain.starts_with('.')),
        c.path,
        yes_no(c.secure),
        c.expires,
        c.name,
        c.value,
    ))
}

/// The signed-in accounts' cookies, as the text of a cookie file.
static SESSIONS: Mutex<Option<HashMap<String, Arc<str>>>> = Mutex::new(None);

fn keep_session(id: &str, text: Option<Arc<str>>) {
    let mut sessions = SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    let map = sessions.get_or_insert_with(HashMap::new);
    match text {
        Some(t) => map.insert(id.to_string(), t),
        None => map.remove(id),
    };
}

/// The account's cookies, read from its profile the first time in a run.
fn session(app: &AppHandle, site: &SignInSite) -> Option<Arc<str>> {
    // Held while reading: a profile opens once, however many ask.
    let mut sessions = SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    let map = sessions.get_or_insert_with(HashMap::new);
    if let Some(text) = map.get(&site.id) {
        return Some(text.clone());
    }
    match window::read_profile(app, site) {
        Ok(Some(text)) => {
            map.insert(site.id.clone(), text.clone());
            Some(text)
        }
        Ok(None) => {
            // The site ended the session, or it ran out.
            set_signed_in(app, &site.id, false);
            announce(app, &site.id, "signed_out", None);
            None
        }
        Err(e) => {
            logs::error(&site.id, &format!("reading the account: {e}"));
            None
        }
    }
}

/// Notes whether the account is signed in; `account://changed` tells the
/// interface when that is new, so lists made for the user are made again.
fn set_signed_in(app: &AppHandle, id: &str, on: bool) {
    let db = app.state::<DbState>();
    let Ok(conn) = db.0.lock() else {
        return;
    };
    let was = setting(&conn, &signed_in_key(id)).as_deref() == Some("1");
    let saved = if on {
        write_setting(&conn, &signed_in_key(id), "1")
    } else {
        remove_setting(&conn, &signed_in_key(id))
    };
    if let Err(e) = saved {
        logs::error(id, &format!("saving the account's state: {e}"));
    }
    drop(conn);
    if was != on {
        feed::forget_feed_start(id);
        let _ = app.emit("account://changed", serde_json::json!({ "id": id }));
    }
}

/// Sign-ins under way: `waiting` for the user, or `checking` what they did.
static UNDER_WAY: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);

fn under_way(id: &str) -> Option<&'static str> {
    UNDER_WAY.lock().ok()?.as_ref()?.get(id).copied()
}

/// Tells the interface where a source's account stands.
fn announce(app: &AppHandle, id: &str, state: &'static str, error: Option<String>) {
    if let Ok(mut m) = UNDER_WAY.lock() {
        let map = m.get_or_insert_with(HashMap::new);
        if matches!(state, "waiting" | "checking") {
            map.insert(id.to_string(), state);
        } else {
            map.remove(id);
        }
    }
    let _ = app.emit(
        "account://update",
        serde_json::json!({ "id": id, "state": state, "error": error }),
    );
}

fn find_info(app: &AppHandle, id: &str) -> Option<PluginInfo> {
    all_adapters(app)
        .into_iter()
        .map(|a| a.info())
        .find(|i| i.id == id)
}

/// `signed_out`, `waiting`, `checking` or `signed_in`.
#[tauri::command]
pub fn plugin_account(db: State<'_, DbState>, id: String) -> &'static str {
    if let Some(state) = under_way(&id) {
        return state;
    }
    let on =
        db.0.lock()
            .is_ok_and(|c| setting(&c, &signed_in_key(&id)).as_deref() == Some("1"));
    if on {
        "signed_in"
    } else {
        "signed_out"
    }
}

/// Opens the source's sign-in page; what comes of it is announced.
/// `title` names the window, in the user's language.
#[tauri::command]
pub async fn plugin_sign_in(app: AppHandle, id: String, title: String) -> Result<(), String> {
    let info = find_info(&app, &id).ok_or_else(|| err!("signin.unsupported"))?;
    let (Some(site), Some(url)) = (SignInSite::of(&info), info.login_url.clone()) else {
        return Err(err!("signin.unsupported"));
    };
    if !crate::platform::SIGN_IN_WINDOW {
        return Err(err!("signin.unsupported"));
    }
    if under_way(&id).is_some() {
        window::bring_up(&app, &id);
        return Ok(());
    }
    announce(&app, &id, "waiting", None);
    tauri::async_runtime::spawn_blocking(move || {
        match window::sign_in(&app, &site, &url, &title) {
            Ok(Some(text)) => {
                keep_session(&site.id, Some(text));
                set_signed_in(&app, &site.id, true);
                announce(&app, &site.id, "signed_in", None);
            }
            Ok(None) => {
                window::drop_profile(&app, &site.id);
                announce(&app, &site.id, "signed_out", None);
            }
            Err(e) => {
                window::drop_profile(&app, &site.id);
                logs::error(&site.id, &format!("sign-in window: {e}"));
                announce(
                    &app,
                    &site.id,
                    "signed_out",
                    Some(err!("signin.window", detail = e)),
                );
            }
        }
    });
    Ok(())
}

/// Closes the sign-in window; the sign-in then ends as signed out.
#[tauri::command]
pub async fn plugin_cancel_sign_in(app: AppHandle, id: String) {
    window::close(&app, &id);
}

/// When the app closes: ends what sign-ins under way have opened.
pub fn close_sign_in_popups() {
    window::close_popups(None);
}

/// Forgets the account: its cookies in memory and its browser profile.
#[tauri::command]
pub async fn plugin_sign_out(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || sign_out(&app, &id))
        .await
        .map_err(|e| e.to_string())?
}

pub(super) fn sign_out(app: &AppHandle, id: &str) -> Result<(), String> {
    if !registry::is_valid_plugin_id(id) {
        return Err(err!("signin.unsupported"));
    }
    window::close(app, id);
    set_signed_in(app, id, false);
    keep_session(id, None);
    let forgotten = window::forget_profile(app, id);
    announce(app, id, "signed_out", None);
    forgotten.map_err(|e| err!("signin.signOut", detail = e))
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
        let (mut cmd, _temp) = engine_cmd(&bin);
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

/// The windows themselves.
#[cfg(desktop)]
mod window {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use tauri::webview::{cookie, Cookie, NewWindowResponse};
    use tauri::{Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

    /// How long the site may take to sign the user in after its sign-in page,
    /// before the window comes back in case it asks for more.
    const SITE_ANSWERS_WITHIN: Duration = Duration::from_secs(8);
    /// Cookies without an expiry would be lost with the window.
    const KEEP_SESSION_COOKIES: cookie::time::Duration = cookie::time::Duration::days(30);

    fn label(id: &str) -> String {
        format!("sign-in-{id}")
    }

    fn renewing(id: &str) -> String {
        format!("renew-{id}")
    }

    fn profile(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
        let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
        Ok(dir.join("accounts").join(id))
    }

    pub fn bring_up(app: &AppHandle, id: &str) {
        // Not while hidden: the site is finishing the sign-in.
        if let Some(w) = app.get_webview_window(&label(id)) {
            if w.is_visible().unwrap_or(false) {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }
    }

    pub fn close(app: &AppHandle, id: &str) {
        for label in [label(id), renewing(id)] {
            if let Some(w) = app.get_webview_window(&label) {
                let _ = w.destroy();
            }
        }
    }

    /// The cookies of the site's own domains.
    fn own_cookies(w: &WebviewWindow, site: &SignInSite) -> Result<Vec<Cookie<'static>>, String> {
        let all = w.cookies().map_err(|e| e.to_string())?;
        Ok(all
            .into_iter()
            .filter(|c| c.domain().is_some_and(|d| site.owns(d)))
            .collect())
    }

    fn is_signed_in(cookies: &[Cookie<'static>], site: &SignInSite) -> bool {
        cookies
            .iter()
            .any(|c| c.name() == site.login_cookie && !matches!(c.value(), "" | "0"))
    }

    fn as_file(cookies: &[Cookie<'static>]) -> Arc<str> {
        let mut text = String::from("# Netscape HTTP Cookie File\n");
        for c in cookies {
            let line = cookie_line(&FileCookie {
                domain: c.domain().unwrap_or(""),
                path: c.path().unwrap_or("/"),
                secure: c.secure() == Some(true),
                http_only: c.http_only() == Some(true),
                expires: c.expires_datetime().map_or(0, |t| t.unix_timestamp()),
                name: c.name(),
                value: c.value(),
            });
            text.extend(line);
        }
        text.into()
    }

    /// A window showing nothing, to reach a profile.
    fn hidden(app: &AppHandle, id: &str) -> Result<WebviewWindow, String> {
        let blank = "about:blank".parse().map_err(|_| "about:blank")?;
        WebviewWindowBuilder::new(app, format!("account-{id}"), WebviewUrl::External(blank))
            .visible(false)
            .skip_taskbar(true)
            .data_directory(profile(app, id)?)
            .build()
            .map_err(|e| e.to_string())
    }

    /// The cookies the profile holds; `None` when they are not of a signed-in user.
    pub fn read_profile(app: &AppHandle, site: &SignInSite) -> Result<Option<Arc<str>>, String> {
        if !profile(app, &site.id)?.exists() {
            return Ok(None);
        }
        let w = hidden(app, &site.id)?;
        let cookies = own_cookies(&w, site);
        let _ = w.destroy();
        let cookies = cookies?;
        Ok(is_signed_in(&cookies, site).then(|| as_file(&cookies)))
    }

    /// How long a page may take to load when it is visited to renew a session.
    const PAGE_LOADS_WITHIN: Duration = Duration::from_secs(12);
    /// Sites renew their cookies from scripts that run after the page is there.
    const PAGE_WORKS_FOR: Duration = Duration::from_secs(3);

    /// Opens `url` out of sight with the account's profile and gives the
    /// cookies it then holds; `None` when they are not of a signed-in user.
    pub fn visit(
        app: &AppHandle,
        site: &SignInSite,
        url: &str,
    ) -> Result<Option<Arc<str>>, String> {
        let url: Url = url.parse().map_err(|_| "homepage")?;
        let (tx, loaded) = channel();
        let w = WebviewWindowBuilder::new(app, renewing(&site.id), WebviewUrl::External(url))
            .visible(false)
            .skip_taskbar(true)
            .data_directory(profile(app, &site.id)?)
            .on_download(|_, _| false)
            .on_new_window(|_, _| NewWindowResponse::Deny)
            .on_navigation(is_web)
            .on_page_load(move |_, p| {
                if p.event() == tauri::webview::PageLoadEvent::Finished {
                    let _ = tx.send(());
                }
            })
            .build()
            .map_err(|e| e.to_string())?;
        let _ = loaded.recv_timeout(PAGE_LOADS_WITHIN);
        std::thread::sleep(PAGE_WORKS_FOR);
        let cookies = own_cookies(&w, site).map(|c| settled(&w, site, c));
        if let Ok(cookies) = &cookies {
            keep_past_the_window(&w, cookies);
        }
        let _ = w.destroy();
        let cookies = cookies?;
        Ok(is_signed_in(&cookies, site).then(|| as_file(&cookies)))
    }

    /// Gives cookies that would end with the window an expiry.
    fn keep_past_the_window(w: &WebviewWindow, cookies: &[Cookie<'static>]) {
        for c in cookies.iter().filter(|c| c.expires_datetime().is_none()) {
            let mut c = c.clone();
            c.set_max_age(KEEP_SESSION_COOKIES);
            let _ = w.set_cookie(c);
        }
    }

    /// Deletes the profile of a sign-in that came to nothing.
    pub fn drop_profile(app: &AppHandle, id: &str) {
        if let Ok(dir) = profile(app, id) {
            remove_dir_with_retry(&dir);
        }
    }

    pub fn forget_profile(app: &AppHandle, id: &str) -> Result<(), String> {
        let dir = profile(app, id)?;
        if !dir.exists() {
            return Ok(());
        }
        let w = hidden(app, id)?;
        let cleared = w.clear_all_browsing_data();
        // The web view clears on its own time.
        let mut empty = false;
        for _ in 0..15 {
            std::thread::sleep(Duration::from_millis(200));
            empty = w.cookies().is_ok_and(|c| c.is_empty());
            if empty {
                break;
            }
        }
        let _ = w.destroy();
        // The files stay in use until its browser process has ended.
        remove_dir_with_retry(&dir);
        cleared.map_err(|e| e.to_string())?;
        if empty || !dir.exists() {
            Ok(())
        } else {
            Err(dir.display().to_string())
        }
    }

    /// Where the window went.
    struct Went {
        host: String,
        /// Back at the source's site from another one that signs users in.
        back: bool,
    }

    fn is_web(url: &Url) -> bool {
        matches!(url.scheme(), "https" | "about")
    }

    /// Shows the sign-in page until the user is signed in; `None` when they
    /// closed the window.
    pub fn sign_in(
        app: &AppHandle,
        site: &SignInSite,
        url: &str,
        title: &str,
    ) -> Result<Option<Arc<str>>, String> {
        let result = wait_for_user(app, site, url, title);
        close(app, &site.id);
        close_popups(Some(&site.id));
        result
    }

    /// The browser process of each sign-in under way whose page has opened
    /// windows of its own ("Continue with …" of another account).
    static POPUPS: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);

    /// Closes the windows the page of a sign-in opened, or of all of them.
    /// They would outlive it, and the app, and keep the profile in use.
    pub fn close_popups(id: Option<&str>) {
        let processes: Vec<u32> = match (POPUPS.lock(), id) {
            (Ok(mut m), Some(id)) => m.as_mut().and_then(|m| m.remove(id)).into_iter().collect(),
            (Ok(mut m), None) => m.take().unwrap_or_default().into_values().collect(),
            (Err(_), _) => Vec::new(),
        };
        processes.into_iter().for_each(close_windows_of);
    }

    /// The process showing this window's pages: one for each profile.
    #[cfg(windows)]
    fn browser_process(w: &WebviewWindow) -> Option<u32> {
        let (tx, rx) = channel();
        w.with_webview(move |pw| {
            let mut id = 0;
            // SAFETY: plain COM calls on the controller wry hands out, made on the UI thread.
            let read = unsafe {
                pw.controller()
                    .CoreWebView2()
                    .and_then(|core| core.BrowserProcessId(&mut id))
            };
            let _ = tx.send(read.ok().map(|()| id));
        })
        .ok()?;
        rx.recv_timeout(Duration::from_secs(3)).ok()?
    }

    #[cfg(not(windows))]
    fn browser_process(_: &WebviewWindow) -> Option<u32> {
        None
    }

    /// Asks the windows of a process to close, as pressing their X does, until
    /// it has ended. One call closes one window.
    fn close_windows_of(process: u32) {
        for _ in 0..10 {
            let mut cmd = silent_cmd("taskkill");
            cmd.args(["/PID", &process.to_string()]);
            match run_output_with_timeout(cmd, Duration::from_secs(5)) {
                Ok(out) if out.status.success() => std::thread::sleep(Duration::from_millis(200)),
                _ => return,
            }
        }
    }

    fn wait_for_user(
        app: &AppHandle,
        site: &SignInSite,
        url: &str,
        title: &str,
    ) -> Result<Option<Arc<str>>, String> {
        // What an earlier, ended session left would look like a new one.
        remove_dir_with_retry(&profile(app, &site.id)?);
        let url: Url = url.parse().map_err(|_| "login_url")?;
        let title: String = title.chars().take(80).collect();
        let (tx, went) = channel::<Went>();
        let elsewhere = AtomicBool::new(false);
        let own = site.clone();
        // Known once the window is there, which is before its page opens another.
        let browser = Arc::new(AtomicU32::new(0));
        let (opener, id) = (browser.clone(), site.id.clone());
        let mut builder =
            WebviewWindowBuilder::new(app, label(&site.id), WebviewUrl::External(url))
                .title(&title)
                .inner_size(960.0, 720.0)
                .center()
                .data_directory(profile(app, &site.id)?)
                .on_download(|_, _| false)
                // "Continue with …" of another account opens a small window.
                .on_new_window(move |u, _| {
                    let process = opener.load(Ordering::SeqCst);
                    if !is_web(&u) || process == 0 {
                        return NewWindowResponse::Deny;
                    }
                    if let Ok(mut m) = POPUPS.lock() {
                        m.get_or_insert_with(HashMap::new)
                            .insert(id.clone(), process);
                    }
                    NewWindowResponse::Allow
                })
                .on_navigation(move |u| {
                    let host = u.host_str().unwrap_or("").to_string();
                    if !host.is_empty() {
                        let is_own = own.owns(&host);
                        let back = elsewhere.swap(!is_own, Ordering::SeqCst) && is_own;
                        let _ = tx.send(Went { host, back });
                    }
                    is_web(u)
                });
        if let Some(main) = app.get_webview_window("main") {
            builder = builder.parent(&main).map_err(|e| e.to_string())?;
        }
        let w = builder.build().map_err(|e| e.to_string())?;
        browser.store(browser_process(&w).unwrap_or(0), Ordering::SeqCst);

        let mut hidden_at: Option<Instant> = None;
        loop {
            match went.recv_timeout(Duration::from_millis(400)) {
                Ok(at) => {
                    let Some(w) = app.get_webview_window(&label(&site.id)) else {
                        return Ok(None);
                    };
                    // Says whose page asks for the password.
                    let _ = w.set_title(&format!("{title} — {}", at.host));
                    if at.back && hidden_at.is_none() {
                        let _ = w.hide();
                        hidden_at = Some(Instant::now());
                        announce(app, &site.id, "checking", None);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
            }
            let Some(w) = app.get_webview_window(&label(&site.id)) else {
                return Ok(None);
            };
            let Ok(cookies) = own_cookies(&w, site) else {
                continue;
            };
            if is_signed_in(&cookies, site) {
                let _ = w.hide();
                announce(app, &site.id, "checking", None);
                let cookies = settled(&w, site, cookies);
                if app.get_webview_window(&label(&site.id)).is_none() {
                    // Closed meanwhile: the extension was uninstalled.
                    return Ok(None);
                }
                keep_past_the_window(&w, &cookies);
                let _ = w.destroy();
                return Ok(Some(as_file(&cookies)));
            }
            if hidden_at.is_some_and(|t| t.elapsed() > SITE_ANSWERS_WITHIN) {
                hidden_at = None;
                let _ = w.show();
                let _ = w.set_focus();
                announce(app, &site.id, "waiting", None);
            }
        }
    }

    /// The cookies once the site has stopped adding to them.
    fn settled(
        w: &WebviewWindow,
        site: &SignInSite,
        mut cookies: Vec<Cookie<'static>>,
    ) -> Vec<Cookie<'static>> {
        let names = |list: &[Cookie<'static>]| {
            let mut n: Vec<String> = list.iter().map(|c| c.name().to_string()).collect();
            n.sort();
            n
        };
        let mut same = 0;
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(300));
            let Ok(now) = own_cookies(w, site) else {
                break;
            };
            same = if names(&now) == names(&cookies) {
                same + 1
            } else {
                0
            };
            cookies = now;
            if same >= 4 {
                break;
            }
        }
        cookies
    }
}

#[cfg(mobile)]
mod window {
    use super::*;

    pub fn bring_up(_: &AppHandle, _: &str) {}
    pub fn close(_: &AppHandle, _: &str) {}
    pub fn close_popups(_: Option<&str>) {}
    pub fn drop_profile(_: &AppHandle, _: &str) {}
    pub fn read_profile(_: &AppHandle, _: &SignInSite) -> Result<Option<Arc<str>>, String> {
        Ok(None)
    }
    pub fn visit(_: &AppHandle, _: &SignInSite, _: &str) -> Result<Option<Arc<str>>, String> {
        Ok(None)
    }
    pub fn forget_profile(_: &AppHandle, _: &str) -> Result<(), String> {
        Ok(())
    }
    pub fn sign_in(
        _: &AppHandle,
        _: &SignInSite,
        _: &str,
        _: &str,
    ) -> Result<Option<Arc<str>>, String> {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_sites_own_pages_renew_a_session_and_not_often() {
        let site = SignInSite {
            id: "renew-test".into(),
            login_cookie: "SID".into(),
            domains: vec!["tube.test".into()],
        };
        assert!(site.has_page("https://www.tube.test/"));
        assert!(!site.has_page("http://www.tube.test/"));
        assert!(!site.has_page("https://eviltube.test/"));
        assert!(may_renew(&site.id));
        assert!(!may_renew(&site.id));
        assert!(may_renew("renew-test-2"));
    }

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

    #[test]
    fn a_site_owns_its_domains_and_their_subdomains_only() {
        let site = SignInSite {
            id: "tube".into(),
            login_cookie: "SID".into(),
            domains: vec!["tube.test".into()],
        };
        assert!(site.owns("tube.test"));
        assert!(site.owns(".tube.test"));
        assert!(site.owns("www.tube.test"));
        assert!(!site.owns("eviltube.test"));
        assert!(!site.owns("tube.test.evil.example"));
        assert!(!site.owns(""));
    }

    #[test]
    fn cookie_file_lines() {
        let c = FileCookie {
            domain: ".tube.test",
            path: "/",
            secure: true,
            http_only: true,
            expires: 5,
            name: "SID",
            value: "a=b",
        };
        assert_eq!(
            cookie_line(&c).as_deref(),
            Some("#HttpOnly_.tube.test\tTRUE\t/\tTRUE\t5\tSID\ta=b\n")
        );
        // A line break would let a site write cookies for another one.
        assert!(cookie_line(&FileCookie {
            value: "a\n.other.test\tTRUE",
            ..c
        })
        .is_none());
    }
}
