//! Ranking one page of the feed. Every video found, by every source and
//! every way, is scored on one scale (`score`), then the page is filled
//! greedily: at each place the video that is best for it, that is good and
//! unlike those already placed (maximal marginal relevance, `select`).
//!
//! The score adds up, each part from 0 to 1 times its weight:
//! - interest: how well the video fits the user's topics and channels;
//! - origin: how it was found and how high it came there. A source's own
//!   recommendations and what is new from a channel the user follows come
//!   first; then videos like one the user really watched, then topic
//!   searches, explore topics last;
//! - learned: what the bandit draws for its arms (see `bandit`), from what
//!   the user opened of what the feed showed before;
//! - source: how much the user watches on its source, for what the video is
//!   about when that is one of their topics (see `source_taste`);
//! - freshness, and popularity a little, where the source tells them. What is
//!   new counts for more, but an old song that fits still comes before a new
//!   one that does not.

use super::source_taste::SourceTaste;
use super::titles::{topic_words, TitleKey};
use super::topics::{query_arm, Watched};
use super::*;
use std::collections::{HashMap, HashSet};

const W_INTEREST: f64 = 0.35;
const W_ORIGIN: f64 = 0.25;
const W_LEARNED: f64 = 0.25;
const W_SOURCE: f64 = 0.20;
const W_FRESH: f64 = 0.15;
const W_POPULAR: f64 = 0.05;
/// How well a video of what the user follows fits them at least: they said so.
const FOLLOWED_INTEREST: f64 = 0.6;
/// How much placing a video weighs its score against its likeness to the
/// videos already placed: 1 would be by score alone.
const MMR_LAMBDA: f64 = 0.7;
/// How much each video already placed about the same topic of the user's
/// (or found by the same query) counts against the next one: the second
/// pays this much, the third twice as much, so a page goes from topic to
/// topic, the heavier ones coming back more often, rather than filling up
/// with versions of one song.
const SAME_TOPIC_LIKENESS: f64 = 0.6;
/// At most this many videos of one channel a page.
const MAX_PER_CHANNEL: usize = 2;
/// At most this share of a page comes from one source while others have
/// videos for it: the most used source would otherwise take nearly all of
/// it, and the user would not find out what the others have.
const MAX_SOURCE_SHARE: f64 = 2.0 / 3.0;
/// About this share of a page goes to explore topics once the user has a
/// history of their own, so the feed does not close in on it.
pub(super) const EXPLORE_SHARE: f64 = 0.15;

/// What the history says, in the form ranking needs. Weights run to 1 for
/// the heaviest.
#[derive(Default)]
pub(super) struct Profile {
    topics: Vec<(Vec<String>, f64)>,
    topic_weight: HashMap<String, f64>,
    channels: HashMap<String, f64>,
    follow: HashMap<String, f64>,
    sources: SourceTaste,
}

/// Weights divided by the heaviest.
fn scaled<K: std::hash::Hash + Eq>(map: HashMap<K, f64>) -> HashMap<K, f64> {
    let top = map.values().copied().fold(0.0, f64::max);
    if top <= 0.0 {
        return HashMap::new();
    }
    map.into_iter()
        .filter(|(_, w)| *w > 0.0)
        .map(|(k, w)| (k, w / top))
        .collect()
}

impl Profile {
    /// From the user's topics (`history_topics`), what they watched, and the
    /// ids of the sources the feed asks.
    pub(super) fn new(topics: &[(String, f64)], watched: &[Watched], sources: &[String]) -> Self {
        let topic_weight = scaled(topics.iter().map(|(q, w)| (q.to_lowercase(), *w)).collect());
        let mut channels: HashMap<String, f64> = HashMap::new();
        let mut follow: HashMap<String, f64> = HashMap::new();
        for w in watched {
            if let Some(u) = &w.uploader {
                *channels.entry(u.to_lowercase()).or_default() += w.score;
            }
            *follow.entry(w.path.clone()).or_default() += w.score;
        }
        let topics: Vec<(Vec<String>, f64)> = topics
            .iter()
            .map(|(q, _)| {
                (
                    topic_words(q),
                    topic_weight.get(&q.to_lowercase()).copied().unwrap_or(0.0),
                )
            })
            .filter(|(words, w)| !words.is_empty() && *w > 0.0)
            .collect();
        let sources = SourceTaste::new(watched, topics.iter().map(|(t, _)| t.as_slice()), sources);
        Profile {
            topics,
            topic_weight,
            channels: scaled(channels),
            follow: scaled(follow),
            sources,
        }
    }

