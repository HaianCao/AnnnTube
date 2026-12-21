//! What each extension wrote with `annn.log` and the errors it ran into,
//! kept in memory (the last `KEPT` lines of each) for its page in the app,
//! so a user can see why a source fails and send it to its author.

use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

const KEPT: usize = 300;
const LINE_CHARS: usize = 2000;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct LogLine {
    /// Milliseconds since 1970.
    pub at: u64,
    /// "log" (written by the extension) or "error" (one it ran into).
    pub level: &'static str,
    pub text: String,
}

static LOGS: Mutex<Option<HashMap<String, VecDeque<LogLine>>>> = Mutex::new(None);

fn record(plugin_id: &str, level: &'static str, text: &str) {
    let text: String = text.trim().chars().take(LINE_CHARS).collect();
    if plugin_id.is_empty() || text.is_empty() {
        return;
    }
    eprintln!("[plugin:{plugin_id}] {text}");
    if let Ok(mut guard) = LOGS.lock() {
        let lines = guard
            .get_or_insert_with(HashMap::new)
            .entry(plugin_id.to_string())
            .or_default();
        if lines.len() >= KEPT {
            lines.pop_front();
        }
        lines.push_back(LogLine {
            at: crate::utils::now_ms() as u64,
            level,
            text,
        });
    }
}

/// A line the extension wrote.
pub fn log(plugin_id: &str, text: &str) {
    record(plugin_id, "log", text);
}

/// An error the extension ran into.
pub fn error(plugin_id: &str, text: &str) {
    record(plugin_id, "error", text);
}

/// An extension's lines, oldest first.
#[tauri::command]
pub fn plugin_logs(id: String) -> Vec<LogLine> {
    LOGS.lock()
        .ok()
        .and_then(|g| g.as_ref()?.get(&id).map(|l| l.iter().cloned().collect()))
        .unwrap_or_default()
}

#[tauri::command]
pub fn clear_plugin_logs(id: String) {
    if let Ok(mut g) = LOGS.lock() {
        if let Some(map) = g.as_mut() {
            map.remove(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_extension_keeps_its_last_lines() {
        let id = "logs-test";
        clear_plugin_logs(id.into());
        for i in 0..KEPT + 5 {
            log(id, &format!("line {i}"));
        }
        error(id, "  it broke  ");
        log(id, "   ");
        let lines = plugin_logs(id.into());
        assert_eq!(lines.len(), KEPT);
        assert_eq!(lines[0].text, "line 6");
        let last = lines.last().unwrap();
        assert_eq!((last.level, last.text.as_str()), ("error", "it broke"));
        assert!(plugin_logs("no-such-extension".into()).is_empty());
        clear_plugin_logs(id.into());
        assert!(plugin_logs(id.into()).is_empty());
    }
}
