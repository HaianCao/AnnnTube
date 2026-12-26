//! Words to search for, which the sources offer while the user types.

use super::feed::enabled_sources;
use super::topics::watched_videos;
use super::*;
use std::collections::{HashMap, HashSet};

/// With no source chosen, only so many hear what the user types.
const MOST_ASKED: usize = 2;
const MOST_WORDS: usize = 8;
/// A longer text is not something being typed to search for.
const LONGEST_QUERY: usize = 100;

/// The tag of a source that is a good first one.
const STARTER_TAG: &str = "starter";

/// The sources of `ids` to ask: those the user watches most. Ones never
/// watched only when that is all of them; `ids` has the better ones first.
fn worth_asking(mut ids: Vec<String>, watched: &HashMap<String, f64>) -> Vec<String> {
    let score = |id: &String| watched.get(id).copied().unwrap_or(0.0);
    if ids.iter().any(|id| score(id) > 0.0) {
        ids.retain(|id| score(id) > 0.0);
    }
    ids.sort_by(|a, b| score(b).total_cmp(&score(a)));
    ids.truncate(MOST_ASKED);
    ids
}

/// What the sources gave, one of each in turn, tidied and without repeats.
fn in_turn(lists: Vec<Vec<String>>) -> Vec<String> {
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    let mut seen = HashSet::new();
    (0..longest)
        .flat_map(|i| lists.iter().filter_map(move |l| l.get(i)))
        .map(|w| w.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|w| !w.is_empty() && w.chars().count() <= LONGEST_QUERY)
        .filter(|w| !w.chars().any(char::is_control))
        .filter(|w| seen.insert(w.to_lowercase()))
        .take(MOST_WORDS)
        .collect()
}

/// What `source`, or the sources the user watches most, offer for `query`. A
/// source that fails offers nothing; its log says why.
#[tauri::command]
pub async fn search_suggestions(
    app: AppHandle,
    db: State<'_, DbState>,
    query: String,
    source: Option<String>,
) -> Result<Vec<String>, String> {
    let q = query.trim().to_string();
    if q.is_empty() || q.chars().count() > LONGEST_QUERY || q.contains("://") {
        return Ok(Vec::new());
    }
    let mut sources = enabled_sources(&app, &db, |c| c.suggest);
    let mut infos: Vec<PluginInfo> = sources.iter().map(|s| s.adapter.info()).collect();
    infos.sort_by_key(|i| !i.tags.iter().any(|t| t == STARTER_TAG));
    let ids: Vec<String> = infos.into_iter().map(|i| i.id).collect();
    let asked = match source {
        Some(id) => vec![id],
        None if ids.len() <= 1 => ids,
        None => {
            let conn = db.0.lock().map_err(|e| e.to_string())?;
            let mut watched = HashMap::new();
            for w in watched_videos(&conn, crate::utils::now_ms()) {
                if let Some(s) = w.source {
                    *watched.entry(s).or_default() += w.score;
                }
            }
            worth_asking(ids, &watched)
        }
    };
    sources.retain(|s| asked.contains(&s.adapter.info().id));
    if sources.is_empty() {
        return Ok(Vec::new());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let bin = ytdlp_path(&app);
        std::thread::scope(|s| {
            let running: Vec<_> = sources
                .iter()
                .map(|src| {
                    let ctx = PluginContext::new(&app, bin.clone(), src.cookies.clone());
                    let q = q.as_str();
                    s.spawn(move || src.adapter.suggest(&ctx, q, MOST_WORDS as u32))
                })
                .collect();
            in_turn(
                running
                    .into_iter()
                    .map(|h| h.join().ok().and_then(Result::ok).unwrap_or_default())
                    .collect(),
            )
        })
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn the_sources_watched_most_are_asked() {
        let watched: HashMap<String, f64> =
            [("b".to_string(), 1.0), ("c".into(), 5.0), ("d".into(), 2.0)].into();
        assert_eq!(
            worth_asking(words(&["a", "b", "c", "d"]), &watched),
            ["c", "d"]
        );
        // Not one never watched, beside one that is.
        assert_eq!(worth_asking(words(&["a", "b"]), &watched), ["b"]);
        assert_eq!(
            worth_asking(words(&["x", "y", "z"]), &watched),
            ["x", "y"],
            "someone new"
        );
    }

    #[test]
    fn what_sources_offer_is_mixed_and_tidied() {
        let long = "a".repeat(101);
        let got = in_turn(vec![
            words(&["Lofi  Chill", "", "lofi girl"]),
            words(&["lofi chill", "bad\u{7}one", &long, "lofi study"]),
        ]);
        assert_eq!(got, ["Lofi Chill", "lofi girl", "lofi study"]);
        assert!(in_turn(vec![]).is_empty());
    }
}