    /// How well a video fits: its words hold a whole topic, its channel is
    /// one the user watches; either one alone can make it fit well. With the
    /// heaviest topic it holds, if any.
    fn interest(&self, words: &HashSet<String>, uploader: Option<&str>) -> (f64, Option<usize>) {
        let best = self
            .topics
            .iter()
            .enumerate()
            .filter(|(_, (t, _))| t.iter().all(|w| words.contains(w)))
            .max_by(|a, b| a.1 .1.total_cmp(&b.1 .1));
        let topic = best.map_or(0.0, |(_, (_, w))| *w);
        let channel = uploader
            .and_then(|u| self.channels.get(&u.to_lowercase()))
            .copied()
            .unwrap_or(0.0);
        (
            1.0 - (1.0 - topic) * (1.0 - 0.8 * channel),
            best.map(|(i, _)| i),
        )
    }

    /// How much how a video was found speaks for it, from its place there
    /// (`rank`, 0 first).
    fn origin(&self, origin: Option<&RecOrigin>, rank: usize) -> f64 {
        let down = |k: f64| 1.0 / (1.0 + rank as f64 / k);
        match origin {
            Some(RecOrigin::Feed | RecOrigin::Followed) => down(12.0),
            Some(RecOrigin::Follow(url)) => {
                (0.5 + 0.5 * self.follow.get(url).copied().unwrap_or(0.0)) * down(4.0)
            }
            Some(RecOrigin::Topic(q)) => {
                (0.4 + 0.6
                    * self
                        .topic_weight
                        .get(&q.to_lowercase())
                        .copied()
                        .unwrap_or(0.0))
                    * down(8.0)
            }
            Some(RecOrigin::Explore(_)) => 0.35 * down(8.0),
            None => 0.5 * down(8.0),
        }
    }
}

/// A video scored for the page.
pub(super) struct Scored {
    pub(super) item: RemoteVideoItem,
    /// Its bandit arms (see `bandit`).
    pub(super) arms: Vec<String>,
    pub(super) score: f64,
    words: HashSet<String>,
    channel: Option<String>,
    query: Option<String>,
    /// The user's topic it is about, if any.
    topic: Option<usize>,
    title: TitleKey,
    explore: bool,
}

/// The arms a video belongs to: how its source found it, its channel, and
/// the query that found it.
pub(super) fn arms_of(item: &RemoteVideoItem) -> Vec<String> {
    let way = match &item.origin {
        Some(RecOrigin::Feed) => "feed",
        Some(RecOrigin::Followed) => "followed",
        Some(RecOrigin::Follow(_)) => "follow",
        Some(RecOrigin::Topic(_)) => "topic",
        Some(RecOrigin::Explore(_)) => "explore",
        None => "other",
    };
    let mut arms = vec![format!("src:{}:{way}", item.plugin_id)];
    if let Some(ch) = channel_of(item) {
        arms.push(format!("ch:{ch}"));
    }
    if let Some(RecOrigin::Topic(q) | RecOrigin::Explore(q)) = &item.origin {
        arms.push(query_arm(q));
    }
    arms
}

