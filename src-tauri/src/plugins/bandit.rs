//! What the feed learns from what it showed: a Thompson-sampling bandit.
//!
//! Every recommendation belongs to a few "arms": how its source found it (its
//! own recommendations, like a video the user watched, a topic, an explore
//! topic), its channel, and the query that found it. An arm keeps how many of
//! its videos were shown and how many of those the user then watched, one
//! opened and left counting for a fraction of one watched to the end, both
//! fading with a half-life so that a taste can change.
//!
//! For each page, every arm draws a likely open rate from its Beta posterior.
//! An arm with little behind it draws widely, so it gets tried; one shown
//! often and never opened draws low and makes way; one often opened draws
//! high. That is how the feed weighs exploring against what it knows, without
//! a fixed share for either.

use super::hidden::LinkKeys;
use std::collections::HashMap;

/// How long until what an arm learned counts half as much.
const HALF_LIFE_MS: f64 = 21.0 * 86_400_000.0;
/// What an arm is thought to be before anything is known: one video in ten
/// opened, as sure as ten showings.
pub(super) const PRIOR_RATE: f64 = 0.1;
const PRIOR_WEIGHT: f64 = 10.0;
/// Opening a video counts this much by itself, and watching it adds the more
/// of it is watched: a title that is opened and left at once says little.
const OPEN_REWARD: f64 = 0.2;
const WATCH_REWARD: f64 = 1.3;
/// How much more of a video must have been watched to count it again; the
/// place in it is saved every few seconds.
const WATCH_STEP: f64 = 0.1;
/// Opening a Short counts this much: the Shorts player moves on to the next
/// by itself and with a swipe, so watching one says less than a click.
const SHORT_REWARD: f64 = 0.3;
/// Hiding a video counts as this many showings not opened, for its arms.
const HIDE_PENALTY: f64 = 4.0;
/// A video shown again within this long is not counted again.
const SHOWN_AGAIN_MS: i64 = 6 * 3_600_000;
/// Showings not opened in this long are forgotten.
const SHOWN_KEEP_MS: i64 = 14 * 86_400_000;
/// Arms not shown or opened in this long are forgotten: by then they have
/// faded to almost nothing.
const ARM_KEEP_MS: i64 = 180 * 86_400_000;

