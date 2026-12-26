//! What the app leaves on the computer that nothing needs any more, deleted
//! each time it starts. An update starts the app again, so this also tidies up
//! after one.
//!
//! Only what the app made itself is touched, by the names it gives, and only
//! what is older than this run, so nothing in use goes. Other leftovers have
//! their own place: `prepare_engine_temp`, `clear_cookie_files`,
//! `remove_replaced_engines` and `db::prune_old_online_meta`.

use crate::db::DbState;
use rusqlite::Connection;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Manager};

/// How much a source's sign-in browser may keep of the site's pages.
const ACCOUNT_CACHE_LIMIT: u64 = 32 * 1024 * 1024;
/// What it keeps only to be faster. Its cookies and what the site stores for
/// the signed-in user are elsewhere.
const ACCOUNT_CACHES: [&str; 9] = [
    "Default/Cache",
    "Default/Code Cache",
    "Default/Service Worker",
    "Default/GPUCache",
    "Default/DawnWebGPUCache",
    "Default/DawnGraphiteCache",
    "GPUPersistentCache",
    "ShaderCache",
    "GrShaderCache",
];
/// Where those go first: moving them is quick, deleting is not.
const DISCARDED: &str = "discarded";

/// Unused room in the database file worth writing it anew for.
const DB_WASTE: i64 = 8 * 1024 * 1024;

/// Makes the database file as small as what is in it, when much was deleted.
pub fn compact_db(conn: &Connection) {
    let number = |name: &str| -> i64 {
        conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0))
            .unwrap_or(0)
    };
    let (free, all) = (number("freelist_count"), number("page_count"));
    if free * number("page_size") >= DB_WASTE && free * 4 >= all {
        if let Err(e) = conn.execute_batch("VACUUM") {
            eprintln!("[cleanup] compacting the database failed: {e}");
        }
    }
    // The journal beside it keeps the size it once grew to.
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
}

/// Deletes what is left of earlier runs. Called before any window opens: the
/// browsers of the accounts are not running yet.
pub fn run(app: &AppHandle) {
    let started = SystemTime::now();
    if let Ok(dir) = app.path().app_local_data_dir() {
        let discarded = dir.join(DISCARDED);
        discard_account_caches(&dir.join("accounts"), &discarded);
        std::thread::spawn(move || {
            let _ = std::fs::remove_dir_all(discarded);
        });
    }
    let app = app.clone();
    std::thread::spawn(move || {
        remove_leftovers(&app, started);
        crate::updater::remove_old_installer();
    });
}

fn discard_account_caches(accounts: &Path, discarded: &Path) {
    for account in entries(accounts) {
        let browser = account.join("EBWebView");
        let caches: Vec<PathBuf> = ACCOUNT_CACHES.iter().map(|c| browser.join(c)).collect();
        if caches
            .iter()
            .map(|c| crate::utils::dir_size(c))
            .sum::<u64>()
            <= ACCOUNT_CACHE_LIMIT
        {
            continue;
        }
        if std::fs::create_dir_all(discarded).is_err() {
            return;
        }
        for (n, cache) in caches.iter().enumerate() {
            // One still held by a browser that is closing stays for next time.
            let name = format!("{}-{n}", crate::utils::now_ms());
            let _ = std::fs::rename(cache, discarded.join(name));
        }
    }
}

/// What the database says is in use.
struct Known {
    library: PathBuf,
    /// The library's videos.
    videos: Vec<PathBuf>,
    /// Those with a compression on the list.
    jobs: Vec<PathBuf>,
}

fn known(app: &AppHandle) -> Option<Known> {
    let db = app.try_state::<DbState>()?;
    let conn = db.0.lock().ok()?;
    let paths = |sql: &str| -> Option<Vec<PathBuf>> {
        let mut stmt = conn.prepare(sql).ok()?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).ok()?;
        rows.map(|r| r.ok().map(PathBuf::from)).collect()
    };
    Some(Known {
        library: crate::db::library_root(app, &conn),
        videos: paths("SELECT path FROM probe_cache")?,
        jobs: paths("SELECT path FROM jobs WHERE status <> 'done'")?,
    })
}

