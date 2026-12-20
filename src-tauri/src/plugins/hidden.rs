//! What recommendations leave out: the videos and channels the user said they
//! are not interested in, and the videos they watched or are watching.

use super::*;
use std::collections::HashSet;

/// A link as it is compared: no scheme, `www.` or last slash, lowercase.
pub(super) fn link_key(url: &str) -> String {
    url.trim()
        .to_lowercase()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.")
        .trim_end_matches('/')
        .to_string()
}

/// How links are compared. A source may give several links to one video (a
/// short link, a Shorts link, a link with a start time); its
/// `canonical_url_rules` turn them into one before `link_key`.
#[derive(Default, Clone)]
pub(super) struct LinkKeys(Vec<(regex::Regex, String)>);

impl LinkKeys {
    /// The rules of these sources; a rule that does not compile is skipped
    /// (extensions are checked when installed).
    pub(super) fn of(infos: &[PluginInfo]) -> Self {
        LinkKeys(
            infos
                .iter()
                .flat_map(|i| &i.canonical_url_rules)
                .filter_map(|r| Some((registry::compile_url_rule(&r.pattern)?, r.replace.clone())))
                .collect(),
        )
    }

    pub(super) fn key(&self, url: &str) -> String {
        let url = url.trim();
        let url = url.split('#').next().unwrap_or(url);
        for (pattern, to) in &self.0 {
            if pattern.is_match(url) {
                return link_key(&pattern.replace(url, to.as_str()));
            }
        }
        link_key(url)
    }
}

/// What to leave out of recommendations, read from the database.
#[derive(Default)]
pub(super) struct Hidden {
    /// Titles of the hidden videos, which weigh against their topics.
    pub(super) titles: Vec<String>,
    /// Lowercase names of the hidden channels, of any source.
    pub(super) channel_names: HashSet<String>,
    videos: HashSet<String>,
    /// (source, lowercase channel name)
    channels: HashSet<(String, String)>,
    /// Videos watched or being watched, and Shorts already seen.
    seen: HashSet<String>,
    keys: LinkKeys,
}

impl Hidden {
    pub(super) fn read(conn: &rusqlite::Connection, keys: LinkKeys) -> Self {
        let mut hidden = Hidden {
            keys,
            ..Hidden::default()
        };
        let rows: Vec<(String, String, String, String)> = conn
            .prepare("SELECT kind, source_id, value, label FROM rec_hidden")
            .and_then(|mut stmt| {
                stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                    .map(|rows| rows.flatten().collect())
            })
            .unwrap_or_default();
        for (kind, source, value, label) in rows {
            match kind.as_str() {
                "video" => {
                    hidden.videos.insert(hidden.keys.key(&value));
                    hidden.titles.push(label);
                }
                "channel" => {
                    hidden.channel_names.insert(value.clone());
                    hidden.channels.insert((source, value));
                }
                _ => {}
            }
        }
        // A position past the first seconds puts a video in Continue
        // Watching, or it was watched to the end. A Short counts once seen:
        // the Shorts player marks its watches. A history from before it did
        // has a Short as a watch with no position, which the player keeps
        // from the first second.
        let seen: Vec<String> = conn
            .prepare(
                "SELECT path FROM progress WHERE pos > 3 OR (dur > 0 AND pos >= dur * 0.9) \
                 UNION SELECT h.path FROM history h LEFT JOIN media_meta m ON m.uri = h.path \
                 WHERE h.short = 1 OR m.media_kind = 'short' \
                 OR NOT EXISTS (SELECT 1 FROM progress p WHERE p.path = h.path)",
            )
            .and_then(|mut stmt| {
                stmt.query_map([], |r| r.get::<_, String>(0))
                    .map(|rows| rows.flatten().collect())
            })
            .unwrap_or_default();
        hidden.seen = seen.iter().map(|p| hidden.keys.key(p)).collect();
        hidden
    }

    /// A link as compared here (see `LinkKeys`).
    pub(super) fn link(&self, url: &str) -> String {
        self.keys.key(url)
    }

    /// Whether a recommendation is left out.
    pub(super) fn leaves_out(&self, item: &RemoteVideoItem) -> bool {
        let key = self.keys.key(&item.webpage_url);
        self.videos.contains(&key)
            || self.seen.contains(&key)
            || item.uploader.as_ref().is_some_and(|u| {
                self.channels
                    .contains(&(item.plugin_id.clone(), u.trim().to_lowercase()))
            })
    }
}

#[derive(Serialize)]
pub struct HiddenRecommendation {
    /// "video" or "channel".
    pub kind: String,
    pub source_id: String,
    /// The video's link, or the channel's lowercase name.
    pub value: String,
    /// The video's title, or the channel's name as shown.
    pub label: String,
    pub created_at: i64,
}

