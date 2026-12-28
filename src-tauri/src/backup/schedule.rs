//! Backups that are made by themselves, into a folder the user chose: one a
//! day or a week while the app is used, of which the last few are kept.

use super::write_backup;
use crate::db::{setting, write_setting, DbState};
use crate::utils::now_ms;
use rusqlite::Connection;
use serde::Serialize;
use std::path::Path;
use std::time::Duration;
use tauri::{AppHandle, Manager, State};

const DIR_KEY: &str = "backup_dir";
const EVERY_KEY: &str = "backup_every";
const LAST_KEY: &str = "backup_last_at";
const ERROR_KEY: &str = "backup_error";
/// Tells this app's files from those of another computer in the same folder.
pub(crate) const ID_KEY: &str = "backup_id";

const KEPT: usize = 5;
const HOUR: i64 = 60 * 60 * 1000;
/// The app has other work when it starts.
const FIRST_LOOK: Duration = Duration::from_secs(60);
const LOOK_AGAIN: Duration = Duration::from_secs(60 * 60);

#[derive(Serialize, Default, Debug, PartialEq)]
pub struct BackupSchedule {
    /// Empty when none was chosen.
    pub dir: String,
    /// "day", "week", or "" for never.
    pub every: String,
    pub last_at: Option<i64>,
    /// Why the last one could not be made.
    pub error: Option<String>,
}

fn read(conn: &Connection) -> BackupSchedule {
    let text = |key| setting(conn, key).unwrap_or_default();
    BackupSchedule {
        dir: text(DIR_KEY),
        every: text(EVERY_KEY),
        last_at: text(LAST_KEY).parse().ok(),
        error: Some(text(ERROR_KEY)).filter(|e| !e.is_empty()),
    }
}

fn is_due(s: &BackupSchedule, now: i64) -> bool {
    let wait = match s.every.as_str() {
        "day" => 24 * HOUR,
        "week" => 7 * 24 * HOUR,
        _ => return false,
    };
    // One from the future: the clock was wrong then.
    !s.dir.is_empty() && s.last_at.is_none_or(|at| now - at >= wait || at > now)
}

/// This app's own id, and the time by the clock on the wall.
fn file_name(conn: &Connection) -> Result<(String, String), String> {
    let sql = |q: &str| -> Result<String, String> {
        conn.query_row(q, [], |r| r.get(0))
            .map_err(|e| e.to_string())
    };
    let id = match setting(conn, ID_KEY).filter(|id| !id.is_empty()) {
        Some(id) => id,
        None => {
            let id = sql("SELECT lower(hex(randomblob(3)))")?;
            write_setting(conn, ID_KEY, &id)?;
            id
        }
    };
    let prefix = format!("annntube-auto-{id}-");
    let time = sql("SELECT strftime('%Y%m%d-%H%M%S','now','localtime')")?;
    Ok((prefix, time))
}

/// Deletes all but the newest `KEPT` backups this app made in `dir`.
fn remove_old(dir: &Path, prefix: &str) {
    let is_ours = |name: &str| {
        name.strip_prefix(prefix)
            .and_then(|n| n.strip_suffix(".json"))
            .is_some_and(|t| {
                t.len() == 15
                    && t.char_indices()
                        .all(|(i, c)| if i == 8 { c == '-' } else { c.is_ascii_digit() })
            })
    };
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_ours(n))
        .collect();
    names.sort_unstable();
    for old in names.iter().rev().skip(KEPT) {
        let _ = std::fs::remove_file(dir.join(old));
    }
}

fn make(app: &AppHandle, db: &DbState, dir: &str) -> Result<(), String> {
    let dir = Path::new(dir);
    // Not made anew: a drive that is not there would leave it elsewhere.
    if !dir.is_dir() {
        return Err(err!("backup.noFolder", dir = dir.display()));
    }
    let (prefix, time) = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        file_name(&conn)?
    };
    write_backup(app, db, &dir.join(format!("{prefix}{time}.json")))?;
    remove_old(dir, &prefix);
    Ok(())
}