/// How much an arm's counts are worth after `now - at`.
fn fade(now: i64, at: i64) -> f64 {
    0.5f64.powf((now - at).max(0) as f64 / HALF_LIFE_MS)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct ArmStat {
    pub(super) shown: f64,
    pub(super) won: f64,
}

/// Every arm with what it has learned, faded to now.
#[derive(Clone, Default)]
pub(super) struct Arms(HashMap<String, ArmStat>);

impl Arms {
    pub(super) fn read(conn: &rusqlite::Connection, now: i64) -> Self {
        let rows: Vec<(String, f64, f64, i64)> = conn
            .prepare("SELECT arm, shown, won, at FROM rec_arm")
            .and_then(|mut stmt| {
                stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                    .map(|rows| rows.flatten().collect())
            })
            .unwrap_or_default();
        Arms(
            rows.into_iter()
                .map(|(arm, shown, won, at)| {
                    let f = fade(now, at);
                    (
                        arm,
                        ArmStat {
                            shown: shown * f,
                            won: won * f,
                        },
                    )
                })
                .collect(),
        )
    }

    #[cfg(test)]
    pub(super) fn with(arms: &[(&str, f64, f64)]) -> Self {
        Arms(
            arms.iter()
                .map(|(a, shown, won)| {
                    (
                        a.to_string(),
                        ArmStat {
                            shown: *shown,
                            won: *won,
                        },
                    )
                })
                .collect(),
        )
    }

    fn get(&self, arm: &str) -> ArmStat {
        self.0.get(arm).copied().unwrap_or_default()
    }
}

/// One page's draws: each arm draws once a page, from a generator seeded by
/// the page, so a page asks and orders the same when loaded again.
pub(super) struct Draws<R: FnMut() -> f64> {
    arms: Arms,
    random: R,
    drawn: HashMap<String, f64>,
}

impl<R: FnMut() -> f64> Draws<R> {
    pub(super) fn new(arms: Arms, random: R) -> Self {
        Draws {
            arms,
            random,
            drawn: HashMap::new(),
        }
    }

    /// The arm's drawn open rate, as `rate / (rate + PRIOR_RATE)`: 0.5 for an
    /// arm that draws what nothing known would, towards 1 for a better one,
    /// towards 0 for a worse.
    pub(super) fn of(&mut self, arm: &str) -> f64 {
        if let Some(&d) = self.drawn.get(arm) {
            return d;
        }
        let ArmStat { shown, won } = self.arms.get(arm);
        let won = won.clamp(0.0, shown.max(won));
        let alpha = PRIOR_RATE * PRIOR_WEIGHT + won;
        let beta = (1.0 - PRIOR_RATE) * PRIOR_WEIGHT + (shown - won).max(0.0);
        let rate = sample_beta(alpha, beta, &mut self.random);
        let d = rate / (rate + PRIOR_RATE);
        self.drawn.insert(arm.to_string(), d);
        d
    }
}

/// A uniform draw in (0, 1), never 0.
fn open01(random: &mut impl FnMut() -> f64) -> f64 {
    random().clamp(f64::MIN_POSITIVE, 1.0 - f64::EPSILON)
}

/// A standard normal draw (Box–Muller).
fn sample_normal(random: &mut impl FnMut() -> f64) -> f64 {
    let (u, v) = (open01(random), open01(random));
    (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
}

/// A Gamma(shape, 1) draw (Marsaglia and Tsang; for a shape under 1, a draw
/// for shape + 1 scaled down).
fn sample_gamma(shape: f64, random: &mut impl FnMut() -> f64) -> f64 {
    if shape < 1.0 {
        return sample_gamma(shape + 1.0, random) * open01(random).powf(1.0 / shape);
    }
    let d = shape - 1.0 / 3.0;
    let c = 1.0 / (9.0 * d).sqrt();
    // Almost always the first or second round; bounded all the same.
    for _ in 0..64 {
        let x = sample_normal(random);
        let v = (1.0 + c * x).powi(3);
        if v <= 0.0 {
            continue;
        }
        let u = open01(random);
        if u.ln() < 0.5 * x * x + d - d * v + d * v.ln() {
            return d * v;
        }
    }
    d
}

/// A Beta(alpha, beta) draw.
fn sample_beta(alpha: f64, beta: f64, random: &mut impl FnMut() -> f64) -> f64 {
    let x = sample_gamma(alpha, random);
    let y = sample_gamma(beta, random);
    if x + y <= 0.0 {
        alpha / (alpha + beta)
    } else {
        x / (x + y)
    }
}

/// How links were compared when the feed was last made: the history keeps
/// the link a video was played at, which a source may write another way
/// than the link it was shown at.
static LINK_KEYS: std::sync::RwLock<Option<LinkKeys>> = std::sync::RwLock::new(None);

pub(super) fn remember_link_keys(keys: &LinkKeys) {
    if let Ok(mut k) = LINK_KEYS.write() {
        *k = Some(keys.clone());
    }
}

fn link(url: &str) -> String {
    match LINK_KEYS.read().ok().as_ref().and_then(|k| k.as_ref()) {
        Some(keys) => keys.key(url),
        None => super::hidden::link_key(url),
    }
}

/// Adds to an arm's counts, fading what it had first.
fn bump(conn: &rusqlite::Connection, arm: &str, shown: f64, won: f64, now: i64) {
    let had: Option<(f64, f64, i64)> = conn
        .query_row(
            "SELECT shown, won, at FROM rec_arm WHERE arm=?1",
            [arm],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();
    let (s0, w0) = had.map_or((0.0, 0.0), |(s, w, at)| {
        let f = fade(now, at);
        (s * f, w * f)
    });
    let _ = conn.execute(
        "INSERT OR REPLACE INTO rec_arm(arm,shown,won,at) VALUES(?1,?2,?3,?4)",
        rusqlite::params![arm, s0 + shown, (w0 + won).max(0.0), now],
    );
}

/// Counts a page of the feed as shown: each video (by its link) with its arms.
pub(super) fn record_shown(conn: &rusqlite::Connection, shown: &[(String, Vec<String>)], now: i64) {
    let Ok(tx) = conn.unchecked_transaction() else {
        return;
    };
    for (url, arms) in shown {
        let key = link(url);
        let lately: bool = tx
            .query_row(
                "SELECT at > ?2 FROM rec_shown WHERE link=?1",
                rusqlite::params![key, now - SHOWN_AGAIN_MS],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if lately {
            continue;
        }
        let _ = tx.execute(
            "INSERT OR REPLACE INTO rec_shown(link,arms,at,credited) VALUES(?1,?2,?3,NULL)",
            rusqlite::params![key, arms.join("\n"), now],
        );
        for arm in arms {
            bump(&tx, arm, 1.0, 0.0, now);
        }
    }
    let _ = tx.execute("DELETE FROM rec_shown WHERE at < ?1", [now - SHOWN_KEEP_MS]);
    let _ = tx.execute("DELETE FROM rec_arm WHERE at < ?1", [now - ARM_KEEP_MS]);
    let _ = tx.commit();
}

/// The arms a shown video belongs to, and what they were credited for it,
/// `None` when it was not opened.
fn shown_arms(conn: &rusqlite::Connection, key: &str) -> Option<(Vec<String>, Option<f64>)> {
    conn.query_row(
        "SELECT arms, credited FROM rec_shown WHERE link=?1",
        [key],
        |r| {
            let arms: String = r.get(0)?;
            Ok((arms.lines().map(str::to_string).collect(), r.get(1)?))
        },
    )
    .ok()
}

/// Brings what the arms of a shown video are credited for it up to `reward`.
fn credit(conn: &rusqlite::Connection, key: &str, reward: f64, now: i64) {
    let Some((arms, had)) = shown_arms(conn, key) else {
        return;
    };
    let more = reward - had.unwrap_or(0.0);
    if more <= 0.0 {
        return;
    }
    let _ = conn.execute(
        "UPDATE rec_shown SET credited=?2 WHERE link=?1",
        rusqlite::params![key, reward],
    );
    for arm in arms {
        bump(conn, &arm, 0.0, more, now);
    }
}

/// A video was opened: if the feed had shown it, its arms are credited, once.
/// `short`: played in the Shorts player.
pub fn credit_recommendation(conn: &rusqlite::Connection, path: &str, short: bool, now: i64) {
    let reward = if short { SHORT_REWARD } else { OPEN_REWARD };
    credit(conn, &link(path), reward, now);
}

/// `fraction` of a video has been watched: if it was opened from the feed,
/// its arms are credited for that too.
pub fn credit_watching(conn: &rusqlite::Connection, path: &str, fraction: f64, now: i64) {
    if !fraction.is_finite() || !path.contains("://") {
        return;
    }
    let key = link(path);
    let Some((_, Some(had))) = shown_arms(conn, &key) else {
        return;
    };
    // The credits at the end do not count as unwatched.
    let watched = (fraction.clamp(0.0, 1.0) / 0.95).min(1.0);
    let reward = OPEN_REWARD + WATCH_REWARD * watched;
    if reward - had >= WATCH_REWARD * WATCH_STEP || (watched >= 1.0 && reward > had) {
        credit(conn, &key, reward, now);
    }
}

/// A recommended video was hidden: its arms count it as shown several times
/// and never opened.
pub(super) fn penalize_hidden(conn: &rusqlite::Connection, url: &str, now: i64) {
    let key = link(url);
    let Some((arms, _)) = shown_arms(conn, &key) else {
        return;
    };
    let _ = conn.execute("DELETE FROM rec_shown WHERE link=?1", [&key]);
    for arm in arms {
        bump(conn, &arm, HIDE_PENALTY, 0.0, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beta_draws_have_the_right_mean() {
        let mut random = super::super::topics::page_random(3, 4);
        for (a, b) in [(1.0, 9.0), (0.5, 0.5), (30.0, 10.0)] {
            let n = 20_000;
            let mean: f64 = (0..n).map(|_| sample_beta(a, b, &mut random)).sum::<f64>() / n as f64;
            assert!((mean - a / (a + b)).abs() < 0.01, "Beta({a},{b}): {mean}");
        }
    }

    #[test]
    fn arms_that_get_opened_draw_higher_and_ignored_ones_lower() {
        let arms = Arms::with(&[("opened", 20.0, 8.0), ("ignored", 40.0, 0.0)]);
        let (mut opened, mut ignored, mut fresh) = (0.0, 0.0, 0.0);
        for page in 0..300 {
            let mut d = Draws::new(arms.clone(), super::super::topics::page_random(1, page));
            opened += d.of("opened");
            ignored += d.of("ignored");
            fresh += d.of("never shown");
            assert_eq!(d.of("opened"), d.of("opened"), "one draw a page");
        }
        let (opened, ignored, fresh) = (opened / 300.0, ignored / 300.0, fresh / 300.0);
        assert!(opened > 0.7 && ignored < 0.25, "{opened} {ignored}");
        assert!((fresh - 0.45).abs() < 0.1, "{fresh}");
    }

    #[test]
    fn what_was_shown_and_opened_is_learned_and_fades() {
        let dir = std::env::temp_dir().join(format!("annntube_bandit_{}", crate::utils::now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let conn = crate::db::init_db_at(&dir.join("t.db")).unwrap();
        let day = 86_400_000;
        let arms = |a: &str| vec![a.to_string(), "ch:yt:chan".to_string()];
        record_shown(
            &conn,
            &[
                ("https://site.com/v/1".into(), arms("src:yt:topic")),
                ("https://site.com/v/2".into(), arms("src:yt:feed")),
            ],
            10 * day,
        );
        // Shown again the same day: not counted twice.
        record_shown(
            &conn,
            &[("https://site.com/v/1".into(), arms("src:yt:topic"))],
            10 * day + 1,
        );
        credit_recommendation(&conn, "http://www.site.com/v/1/", false, 10 * day);
        credit_recommendation(&conn, "https://site.com/v/1", false, 10 * day);
        credit_watching(&conn, "https://site.com/v/2", 0.9, 10 * day);
        penalize_hidden(&conn, "https://site.com/v/2", 10 * day);
        let now = Arms::read(&conn, 10 * day);
        assert_eq!(
            now.get("src:yt:topic"),
            ArmStat {
                shown: 1.0,
                won: OPEN_REWARD
            },
            "credited once"
        );
        // Watching it counts as it goes on, up to its end, and no more after.
        let won = |at: i64| Arms::read(&conn, at).get("src:yt:topic").won;
        let watch = |f: f64| credit_watching(&conn, "https://site.com/v/1", f, 10 * day);
        watch(0.01);
        assert_eq!(won(10 * day), OPEN_REWARD, "too little to count");
        watch(0.475);
        assert!((won(10 * day) - OPEN_REWARD - WATCH_REWARD / 2.0).abs() < 1e-9);
        watch(0.2);
        watch(0.96);
        watch(1.0);
        watch(f64::NAN);
        let full = OPEN_REWARD + WATCH_REWARD;
        assert!((won(10 * day) - full).abs() < 1e-9);
        assert_eq!(now.get("src:yt:feed").shown, 1.0 + HIDE_PENALTY);
        assert_eq!(
            now.get("ch:yt:chan"),
            ArmStat {
                shown: 2.0 + HIDE_PENALTY,
                won: OPEN_REWARD
            }
        );
        let later = Arms::read(&conn, 31 * day);
        assert!(
            (later.get("src:yt:topic").won - full / 2.0).abs() < 1e-9,
            "half after the half-life"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
