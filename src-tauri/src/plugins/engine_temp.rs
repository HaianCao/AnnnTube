//! Where yt-dlp unpacks itself. It is one file that writes some 30 MB to the
//! temporary folder each time it starts and deletes them as it ends, so one
//! that is stopped, by a time limit or by the user, left them there for good.
//! Each run gets a folder of its own, which goes with it.

use crate::utils::silent_cmd;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use tauri::{AppHandle, Manager};

static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Sets the folder up, and deletes what is left there from a run of the app
/// that ended abruptly.
pub fn prepare_engine_temp(app: &AppHandle) {
    let Ok(dir) = app.path().app_local_data_dir() else {
        return;
    };
    let root = dir.join("engine-temp");
    // By name first, away from the runs starting now: there may be much of it.
    let old = root.join("old");
    let left: Vec<PathBuf> = std::fs::read_dir(&root)
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    if !left.is_empty() {
        let _ = std::fs::create_dir_all(&old);
        for (n, path) in left.iter().filter(|p| **p != old).enumerate() {
            let _ = std::fs::rename(path, old.join(format!("{}-{n}", crate::utils::now_ms())));
        }
        std::thread::spawn(move || {
            let _ = std::fs::remove_dir_all(old);
        });
    }
    let _ = ROOT.set(root);
}

/// The folder of one run of yt-dlp, deleted when dropped: keep it until the
/// process has ended.
pub(super) struct EngineTemp(Option<PathBuf>);

impl EngineTemp {
    fn new(root: Option<&Path>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = root.map(|r| r.join(format!("{}-{n}", std::process::id())));
        // Without one, yt-dlp uses the system's temporary folder as before.
        EngineTemp(dir.filter(|d| std::fs::create_dir_all(d).is_ok()))
    }

    fn apply(&self, cmd: &mut Command) {
        if let Some(dir) = &self.0 {
            for name in ["TMP", "TEMP", "TMPDIR"] {
                cmd.env(name, dir);
            }
        }
    }
}

impl Drop for EngineTemp {
    fn drop(&mut self) {
        let Some(dir) = self.0.take() else { return };
        if std::fs::remove_dir_all(&dir).is_ok() {
            return;
        }
        // Windows holds the files of a process just stopped a moment longer.
        std::thread::spawn(move || {
            for _ in 0..20 {
                std::thread::sleep(std::time::Duration::from_millis(250));
                if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                    return;
                }
            }
        });
    }
}

/// A command for the yt-dlp at `bin`, and the folder it unpacks itself to.
/// It writes UTF-8: in the console's code page, names and error messages would
/// lose the letters that page lacks, and a file named so could not be found.
pub(super) fn engine_cmd(bin: &Path) -> (Command, EngineTemp) {
    let mut cmd = silent_cmd(bin);
    let temp = EngineTemp::new(ROOT.get().map(PathBuf::as_path));
    temp.apply(&mut cmd);
    cmd.args(["--encoding", "utf-8"]);
    (cmd, temp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_run_has_a_folder_that_goes_with_it() {
        let root = std::env::temp_dir().join(format!("annntube_engine_{}", std::process::id()));
        let (a, b) = (EngineTemp::new(Some(&root)), EngineTemp::new(Some(&root)));
        let (dir_a, dir_b) = (a.0.clone().unwrap(), b.0.clone().unwrap());
        assert_ne!(dir_a, dir_b);
        let mut cmd = Command::new("x");
        a.apply(&mut cmd);
        let value = Some(dir_a.as_os_str());
        assert!(cmd.get_envs().any(|(k, v)| k == "TMP" && v == value));
        std::fs::write(dir_a.join("left"), "x").unwrap();
        drop(a);
        assert!(!dir_a.exists() && dir_b.exists());
        drop(b);
        let _ = std::fs::remove_dir_all(root);

        let mut cmd = Command::new("x");
        EngineTemp::new(None).apply(&mut cmd);
        assert_eq!(cmd.get_envs().count(), 0);
    }
}