/// Makes one now and notes how it went.
fn make_and_note(app: &AppHandle, db: &DbState, dir: &str) -> Result<BackupSchedule, String> {
    let made = make(app, db, dir);
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    if made.is_ok() {
        write_setting(&conn, LAST_KEY, &now_ms().to_string())?;
    }
    write_setting(&conn, ERROR_KEY, &made.err().unwrap_or_default())?;
    Ok(read(&conn))
}

/// Makes backups as they come due, for as long as the app runs.
pub fn keep_backups(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FIRST_LOOK);
        loop {
            if let Some(db) = app.try_state::<DbState>() {
                let now = db.0.lock().map(|conn| read(&conn)).unwrap_or_default();
                if is_due(&now, now_ms()) {
                    if let Err(e) = make_and_note(&app, &db, &now.dir) {
                        eprintln!("[backup] {e}");
                    }
                }
            }
            std::thread::sleep(LOOK_AGAIN);
        }
    });
}

#[tauri::command]
pub fn backup_schedule(db: State<'_, DbState>) -> Result<BackupSchedule, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    Ok(read(&conn))
}

/// Chooses where and how often. The first is made at once, which shows that
/// the folder can be written to.
#[tauri::command(async)]
pub fn set_backup_schedule(
    app: AppHandle,
    db: State<'_, DbState>,
    dir: String,
    every: String,
) -> Result<BackupSchedule, String> {
    let on = matches!(every.as_str(), "day" | "week") && !dir.is_empty();
    let before = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let before = read(&conn);
        write_setting(&conn, DIR_KEY, &dir)?;
        write_setting(&conn, EVERY_KEY, if on { &every } else { "" })?;
        if !on {
            write_setting(&conn, ERROR_KEY, "")?;
            return Ok(read(&conn));
        }
        before
    };
    if before.dir == dir && before.error.is_none() && !before.every.is_empty() {
        return backup_schedule(db);
    }
    make_and_note(&app, &db, &dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_is_due_a_day_or_a_week_after_the_last() {
        let s = |every: &str, last_at| BackupSchedule {
            dir: "D:\\b".into(),
            every: every.into(),
            last_at,
            error: None,
        };
        let now = 100 * 24 * HOUR;
        assert!(is_due(&s("day", None), now));
        assert!(!is_due(&s("", None), now));
        assert!(!is_due(&s("day", Some(now - 23 * HOUR)), now));
        assert!(is_due(&s("day", Some(now - 24 * HOUR)), now));
        assert!(!is_due(&s("week", Some(now - 24 * HOUR)), now));
        assert!(is_due(&s("week", Some(now + HOUR)), now));
        let nowhere = BackupSchedule {
            dir: String::new(),
            ..s("day", None)
        };
        assert!(!is_due(&nowhere, now));
    }

    #[test]
    fn only_old_backups_of_this_app_are_deleted() {
        let dir = std::env::temp_dir().join(format!("annn-backups-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::db::init_db_at(Path::new(":memory:")).unwrap();
        let (prefix, time) = file_name(&conn).unwrap();
        assert_eq!(file_name(&conn).unwrap().0, prefix, "the id stays");
        assert_eq!(time.len(), 15);
        let others = [
            "annntube-auto-other1-20200101-000000.json".to_string(),
            "annntube-backup-2020-01-01.json".to_string(),
            format!("{prefix}mine.json"),
            format!("{prefix}20200101-000000.json.bak"),
        ];
        let made: Vec<String> = (1..=7)
            .map(|d| format!("{prefix}2026010{d}-120000.json"))
            .collect();
        for name in others.iter().chain(&made) {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        remove_old(&dir, &prefix);
        assert!(others.iter().all(|n| dir.join(n).exists()));
        let left: Vec<bool> = made.iter().map(|n| dir.join(n).exists()).collect();
        assert_eq!(left, [false, false, true, true, true, true, true]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