fn remove_leftovers(app: &AppHandle, started: SystemTime) {
    // Without knowing what is in use, nothing is deleted.
    let Some(known) = known(app) else { return };
    let data = crate::db::db_path(app).parent().map(Path::to_path_buf);
    if let Some(data) = data {
        remove_unfinished_files(&data, started);
        remove_unfinished_files(&data.join("plugins"), started);
        remove_unused_thumbnails(&data.join("thumbs"), &known.videos, started);
    }
    crate::plugins::remove_interrupted_downloads(&known.library, Some(started));
    let mut folders = HashSet::from([known.library.as_path()]);
    let videos = known.videos.iter().chain(&known.jobs);
    folders.extend(videos.filter_map(|v| v.parent()));
    for folder in folders {
        crate::compress::remove_unused_parts(folder, &known.jobs, started);
    }
}

fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> {
    let found = std::fs::read_dir(dir).into_iter().flatten().flatten();
    found.map(|e| e.path())
}

/// Whether `path` was last written before `time`; false when that is unknown.
pub fn older_than(path: &Path, time: SystemTime) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .is_ok_and(|at| at < time)
}

/// What `write_atomic` was writing when the app ended.
fn remove_unfinished_files(dir: &Path, started: SystemTime) {
    for file in entries(dir) {
        let unfinished = file.extension().is_some_and(|x| x == "tmp");
        if unfinished && file.is_file() && older_than(&file, started) {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// Pictures of videos no longer in the library.
fn remove_unused_thumbnails(thumbs: &Path, videos: &[PathBuf], started: SystemTime) {
    let used: HashSet<String> = videos
        .iter()
        .map(|v| crate::scanner::thumb_file_name(v))
        .collect();
    for file in entries(thumbs) {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        if name.ends_with(".jpg") && !used.contains(&*name) && older_than(&file, started) {
            let _ = std::fs::remove_file(&file);
        }
    }
}

/// Tries something up to `times` times, until `done`.
pub fn retry(times: u32, pause: Duration, mut done: impl FnMut() -> bool) {
    for _ in 0..times {
        if done() {
            return;
        }
        std::thread::sleep(pause);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_nothing_needs_goes() {
        let root =
            std::env::temp_dir().join(format!("annntube-cleanup-{}", crate::utils::now_ms()));
        let write = |path: &str, bytes: usize| {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, vec![0u8; bytes]).unwrap();
            file
        };
        let later = SystemTime::now() + Duration::from_secs(60);
        let earlier = SystemTime::now() - Duration::from_secs(60);

        // Files that were being written.
        let (half, whole) = (write("data/a.json.12-0.tmp", 1), write("data/a.json", 1));
        remove_unfinished_files(&root.join("data"), earlier);
        assert!(half.exists(), "being written now");
        remove_unfinished_files(&root.join("data"), later);
        assert!(!half.exists() && whole.exists());

        // Thumbnails.
        let video = root.join("a.mp4");
        let used = write(
            &format!("thumbs/{}", crate::scanner::thumb_file_name(&video)),
            1,
        );
        let unused = write("thumbs/0123456789abcdef-w480.jpg", 1);
        remove_unused_thumbnails(&root.join("thumbs"), &[video], later);
        assert!(used.exists() && !unused.exists());

        // Accounts: only the caches, and only when they are large.
        let discarded = root.join(DISCARDED);
        let small = write("accounts/a/EBWebView/Default/Cache/f", 10);
        let large = write(
            "accounts/b/EBWebView/Default/Cache/f",
            ACCOUNT_CACHE_LIMIT as usize + 1,
        );
        let worker = write("accounts/b/EBWebView/Default/Service Worker/f", 1);
        let cookies = write("accounts/b/EBWebView/Default/Network/Cookies", 1);
        discard_account_caches(&root.join("accounts"), &discarded);
        assert!(small.exists() && cookies.exists());
        assert!(!large.exists() && !worker.exists());
        assert_eq!(entries(&discarded).count(), 2);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_database_gives_back_the_room_it_no_longer_uses() {
        let dir = std::env::temp_dir().join(format!("annntube-compact-{}", crate::utils::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.db");
        let conn = crate::db::init_db_at(&file).unwrap();
        let size = || std::fs::metadata(&file).unwrap().len() as i64;
        conn.execute(
            "INSERT INTO settings(key,value) VALUES('big', hex(zeroblob(?1)))",
            [DB_WASTE],
        )
        .unwrap();
        compact_db(&conn);
        assert!(size() > DB_WASTE, "what is in use stays");
        conn.execute("DELETE FROM settings", []).unwrap();
        compact_db(&conn);
        assert!(size() < DB_WASTE / 8);
        assert_eq!(std::fs::metadata(dir.join("t.db-wal")).unwrap().len(), 0);
        drop(conn);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