/// Leaves a video (by its link) or a channel (by its name, within its
/// source) out of recommendations from now on.
#[tauri::command]
pub fn hide_recommendation(
    db: State<'_, DbState>,
    kind: String,
    source_id: String,
    value: String,
    label: String,
) -> Result<(), String> {
    let value = match kind.as_str() {
        "video" => value.trim().to_string(),
        "channel" => value.trim().to_lowercase(),
        _ => return Err(err!("rec.badHide")),
    };
    if value.is_empty() || value.len() > 2048 || source_id.len() > 128 {
        return Err(err!("rec.badHide"));
    }
    let label: String = label.trim().chars().take(300).collect();
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO rec_hidden(kind,source_id,value,label,created_at) \
         VALUES(?1,?2,?3,?4,?5)",
        rusqlite::params![kind, source_id, value, label, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    if kind == "video" {
        super::bandit::penalize_hidden(&conn, &value, now_ms());
    }
    Ok(())
}

#[tauri::command]
pub fn unhide_recommendation(
    db: State<'_, DbState>,
    kind: String,
    source_id: String,
    value: String,
) -> Result<(), String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM rec_hidden WHERE kind=?1 AND source_id=?2 AND value=?3",
        rusqlite::params![kind, source_id, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// What the user hid, the latest first.
#[tauri::command]
pub fn list_hidden_recommendations(
    db: State<'_, DbState>,
) -> Result<Vec<HiddenRecommendation>, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT kind, source_id, value, label, created_at FROM rec_hidden \
             ORDER BY created_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(HiddenRecommendation {
                kind: r.get(0)?,
                source_id: r.get(1)?,
                value: r.get(2)?,
                label: r.get(3)?,
                created_at: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_and_watched_videos_are_left_out() {
        let dir = std::env::temp_dir().join(format!("annntube_hidden_{}", now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let conn = crate::db::init_db_at(&dir.join("t.db")).unwrap();
        conn.execute_batch(
            "INSERT INTO rec_hidden VALUES('video','yt','https://www.site.com/v/1/','Bad video',1);
             INSERT INTO rec_hidden VALUES('channel','yt','spam channel','Spam Channel',1);
             INSERT INTO progress VALUES('https://site.com/v/2', 120, 600, 1);
             INSERT INTO progress VALUES('https://site.com/v/3', 1, 600, 1);
             INSERT INTO media_meta(uri,source_id,title,updated_at,media_kind) VALUES('https://site.com/s/4','yt','A short',1,'short');
             INSERT INTO history(path,watched_at) VALUES('https://site.com/s/4', 1);
             INSERT INTO history(path,watched_at) VALUES('https://site.com/shorts/6', 1);
             INSERT INTO history(path,watched_at) VALUES('https://site.com/v/3', 1);
             INSERT INTO progress VALUES('https://site.com/v/7', 1, 30, 1);
             INSERT INTO history(path,watched_at,short) VALUES('https://site.com/v/7', 1, 1);",
        )
        .unwrap();
        // The source's short links are its watch links.
        let keys = LinkKeys(vec![(
            registry::compile_url_rule(r"^https?://sho\.rt/(\w+)(?:\?.*)?$").unwrap(),
            "https://site.com/v/$1".into(),
        )]);
        let hidden = Hidden::read(&conn, keys);
        let item = |url: &str, uploader: &str, source: &str| RemoteVideoItem {
            id: url.into(),
            plugin_id: source.into(),
            plugin_name: source.into(),
            title: "t".into(),
            webpage_url: url.into(),
            thumbnail: None,
            duration: 60.0,
            uploader: Some(uploader.into()),
            media_kind: "video".into(),
            tags: vec![],
            score: 0.0,
            collection_kind: None,
            item_count: None,
            episode: None,
            origin: None,
            details: Default::default(),
        };
        let out = |url: &str, uploader: &str, source: &str| {
            hidden.leaves_out(&item(url, uploader, source))
        };
        assert!(out("http://site.com/v/1", "Someone", "yt"), "hidden video");
        assert!(
            out("https://site.com/v/9", " SPAM Channel ", "yt"),
            "hidden channel"
        );
        assert!(
            !out("https://site.com/v/9", "Spam Channel", "other"),
            "only in its source"
        );
        assert!(
            out("https://site.com/v/2", "Someone", "yt"),
            "being watched"
        );
        assert!(
            !out("https://site.com/v/3", "Someone", "yt"),
            "barely opened"
        );
        assert!(
            out("https://site.com/s/4", "Someone", "yt"),
            "a Short already seen"
        );
        assert!(
            out("https://site.com/shorts/6", "Someone", "yt"),
            "a Short seen before its details were kept"
        );
        assert!(
            out("https://sho.rt/7?t=3", "Someone", "yt"),
            "a Short marked as one, by another link"
        );
        assert!(
            out("https://site.com/v/2#t=5", "Someone", "yt"),
            "a link with a fragment"
        );
        assert!(!out("https://site.com/v/5", "Someone", "yt"));
        assert_eq!(hidden.titles, ["Bad video"]);
        assert!(hidden.channel_names.contains("spam channel"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