/// A channel within its source.
fn channel_of(item: &RemoteVideoItem) -> Option<String> {
    let name = item.uploader.as_deref()?.trim().to_lowercase();
    (!name.is_empty()).then(|| format!("{}:{name}", item.plugin_id))
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The day of an upload date (`YYYY`, `YYYY-MM`, `YYYY-MM-DD` or `YYYYMMDD`),
/// a part not given being the middle of its span.
fn upload_day(date: &str) -> Option<i64> {
    let digits: String = date.chars().filter(char::is_ascii_digit).collect();
    let num = |a: usize, b: usize| digits.get(a..b)?.parse::<i64>().ok();
    let y = num(0, 4)?;
    let m = num(4, 6).unwrap_or(7).clamp(1, 12);
    let d = num(6, 8)
        .unwrap_or(if digits.len() >= 6 { 15 } else { 1 })
        .clamp(1, 28);
    Some(days_from_civil(y, m, d))
}

/// How new a video is: 1 today, about 0.7 after two weeks, towards 0.2 for an
/// old one; 0.4, as after some months, when not known.
fn freshness(details: &details::MediaDetails, today: i64) -> f64 {
    match details.upload_date.as_deref().and_then(upload_day) {
        Some(day) => {
            let days = (today - day).max(0) as f64;
            let half_after = |n: f64| 0.5f64.powf(days / n);
            0.2 + 0.4 * half_after(10.0) + 0.4 * half_after(180.0)
        }
        None => 0.4,
    }
}

/// How widely a video was watched, on a log scale up to ten million views;
/// 0.5 when not known, so a source that does not tell is not held back.
fn popularity(details: &details::MediaDetails) -> f64 {
    match details.view_count {
        Some(v) => ((v as f64 + 1.0).log10() / 7.0).min(1.0),
        None => 0.5,
    }
}

/// Scores each video found, with its place in the list it came in, the best
/// first. `draw` is the page's bandit draw for an arm; `today` is in days
/// since 1970.
pub(super) fn score(
    found: Vec<(RemoteVideoItem, usize)>,
    profile: &Profile,
    draw: &mut dyn FnMut(&str) -> f64,
    today: i64,
) -> Vec<Scored> {
    let mut out: Vec<Scored> = found
        .into_iter()
        .map(|(item, rank)| {
            let mut words: HashSet<String> = topic_words(&item.title).into_iter().collect();
            if let Some(u) = &item.uploader {
                words.extend(topic_words(u));
            }
            let arms = arms_of(&item);
            let learned = arms.iter().map(|a| draw(a)).sum::<f64>() / arms.len() as f64;
            let (mut interest, topic) = profile.interest(&words, item.uploader.as_deref());
            if item.origin == Some(RecOrigin::Followed) {
                interest = interest.max(FOLLOWED_INTEREST);
            }
            let score = W_INTEREST * interest
                + W_ORIGIN * profile.origin(item.origin.as_ref(), rank)
                + W_LEARNED * learned
                + W_SOURCE * profile.sources.fit(&item.plugin_id, topic)
                + W_FRESH * freshness(&item.details, today)
                + W_POPULAR * popularity(&item.details);
            Scored {
                channel: channel_of(&item),
                query: match &item.origin {
                    Some(RecOrigin::Topic(q) | RecOrigin::Explore(q)) => Some(q.to_lowercase()),
                    _ => None,
                },
                explore: matches!(item.origin, Some(RecOrigin::Explore(_))),
                topic,
                title: TitleKey::new(&item.title),
                words,
                arms,
                score,
                item,
            }
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

/// Keeps the best scored of the videos that are one by their link.
pub(super) fn best_per_link(scored: Vec<Scored>, link: impl Fn(&str) -> String) -> Vec<Scored> {
    let mut seen = HashSet::new();
    scored
        .into_iter()
        .filter(|s| seen.insert(link(&s.item.webpage_url)))
        .collect()
}

/// How alike two videos are, 0 to 1: the words they share, more for the
/// same channel.
fn likeness(a: &Scored, b: &Scored) -> f64 {
    let shared = a.words.intersection(&b.words).count();
    let all = a.words.len() + b.words.len() - shared;
    let mut like = if all == 0 {
        0.0
    } else {
        shared as f64 / all as f64
    };
    if a.channel.is_some() && a.channel == b.channel {
        like = like.max(0.7);
    }
    like
}

/// What a video is about, for spreading a page over topics: the user's
/// topic it holds, else the query that found it.
fn group(s: &Scored) -> Option<String> {
    match (s.topic, &s.query) {
        (Some(t), _) => Some(format!("t{t}")),
        (None, Some(q)) => Some(format!("q:{q}")),
        _ => None,
    }
}

/// Fills a page of `n` from `pool` (best first), at each place the video
/// with the best `MMR_LAMBDA * score - (1 - MMR_LAMBDA) * likeness` to those
/// placed (its likeness to the nearest, or what those about its topic add up
/// to, see `SAME_TOPIC_LIKENESS`), at most `MAX_PER_CHANNEL` of a channel and
/// one of a video under any link, and `MAX_SOURCE_SHARE` from one source as
/// long as another has any left. `explore_share` of the places, spread along
/// the page, go to explore topics when the pool has both kinds.
pub(super) fn select(pool: Vec<Scored>, n: usize, explore_share: f64) -> Vec<Scored> {
    let explorers = pool.iter().filter(|s| s.explore).count();
    let quota = if explorers > 0 && explorers < pool.len() {
        ((n as f64 * explore_share).ceil() as usize).min(explorers)
    } else {
        0
    };
    let gap = n.checked_div(quota).map_or(usize::MAX, |g| g.max(1));
    let mut gone = vec![false; pool.len()];
    let mut like = vec![0.0f64; pool.len()];
    let mut per_channel: HashMap<&str, usize> = HashMap::new();
    let mut per_source: HashMap<&str, usize> = HashMap::new();
    let source_cap = (n as f64 * MAX_SOURCE_SHARE).ceil() as usize;
    let groups: Vec<Option<String>> = pool.iter().map(group).collect();
    let mut per_group: HashMap<&str, usize> = HashMap::new();
    let mut picked: Vec<usize> = Vec::with_capacity(n);
    let mut explore_left = quota;
    while picked.len() < n {
        let at = picked.len();
        let want_explore = explore_left > 0 && (at % gap == gap - 1 || n - at <= explore_left);
        let best = |only_explore: bool, share_out: bool| {
            (0..pool.len())
                .filter(|&i| !gone[i] && (!only_explore || pool[i].explore))
                .filter(|&i| {
                    let source = pool[i].item.plugin_id.as_str();
                    !share_out || per_source.get(source).copied().unwrap_or(0) < source_cap
                })
                .filter(|&i| {
                    pool[i]
                        .channel
                        .as_deref()
                        .is_none_or(|c| per_channel.get(c).copied().unwrap_or(0) < MAX_PER_CHANNEL)
                })
                .max_by(|&a, &b| {
                    let value = |i: usize| {
                        let crowd = groups[i]
                            .as_deref()
                            .and_then(|g| per_group.get(g))
                            .map_or(0.0, |&k| SAME_TOPIC_LIKENESS * k as f64);
                        MMR_LAMBDA * pool[i].score - (1.0 - MMR_LAMBDA) * like[i].max(crowd)
                    };
                    value(a).total_cmp(&value(b)).then(b.cmp(&a))
                })
        };
        let explorer = if want_explore {
            best(true, true).or_else(|| best(true, false))
        } else {
            None
        };
        let Some(i) = explorer
            .or_else(|| best(false, true))
            .or_else(|| best(false, false))
        else {
            break;
        };
        gone[i] = true;
        if pool[i].explore && explore_left > 0 {
            explore_left -= 1;
        }
        if let Some(c) = pool[i].channel.as_deref() {
            *per_channel.entry(c).or_default() += 1;
        }
        *per_source.entry(&pool[i].item.plugin_id).or_default() += 1;
        if let Some(g) = groups[i].as_deref() {
            *per_group.entry(g).or_default() += 1;
        }
        for j in 0..pool.len() {
            if gone[j] {
                continue;
            }
            if pool[j].title.same_video(&pool[i].title) {
                gone[j] = true;
            } else {
                like[j] = like[j].max(likeness(&pool[i], &pool[j]));
            }
        }
        picked.push(i);
    }
    let mut slots: Vec<Option<Scored>> = pool.into_iter().map(Some).collect();
    picked.into_iter().filter_map(|i| slots[i].take()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, title: &str, uploader: &str, origin: Option<RecOrigin>) -> RemoteVideoItem {
        RemoteVideoItem {
            id: id.into(),
            plugin_id: "yt".into(),
            plugin_name: "YT".into(),
            title: title.into(),
            webpage_url: format!("https://site.com/v/{id}"),
            thumbnail: None,
            duration: 300.0,
            uploader: Some(uploader.into()),
            media_kind: "video".into(),
            tags: vec![],
            score: 0.0,
            collection_kind: None,
            item_count: None,
            episode: None,
            origin,
            details: Default::default(),
        }
    }

    fn watched(title: &str, uploader: &str, score: f64) -> Watched {
        Watched {
            path: format!("https://site.com/v/{title}"),
            title: title.into(),
            uploader: Some(uploader.into()),
            source: Some("yt".into()),
            score,
        }
    }

    fn ids(list: &[Scored]) -> Vec<&str> {
        list.iter().map(|s| s.item.id.as_str()).collect()
    }

    #[test]
    fn what_fits_the_user_and_ranks_high_where_it_was_found_scores_higher() {
        let profile = Profile::new(
            &[("lofi hip hop".into(), 2.0), ("Oanh Tạ".into(), 1.0)],
            &[watched("Lofi Hip Hop Radio", "Lofi Girl", 1.0)],
            &[],
        );
        let topic = |q: &str| Some(RecOrigin::Topic(q.into()));
        let found = vec![
            (
                item(
                    "fit",
                    "Lofi Hip Hop Beats to Study",
                    "Someone",
                    topic("lofi hip hop"),
                ),
                3,
            ),
            (
                item("chan", "Rainy Night", "Lofi Girl", topic("lofi hip hop")),
                3,
            ),
            (
                item(
                    "off",
                    "Football Highlights",
                    "Sports",
                    topic("lofi hip hop"),
                ),
                3,
            ),
            (
                item(
                    "feed1",
                    "Football Highlights 2",
                    "Sports2",
                    Some(RecOrigin::Feed),
                ),
                0,
            ),
            (
                item(
                    "feed30",
                    "Football Highlights 3",
                    "Sports3",
                    Some(RecOrigin::Feed),
                ),
                30,
            ),
            (
                item(
                    "explore",
                    "Travel Vlog",
                    "Wander",
                    Some(RecOrigin::Explore("travel vlog".into())),
                ),
                3,
            ),
        ];
        let scored = score(found, &profile, &mut |_| 0.5, 20_000);
        let at = |id: &str| scored.iter().find(|s| s.item.id == id).unwrap().score;
        assert!(at("fit") > at("off") && at("chan") > at("off"));
        assert!(
            at("feed1") > at("feed30"),
            "a source's own first pick beats its 30th"
        );
        assert!(
            at("off") > at("explore"),
            "a topic search beats an explore topic"
        );
        assert_eq!(
            arms_of(&scored[0].item)[..2],
            ["src:yt:topic".to_string(), "ch:yt:someone".to_string()]
        );
    }

    #[test]
    fn new_videos_and_followed_ones_come_before_others_as_good() {
        let today = days_from_civil(2026, 12, 27);
        let dated = |id: &str, date: &str, origin: RecOrigin| {
            let mut it = item(id, id, id, Some(origin));
            it.details.upload_date = Some(date.into());
            (it, 0)
        };
        let topic = || RecOrigin::Topic("x".into());
        let found = vec![
            dated("old", "2019-01-01", topic()),
            dated("lastmonth", "2026-11-27", topic()),
            dated("today", "2026-12-27", topic()),
            dated("followed", "2026-12-26", RecOrigin::Followed),
        ];
        let profile = Profile::default();
        let scored = score(found, &profile, &mut |_| 0.5, today);
        assert_eq!(ids(&scored), ["followed", "today", "lastmonth", "old"]);
        // Fitting the user still counts for more than being new.
        const { assert!(W_FRESH < W_INTEREST / 2.0) };
    }

    #[test]
    fn what_users_opened_before_lifts_its_arms() {
        let profile = Profile::default();
        let found = vec![
            (item("a", "Song A", "Chan A", Some(RecOrigin::Feed)), 0),
            (item("b", "Song B", "Chan B", Some(RecOrigin::Feed)), 0),
        ];
        let scored = score(
            found,
            &profile,
            &mut |arm| if arm == "ch:yt:chan b" { 0.95 } else { 0.3 },
            0,
        );
        assert_eq!(ids(&scored), ["b", "a"]);
    }

    #[test]
    fn upload_dates_of_any_precision_are_read() {
        assert_eq!(upload_day("1970-01-01"), Some(0));
        assert_eq!(upload_day("20000301"), Some(days_from_civil(2000, 3, 1)));
        assert_eq!(upload_day("2024-02"), Some(days_from_civil(2024, 2, 15)));
        assert_eq!(upload_day("2024"), Some(days_from_civil(2024, 7, 1)));
        assert_eq!(upload_day("soon"), None);
        let today = days_from_civil(2026, 12, 19);
        let new = details::MediaDetails {
            upload_date: Some("2026-12-19".into()),
            ..Default::default()
        };
        assert!((freshness(&new, today) - 1.0).abs() < 1e-9);
        assert_eq!(freshness(&Default::default(), today), 0.4);
    }

    fn scored(id: &str, title: &str, uploader: &str, score: f64, explore: bool) -> Scored {
        let origin = Some(if explore {
            RecOrigin::Explore("x".into())
        } else {
            RecOrigin::Feed
        });
        let it = item(id, title, uploader, origin);
        let words = topic_words(title).into_iter().collect();
        Scored {
            arms: arms_of(&it),
            channel: channel_of(&it),
            query: explore.then(|| "x".to_string()),
            topic: None,
            title: TitleKey::new(title),
            explore,
            words,
            score,
            item: it,
        }
    }

    #[test]
    fn a_page_is_kept_varied() {
        let pool = vec![
            scored("a1", "Alpha One", "A", 0.90, false),
            scored("a2", "Alpha Two", "A", 0.89, false),
            scored("a3", "Alpha Three", "A", 0.88, false),
            scored("copy", "ALPHA ONE (Official)", "Reupload", 0.87, false),
            scored("b1", "Beta Song", "B", 0.80, false),
        ];
        let page = select(pool, 5, EXPLORE_SHARE);
        // A's second waits behind B, a third of A never comes, nor the copy.
        assert_eq!(ids(&page), ["a1", "b1", "a2"]);
    }

    #[test]
    fn a_page_goes_from_topic_to_topic() {
        let profile = Profile::new(
            &[("thời thế thế thời".into(), 3.0), ("red bull".into(), 1.0)],
            &[],
            &[],
        );
        let topic = |q: &str| Some(RecOrigin::Topic(q.into()));
        let mut found: Vec<(RemoteVideoItem, usize)> = (0..6)
            .map(|i| {
                (
                    item(
                        &format!("t{i}"),
                        &format!("Thời Thế Thế Thời Remix {i}"),
                        &format!("T{i}"),
                        topic("thời thế thế thời"),
                    ),
                    i,
                )
            })
            .collect();
        found.extend((0..3).map(|i| {
            (
                item(
                    &format!("r{i}"),
                    &format!("Red Bull Run {i}"),
                    &format!("R{i}"),
                    topic("red bull"),
                ),
                i,
            )
        }));
        let page = select(score(found, &profile, &mut |_| 0.5, 0), 6, EXPLORE_SHARE);
        let ids = ids(&page);
        let reds = ids.iter().filter(|i| i.starts_with('r')).count();
        assert!(reds >= 2, "{ids:?}");
        assert!(ids[0].starts_with('t'), "the heavier topic first: {ids:?}");
    }

    #[test]
    fn explore_topics_get_their_share_spread_along_the_page() {
        let mut pool: Vec<Scored> = (0..12)
            .map(|i| {
                scored(
                    &format!("v{i}"),
                    &format!("Song {i} word{i}"),
                    &format!("C{i}"),
                    0.9 - i as f64 * 0.01,
                    false,
                )
            })
            .collect();
        pool.extend((0..4).map(|i| {
            scored(
                &format!("x{i}"),
                &format!("Trip {i} place{i}"),
                &format!("X{i}"),
                0.2,
                true,
            )
        }));
        let page = select(pool, 10, EXPLORE_SHARE);
        let at: Vec<usize> = page
            .iter()
            .enumerate()
            .filter(|(_, s)| s.explore)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(at, [4, 9]);
        // Without a history every video is an explore one: no share to keep.
        let all: Vec<Scored> = (0..4)
            .map(|i| {
                scored(
                    &format!("x{i}"),
                    &format!("Trip {i} place{i}"),
                    &format!("X{i}"),
                    0.2,
                    true,
                )
            })
            .collect();
        assert_eq!(select(all, 3, EXPLORE_SHARE).len(), 3);
    }

    #[test]
    fn a_source_used_most_leads_but_leaves_room_for_the_others() {
        let from = |source: &str, i: usize| {
            let mut it = item(
                &format!("{source}{i}"),
                &format!("{source} word{i}"),
                "",
                None,
            );
            it.plugin_id = source.into();
            it.uploader = None;
            it.webpage_url = format!("https://{source}.test/{i}");
            (it, i)
        };
        let mut history = [watched("one thing", "", 6.0)];
        history[0].source = Some("much".into());
        let sources = ["much", "little"].map(String::from);
        let profile = Profile::new(&[], &history, &sources);
        let page = |found: Vec<(RemoteVideoItem, usize)>| -> Vec<String> {
            select(score(found, &profile, &mut |_| 0.5, 0), 9, 0.0)
                .into_iter()
                .map(|s| s.item.plugin_id)
                .collect()
        };
        let much = || (0..12).map(|i| from("much", i));
        let both = page(much().chain((0..12).map(|i| from("little", i))).collect());
        assert_eq!(both[0], "much");
        assert_eq!(both.iter().filter(|s| *s == "much").count(), 6, "{both:?}");
        assert_eq!(page(much().collect()).len(), 9, "alone it fills the page");
    }
}
