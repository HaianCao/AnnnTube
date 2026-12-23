//! What the feed searches for: the user's own topics, and explore topics for someone new.

use super::titles::{lead_phrase, title_phrases, title_words, topic_words};
use super::*;

/// How many explore topics each language has; the feed goes round them.
pub(super) const EXPLORE_TOPIC_COUNT: usize = 16;

/// Broad topics that fill the feed beside the user's own, and the whole feed
/// for someone who has not watched anything yet.
pub(super) const EXPLORE_TOPICS_EN: [&str; EXPLORE_TOPIC_COUNT] = [
    "trending music",
    "gaming highlights",
    "tech review",
    "anime ost",
    "travel vlog",
    "cooking street food",
    "science documentary",
    "comedy clips",
    "football highlights",
    "cinema trailer",
    "live concert",
    "coding tutorial",
    "nature 4k",
    "acoustic cover",
    "podcast highlights",
    "design showcase",
];

/// The explore topics for a Vietnamese interface.
pub(super) const EXPLORE_TOPICS_VI: [&str; EXPLORE_TOPIC_COUNT] = [
    "nhạc trẻ mới nhất",
    "nhạc lofi chill",
    "review công nghệ",
    "game hay",
    "du lịch việt nam",
    "ẩm thực đường phố",
    "khám phá khoa học",
    "hài hước",
    "bóng đá highlights",
    "trailer phim chiếu rạp",
    "nhạc acoustic",
    "nấu ăn ngon",
    "phim hoạt hình",
    "học lập trình",
    "thiên nhiên 4k",
    "podcast",
];

/// The explore topic list made for a language, if there is one.
pub(super) fn topics_for_language(
    lang: &str,
) -> Option<&'static [&'static str; EXPLORE_TOPIC_COUNT]> {
    match lang {
        "vi" => Some(&EXPLORE_TOPICS_VI),
        "en" => Some(&EXPLORE_TOPICS_EN),
        _ => None,
    }
}

/// The main language of a country, for the countries a topic list is made for.
pub(super) fn region_language(region: &str) -> Option<&'static str> {
    match region {
        "VN" => Some("vi"),
        _ => None,
    }
}

/// The explore topics for the user: those of their language (English when
/// it has no list), and when they live where another language with a list is
/// spoken (an English interface in Vietnam), half from each, alternating.
pub(super) fn explore_topics(
    locale: &crate::platform::Locale,
) -> [&'static str; EXPLORE_TOPIC_COUNT] {
    let own = topics_for_language(&locale.lang).unwrap_or(&EXPLORE_TOPICS_EN);
    let local = region_language(&locale.region)
        .and_then(topics_for_language)
        .filter(|local| *local != own);
    match local {
        None => *own,
        Some(local) => std::array::from_fn(|i| if i % 2 == 0 { own[i / 2] } else { local[i / 2] }),
    }
}

/// Small deterministic shuffle (xorshift), so a seed always gives the same order.
pub(super) fn seeded_shuffle<T>(items: &mut [T], seed: u32) {
    let mut x = u64::from(seed).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for i in (1..items.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        items.swap(i, (x % (i as u64 + 1)) as usize);
    }
}

/// How far the interface moves `offset` for each page of the feed it loads.
pub(super) const RECS_PAGE_STEP: u32 = 6;

/// Mixed into a feed's seed for the bandit's draws (see `bandit::Draws`).
pub(super) const DRAW_SEED: u32 = 0xB4D1;

/// The bandit arm of a query (see `bandit`).
pub(super) fn query_arm(query: &str) -> String {
    format!("q:{}", query.trim().to_lowercase())
}

/// The queries for one page of the feed (see `pick_page_queries`), read from
/// the database.
pub(super) fn build_seed_queries(db: &DbState, page: u32, seed: u32) -> Vec<RecQuery> {
    let now = now_ms();
    let (watched, hidden, arms) =
        db.0.lock()
            .ok()
            .map(|conn| {
                (
                    watched_videos(&conn, now),
                    hidden::Hidden::read(&conn, hidden::LinkKeys::default()),
                    bandit::Arms::read(&conn, now),
                )
            })
            .unwrap_or_default();
    let random = page_random(seed ^ DRAW_SEED, seeded_page(page, seed) as usize);
    let mut draws = bandit::Draws::new(arms, random);
    pick_page_queries(
        &history_topics(&watched, &hidden),
        &explore_topics(&current_locale()),
        page,
        seed,
        &mut |arm| draws.of(arm),
    )
}

/// The videos to ask a source for more like (`SourcePlugin::related`): those
/// the user really watched lately, the most telling first, at most 8.
pub(super) fn videos_to_follow(watched: &[Watched]) -> Vec<&Watched> {
    let mut follow: Vec<&Watched> = watched
        .iter()
        .filter(|w| w.score >= FOLLOW_SCORE && w.path.contains("://"))
        .collect();
    follow.sort_by(|a, b| b.score.total_cmp(&a.score));
    follow.truncate(8);
    follow
}

/// What a watch must count for to be followed: about a third of a video
/// watched this week, or one watched to the end a week ago.
const FOLLOW_SCORE: f64 = 0.3;

/// A video the user watched, or a file new in their library, with how much
/// it says about what they like.
pub(super) struct Watched {
    /// The link or file it was watched at.
    pub(super) path: String,
    pub(super) title: String,
    pub(super) uploader: Option<String>,
    /// The id of the source it was watched on, when known.
    pub(super) source: Option<String>,
    pub(super) score: f64,
}

const WEEK_MS: f64 = 7.0 * 86_400_000.0;

/// After how many other videos watched since, the lasting half of a watch
/// counts half (see `watch_score`).
const LASTING_HALF_LIFE_VIDEOS: f64 = 40.0;

/// How much a watch says about what the user likes:
/// - how much of it they watched: one closed at once counts for little, one
///   watched to the end for the most; when that is not known (Shorts keep no
///   position), half;
/// - how long ago, on two clocks. Half of it is the mood of the moment and
///   fades by the calendar, half as much each week. The other half is a
///   lasting taste and fades only as other videos are watched (`later`), half
///   as much after 40. So a break from the app forgets nothing, while a new
///   taste still takes over from an old one;
/// - how often: a video watched again counts more, less so each time.
pub(super) fn watch_score(fraction: Option<f64>, age_ms: i64, plays: i64, later: usize) -> f64 {
    let watched = fraction.map_or(0.5, |f| if f >= 0.9 { 1.0 } else { f.clamp(0.05, 1.0) });
    let recent = 0.5f64.powf(age_ms.max(0) as f64 / WEEK_MS);
    let lasting = 0.5f64.powf(later as f64 / LASTING_HALF_LIFE_VIDEOS);
    watched * (0.5 * recent + 0.5 * lasting).max(1e-6) * (1.0 + (plays.max(1) as f64).ln())
}

/// Files in the library not watched yet count as this much of a watch on the
/// day they were added.
const NEW_FILE_SCORE: f64 = 0.25;

/// The last 200 videos watched and the 60 newest files of the library, each
/// with its `watch_score`.
pub(super) fn watched_videos(conn: &rusqlite::Connection, now: i64) -> Vec<Watched> {
    type Row = (
        String,
        i64,
        i64,
        Option<f64>,
        Option<f64>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let rows: Vec<Row> = conn
        .prepare(
            // A history from before it kept one row a video may hold a video
            // several times: each row is a watch.
            "SELECT h.path, MAX(h.watched_at) AS at, SUM(h.plays), p.pos, p.dur, m.title, m.details, \
             m.source_id \
             FROM history h LEFT JOIN progress p ON p.path = h.path \
             LEFT JOIN media_meta m ON m.uri = h.path \
             GROUP BY h.path ORDER BY at DESC, MAX(h.id) DESC LIMIT 200",
        )
        .and_then(|mut stmt| {
            stmt.query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })
            .map(|rows| rows.flatten().collect())
        })
        .unwrap_or_default();
    for (later, (path, at, plays, pos, dur, title, details, source)) in rows.into_iter().enumerate()
    {
        let Some(title) = title.or_else(|| local_video_title(&path)) else {
            continue;
        };
        let fraction = match (pos, dur) {
            (Some(p), Some(d)) if d > 0.0 => Some(p / d),
            _ => None,
        };
        let uploader = details
            .and_then(|d| serde_json::from_str::<serde_json::Value>(&d).ok())
            .and_then(|v| v.get("uploader")?.as_str().map(|u| u.trim().to_string()))
            .filter(|u| !u.is_empty());
        seen.insert(path.clone());
        out.push(Watched {
            path,
            title,
            uploader,
            source,
            score: watch_score(fraction, now - at, plays, later),
        });
    }
    let files: Vec<(String, i64)> = conn
        .prepare("SELECT path, modified FROM probe_cache ORDER BY modified DESC LIMIT 60")
        .and_then(|mut stmt| {
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map(|rows| rows.flatten().collect())
        })
        .unwrap_or_default();
    for (path, modified) in files {
        if seen.contains(&path) {
            continue;
        }
        if let Some(title) = local_video_title(&path) {
            out.push(Watched {
                path,
                title,
                uploader: None,
                source: None,
                score: NEW_FILE_SCORE
                    * 0.5f64
                        .powf((now - modified).max(0) as f64 / WEEK_MS)
                        .max(1e-6),
            });
        }
    }
    out
}

/// Words in file names that say nothing about what a video is about.
pub(super) const FILE_NAME_NOISE: &[&str] = &[
    "vid",
    "video",
    "img",
    "mov",
    "clip",
    "screen",
    "recording",
    "record",
    "capture",
    "untitled",
    "new",
    "copy",
    "final",
    "edit",
    "export",
    "output",
    "download",
    "hd",
    "fhd",
    "uhd",
    "4k",
    "8k",
    "1080p",
    "720p",
    "480p",
    "360p",
    "2160p",
    "x264",
    "x265",
    "h264",
    "h265",
    "hevc",
    "av1",
    "web",
    "dl",
    "webrip",
    "bluray",
];

/// A topic-worthy title from a video file's name, e.g. `Son Tung MTP - Lac
/// Troi (Official MV).mp4` gives `Son Tung MTP Lac Troi Official MV`. Names
/// with fewer than two meaningful words (`VID_20240101_1234.mp4`) give none.
pub(super) fn local_video_title(path: &str) -> Option<String> {
    // Either separator: the library may hold paths from Windows or not.
    let name = path.rsplit(['/', '\\']).next()?;
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let words: Vec<&str> = stem
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            w.chars().count() >= 2
                && w.chars().any(char::is_alphabetic)
                && !FILE_NAME_NOISE.contains(&w.to_lowercase().as_str())
        })
        .collect();
    (words.len() >= 2).then(|| words.join(" "))
}

/// Each video the user said they do not want weighs this much against the
/// topics its title shares, about a recent video watched to the end.
const HIDDEN_WEIGHT: f64 = 1.0;

/// The user's topics, the heaviest first, with their weight:
/// - phrases that several videos they watched share, the longest shared
///   phrase rather than its pieces;
/// - channels they watched several videos of;
/// - for a video alone, the first words of its title, at half its weight.
///
/// A video counts once however many times it is in the history. Single words
/// are no topic: in Vietnamese a word is one syllable and says little alone.
/// The titles of hidden videos weigh against the phrases they share, and a
/// hidden channel is never a topic. Topics do not share words, so one
/// interest does not take every place.
pub(super) fn history_topics(watched: &[Watched], hidden: &hidden::Hidden) -> Vec<(String, f64)> {
    use std::collections::{HashMap, HashSet};
    #[derive(Default)]
    struct Tally {
        weight: f64,
        videos: usize,
    }
    // The same title twice (watched again, or kept twice) is one video.
    let mut videos: Vec<(String, f64, Option<String>)> = Vec::new();
    let mut by_title: HashMap<String, usize> = HashMap::new();
    for v in watched {
        let key = title_words(&v.title).join(" ");
        if key.is_empty() {
            continue;
        }
        match by_title.get(&key) {
            Some(&at) => videos[at].1 += v.score,
            None => {
                by_title.insert(key, videos.len());
                videos.push((v.title.clone(), v.score, v.uploader.clone()));
            }
        }
    }

    let mut phrases: HashMap<String, Tally> = HashMap::new();
    let mut channels: HashMap<String, (String, Tally)> = HashMap::new();
    for (title, score, uploader) in &videos {
        for key in title_phrases(title) {
            let t = phrases.entry(key).or_default();
            t.weight += score;
            t.videos += 1;
        }
        if let Some(name) = uploader {
            let entry = channels
                .entry(name.to_lowercase())
                .or_insert_with(|| (name.clone(), Tally::default()));
            entry.1.weight += score;
            entry.1.videos += 1;
        }
    }
    let mut hidden_words: HashSet<String> = HashSet::new();
    for title in &hidden.titles {
        for key in title_phrases(title) {
            if let Some(t) = phrases.get_mut(&key) {
                t.weight -= HIDDEN_WEIGHT;
            }
        }
        hidden_words.extend(topic_words(title));
    }

    // (query, weight, its words, whether it is a channel)
    let mut found: Vec<(String, f64, Vec<String>, bool)> = Vec::new();
    for (key, t) in &phrases {
        if t.videos < 2 {
            continue;
        }
        let words = topic_words(key);
        // A longer shared phrase says more, and keeps its pieces out.
        let factor = 1.0 + 0.1 * (words.len().saturating_sub(2)) as f64;
        found.push((key.clone(), t.weight * factor, words, false));
    }
    for (key, (name, t)) in &channels {
        if t.videos >= 2 && !hidden.channel_names.contains(key) {
            found.push((name.clone(), t.weight * 0.8, topic_words(name), true));
        }
    }
    for (title, score, _) in &videos {
        let Some(lead) = lead_phrase(title) else {
            continue;
        };
        let words = topic_words(&lead);
        let against = if words.iter().any(|w| hidden_words.contains(w)) {
            HIDDEN_WEIGHT
        } else {
            0.0
        };
        found.push((lead, score * 0.5 - against, words, false));
    }
    found.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut topics: Vec<(String, f64)> = Vec::new();
    let mut used_words: HashSet<String> = HashSet::new();
    for (query, weight, words, channel) in found {
        if weight <= 0.0 || topics.len() >= 10 {
            break;
        }
        // A phrase may not share a word with a topic taken. A channel may,
        // unless its name says nothing new ("Nguyễn Vĩ Official" beside
        // "nguyễn vĩ"), and it takes up no words.
        let taken = if channel {
            !words.is_empty() && words.iter().all(|w| used_words.contains(w))
        } else {
            words.iter().any(|w| used_words.contains(w))
        };
        if taken
            || topics
                .iter()
                .any(|(q, _)| q.to_lowercase() == query.to_lowercase())
        {
            continue;
        }
        if !channel {
            used_words.extend(words);
        }
        topics.push((query, weight));
    }
    topics
}

/// Topics to find playlists by, taken from what a source itself recommends to
/// the user: three of what the titles and channels share, the heavier and the
/// higher in its feed more often. Each seed draws its own.
pub(super) fn feed_topics(
    feed: &[RemoteVideoItem],
    hidden: &hidden::Hidden,
    seed: u32,
) -> Vec<String> {
    let as_watched: Vec<Watched> = feed
        .iter()
        .enumerate()
        .map(|(i, it)| Watched {
            path: it.webpage_url.clone(),
            title: it.title.clone(),
            uploader: it.uploader.clone(),
            source: None,
            score: 1.0 / (1.0 + i as f64 * 0.1),
        })
        .collect();
    let mut random = page_random(seed ^ DRAW_SEED, 0);
    let mut drawn: Vec<(String, f64)> = history_topics(&as_watched, hidden)
        .into_iter()
        .map(|(topic, weight)| (topic, weight.sqrt() * random()))
        .collect();
    drawn.sort_by(|a, b| b.1.total_cmp(&a.1));
    drawn.into_iter().take(3).map(|(topic, _)| topic).collect()
}

/// A small fixed-seed generator for picking topics, so a page of the feed
/// asks the same queries each time it is loaded.
pub(super) fn page_random(seed: u32, page_idx: usize) -> impl FnMut() -> f64 {
    let mut x = (u64::from(seed) << 32 | page_idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A page of the feed counted from a place of the seed's own, so that feeds do
/// not all start with the same topics.
pub(super) fn seeded_page(page: u32, seed: u32) -> u32 {
    page + seed % 997
}

/// Picks one page's queries, `page` counted from the feed's start: up to two of the user's topics and one explore
/// topic, which keeps the feed from closing in on what they already watch.
///
/// The user's topics are drawn by Thompson sampling: each weighs the square
/// root of its weight (the heavier come up more often, the lighter still
/// do) times what its arm draws (`draw`, see `bandit::Draws`). A topic
/// whose videos are opened comes up more; one shown again and again and
/// never opened makes way. Each page and seed draws its own. With no history
/// every query is an explore topic, from an order that each seed (each
/// Refresh) shuffles anew, and scrolling goes through all of them.
pub(super) fn pick_page_queries(
    history: &[(String, f64)],
    topics: &[&str; EXPLORE_TOPIC_COUNT],
    page: u32,
    seed: u32,
    draw: &mut dyn FnMut(&str) -> f64,
) -> Vec<RecQuery> {
    // How deep into a topic's results to go comes from `page` alone: a source
    // reads all the results before those too, which takes long further down.
    let page_idx = seeded_page(page, seed) as usize;
    let page = page as usize;
    let explore = |text: &str, offset: u32| RecQuery {
        text: text.to_string(),
        offset,
        explore: true,
    };
    if history.is_empty() {
        let mut order: Vec<&str> = topics.to_vec();
        seeded_shuffle(&mut order, seed);
        // 3 and 16 share no factor, so these steps reach every topic; a
        // topic come round again goes on to its next page.
        return (0..3)
            .map(|i| {
                let k = page * 3 + i;
                explore(
                    order[k % order.len()],
                    (k / order.len()) as u32 * RECS_PAGE_STEP,
                )
            })
            .collect();
    }
    let mut drawn: Vec<(&str, f64)> = history
        .iter()
        .map(|(q, w)| (q.as_str(), w.max(0.0).sqrt() * draw(&query_arm(q))))
        .collect();
    drawn.sort_by(|a, b| b.1.total_cmp(&a.1));
    let user_offset = (page_idx % 4) as u32 * RECS_PAGE_STEP;
    let mut out: Vec<RecQuery> = drawn
        .into_iter()
        .take(2)
        .map(|(q, _)| RecQuery {
            text: q.to_string(),
            offset: user_offset,
            explore: false,
        })
        .collect();
    // Every other page takes the explore topic most opened of late, or one
    // hardly tried; the pages between go through them all in turn, so that
    // none is given up for good.
    let by_turn = topics[page_idx / 2 % topics.len()];
    let topic = if page_idx.is_multiple_of(2) {
        by_turn
    } else {
        topics
            .iter()
            .map(|t| (*t, draw(&query_arm(t))))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(by_turn, |(t, _)| t)
    };
    out.push(explore(
        topic,
        (page / topics.len()) as u32 * RECS_PAGE_STEP,
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One page's queries with arms that know `arms`: the user's own, and
    /// the explore topics.
    fn picks_with(
        history: &[(String, f64)],
        topics: &[&str; EXPLORE_TOPIC_COUNT],
        page: u32,
        seed: u32,
        arms: &bandit::Arms,
    ) -> (Vec<String>, Vec<String>) {
        let mut draws =
            bandit::Draws::new(arms.clone(), page_random(seed ^ DRAW_SEED, page as usize));
        let qs = pick_page_queries(history, topics, page, seed, &mut |a| draws.of(a));
        let (explore, own): (Vec<_>, Vec<_>) = qs.into_iter().partition(|q| q.explore);
        (
            own.into_iter().map(|q| q.text).collect(),
            explore.into_iter().map(|q| q.text).collect(),
        )
    }

    fn picks(
        history: &[(String, f64)],
        topics: &[&str; EXPLORE_TOPIC_COUNT],
        page: u32,
        seed: u32,
    ) -> (Vec<String>, Vec<String>) {
        picks_with(history, topics, page, seed, &bandit::Arms::default())
    }

    #[test]
    fn a_new_user_gets_explore_topics_in_their_language() {
        let at = |lang: &str, region: &str| {
            explore_topics(&crate::platform::Locale {
                lang: lang.into(),
                region: region.into(),
            })
        };
        assert_eq!(at("vi", "VN"), EXPLORE_TOPICS_VI);
        assert_eq!(at("en", "US"), EXPLORE_TOPICS_EN);
        assert_eq!(at("ja", "JP"), EXPLORE_TOPICS_EN);
        // An English interface in Vietnam: both, alternating, none twice.
        let mixed = at("en", "VN");
        assert_eq!(
            &mixed[..4],
            &[
                EXPLORE_TOPICS_EN[0],
                EXPLORE_TOPICS_VI[0],
                EXPLORE_TOPICS_EN[1],
                EXPLORE_TOPICS_VI[1]
            ]
        );
        assert_eq!(
            mixed.iter().collect::<std::collections::HashSet<_>>().len(),
            EXPLORE_TOPIC_COUNT
        );
        let topics = &at("vi", "VN");

        // No history: every page still has three different queries, all
        // explore topics.
        let (own, explore) = picks(&[], topics, 0, 42);
        assert!(own.is_empty());
        assert_eq!(explore.len(), 3);
        assert!(explore[0] != explore[1] && explore[1] != explore[2] && explore[0] != explore[2]);

        // Scrolling goes through every topic before one comes back, and then
        // goes on to its next page of results.
        let mut seen = std::collections::HashSet::new();
        for page in 0..6 {
            let qs = pick_page_queries(&[], topics, page, 42, &mut |_| 0.5);
            for q in qs {
                let again = !seen.insert(q.text.clone());
                assert_eq!(q.offset, if again { RECS_PAGE_STEP } else { 0 }, "{q:?}");
            }
        }
        assert_eq!(seen.len(), EXPLORE_TOPIC_COUNT);

        // No feed starts deep in the results, whatever its seed.
        let history = [("own topic".to_string(), 1.0)];
        for seed in [0, 42, 996, 996_996_996] {
            for own in [&[][..], &history[..]] {
                for q in pick_page_queries(own, topics, 0, seed, &mut |_| 0.5) {
                    let deepest = if q.explore { 0 } else { 3 * RECS_PAGE_STEP };
                    assert!(q.offset <= deepest, "seed {seed}: {q:?}");
                }
            }
        }

        // Another seed (Refresh) starts from other topics.
        assert_ne!(picks(&[], topics, 0, 42), picks(&[], topics, 0, 43));
    }

    #[test]
    fn a_feed_of_the_source_gives_topics() {
        let item = |title: &str, uploader: &str| RemoteVideoItem {
            title: title.into(),
            uploader: Some(uploader.into()),
            webpage_url: format!("https://a.test/{title}"),
            ..Default::default()
        };
        let feed = [
            item("Rust async explained", "Code Hour"),
            item("Rust async in depth", "Another"),
            item("Baking sourdough bread", "Kitchen"),
            item("Alpine climbing diary", "Peaks"),
            item("Vintage synth repair", "Volt"),
        ];
        let none = hidden::Hidden::default();
        let mut all = std::collections::HashSet::new();
        for seed in 0..20 {
            let topics = feed_topics(&feed, &none, seed);
            assert_eq!(topics.len(), 3);
            assert_eq!(topics, feed_topics(&feed, &none, seed), "same seed");
            for t in &topics {
                let first = t.split(' ').next().unwrap().to_lowercase();
                assert!(
                    feed.iter().any(|f| f.title.to_lowercase().contains(&first)),
                    "{t} is not from the feed"
                );
            }
            all.extend(topics);
        }
        assert!(all.len() > 3, "another seed draws others");
        assert!(feed_topics(&[], &none, 1).is_empty());
    }

    #[test]
    fn library_file_names_become_topics() {
        assert_eq!(
            local_video_title(r"D:\Videos\Son Tung MTP - Lac Troi (Official MV) 1080p.mp4")
                .as_deref(),
            Some("Son Tung MTP Lac Troi Official MV")
        );
        assert_eq!(
            local_video_title("/home/u/lofi_hip_hop_mix.mkv").as_deref(),
            Some("lofi hip hop mix")
        );
        for noise in [
            r"C:\DCIM\VID_20240101_123456.mp4",
            r"C:\Captures\Screen Recording 2024-05-01.mp4",
            "IMG_1234.mov",
            "untitled.mp4",
        ] {
            assert_eq!(local_video_title(noise), None, "{noise}");
        }
    }

    #[test]
    fn a_watch_counts_by_how_much_how_lately_and_how_often() {
        const DAY: i64 = 86_400_000;
        let full = watch_score(Some(1.0), 0, 1, 0);
        assert!((full - 1.0).abs() < 1e-9);
        assert!(
            watch_score(Some(0.95), 0, 1, 0) == full,
            "near the end is the end"
        );
        assert!(watch_score(Some(0.001), 0, 1, 0) < 0.1, "closed at once");
        assert!(
            watch_score(None, 0, 1, 0) == 0.5,
            "a Short, which keeps no position"
        );
        assert!(
            (watch_score(Some(1.0), 7 * DAY, 1, 0) - 0.75).abs() < 1e-9,
            "a week ago, nothing watched since: the mood half has halved"
        );
        assert!(
            watch_score(Some(1.0), 90 * DAY, 1, 0) > 0.5,
            "a break from the app forgets no taste"
        );
        assert!(
            (watch_score(Some(1.0), 90 * DAY, 1, 40) - 0.25).abs() < 1e-3,
            "forty videos since: the lasting half has halved"
        );
        assert!(
            watch_score(Some(1.0), 30 * DAY, 1, 200) < 0.05,
            "an old taste gives way to new ones"
        );
        assert!(watch_score(Some(1.0), 0, 3, 0) > watch_score(Some(1.0), 0, 2, 0));
    }

    fn watched(title: &str, uploader: Option<&str>, score: f64) -> Watched {
        Watched {
            path: format!("https://s/v/{title}"),
            title: title.into(),
            uploader: uploader.map(str::to_string),
            source: None,
            score,
        }
    }

    #[test]
    fn a_history_gives_its_own_topics() {
        let history = [
            watched(
                "Lofi Hip Hop Radio - beats to relax",
                Some("Lofi Girl"),
                1.0,
            ),
            watched(
                "lofi hip hop mix for study [1 HOUR]",
                Some("Lofi Girl"),
                0.8,
            ),
            watched("Alan Walker - Faded (Official MV)", None, 0.4),
            watched("#1 (Official)", None, 1.0),
        ];
        let topics = history_topics(&history, &hidden::Hidden::default());
        let queries: Vec<&str> = topics.iter().map(|(q, _)| q.as_str()).collect();
        // The shared phrase first, then the channel both came from; a video
        // alone gives its first part, and a title of labels gives nothing.
        assert_eq!(queries, ["lofi hip hop", "Lofi Girl", "alan walker"]);
        assert!(topics.windows(2).all(|w| w[0].1 >= w[1].1));

        // Hiding a video weighs against the words it shares.
        let mut hidden = hidden::Hidden::default();
        hidden.titles.push("Alan Walker - Alone".into());
        hidden.channel_names.insert("lofi girl".into());
        let topics = history_topics(&history, &hidden);
        let queries: Vec<&str> = topics.iter().map(|(q, _)| q.as_str()).collect();
        assert_eq!(queries, ["lofi hip hop"]);
    }

    #[test]
    fn a_shared_phrase_is_taken_whole_and_a_video_counts_once() {
        let history = [
            watched(
                "Thời Thế Thế Thời (AIR Remix) - Nguyễn Vĩ ♫ Vốn Dĩ Cuộc Đời",
                Some("Air Remix"),
                1.0,
            ),
            watched(
                "THỜI THẾ THẾ THỜI - NGUYỄN VĨ | OFFICIAL MV",
                Some("Nguyễn Vĩ Official"),
                0.5,
            ),
            watched(
                "Không Môn Đăng Hộ Đối - Nguyễn Vĩ",
                Some("Nguyễn Vĩ Official"),
                0.3,
            ),
            // One video in the history several times is not several videos.
            watched(
                "Full Live Sơn Tùng M-TP - Red Bull Fest 2026",
                Some("Bê Gaming"),
                0.1,
            ),
            watched(
                "Full Live Sơn Tùng M-TP - Red Bull Fest 2026",
                Some("Bê Gaming"),
                0.1,
            ),
            watched("Top 15 Bản EDM Triệu View Hay Nhất", None, 0.1),
            watched("Nhạc Trẻ Triệu View 2025", None, 0.1),
        ];
        let topics = history_topics(&history, &hidden::Hidden::default());
        let queries: Vec<&str> = topics.iter().map(|(q, _)| q.as_str()).collect();
        assert_eq!(queries[..2], ["nguyễn vĩ", "thời thế thế thời"]);
        assert!(
            !queries.contains(&"Bê Gaming"),
            "one video is no channel topic"
        );
        assert!(!queries.contains(&"Nguyễn Vĩ Official"), "{queries:?}");
        assert!(queries.contains(&"sơn tùng m tp"), "{queries:?}");
        assert!(
            !queries.iter().any(|q| q.split(' ').count() == 1),
            "{queries:?}"
        );
        assert!(!queries.iter().any(|q| q.contains("view")), "{queries:?}");
    }

    #[test]
    fn videos_really_watched_are_followed_the_most_telling_first() {
        let mut history = vec![
            watched("Opened and closed", None, 0.05),
            watched("Watched last week", None, 0.5),
            watched("Watched today", None, 1.0),
        ];
        history.push(Watched {
            path: "D:/Videos/clip.mp4".into(),
            title: "A file".into(),
            uploader: None,
            source: None,
            score: 1.0,
        });
        let follow: Vec<&str> = videos_to_follow(&history)
            .iter()
            .map(|w| w.title.as_str())
            .collect();
        assert_eq!(follow, ["Watched today", "Watched last week"]);
    }

    #[test]
    fn heavier_topics_come_up_more_often() {
        let history = vec![
            ("heavy".to_string(), 9.0),
            ("light".to_string(), 1.0),
            ("rare".to_string(), 0.01),
        ];
        let mut first = std::collections::HashMap::new();
        let mut rare_at_all = 0;
        let mut turns = std::collections::HashSet::new();
        for page in 0..400 {
            let (own, explore) = picks(&history, &EXPLORE_TOPICS_EN, page, 7);
            rare_at_all += own.iter().filter(|q| *q == "rare").count();
            assert_eq!(own.len(), 2);
            assert_ne!(own[0], own[1]);
            let turn = seeded_page(page, 7) as usize;
            if turn.is_multiple_of(2) {
                assert_eq!(explore, [EXPLORE_TOPICS_EN[turn / 2 % EXPLORE_TOPIC_COUNT]]);
                turns.insert(explore[0].clone());
            }
            *first.entry(own[0].clone()).or_insert(0) += 1;
        }
        assert!(
            first["heavy"] > first["light"]
                && first["light"] > first.get("rare").copied().unwrap_or(0)
        );
        assert!(rare_at_all > 0, "a light topic still comes up");
        assert_eq!(turns.len(), EXPLORE_TOPIC_COUNT, "each has its turn");
        // The same page asks the same again; another seed asks something else.
        assert_eq!(
            picks(&history, &EXPLORE_TOPICS_EN, 3, 7),
            picks(&history, &EXPLORE_TOPICS_EN, 3, 7)
        );
        assert!((0..20).any(|p| picks(&history, &EXPLORE_TOPICS_EN, p, 7)
            != picks(&history, &EXPLORE_TOPICS_EN, p, 8)));
        // One topic: one query of the user's own.
        let (own, _) = picks(&history[..1], &EXPLORE_TOPICS_EN, 0, 1);
        assert_eq!(own, ["heavy"]);
    }

    #[test]
    fn a_topic_shown_often_and_never_opened_makes_way() {
        let history = vec![("heavy".to_string(), 4.0), ("light".to_string(), 1.0)];
        let count = |arms: &bandit::Arms| {
            (0..300)
                .filter(|&p| picks_with(&history, &EXPLORE_TOPICS_EN, p, 5, arms).0[0] == "heavy")
                .count()
        };
        let before = count(&bandit::Arms::default());
        let ignored = bandit::Arms::with(&[("q:heavy", 60.0, 0.0), ("q:light", 10.0, 3.0)]);
        let after = count(&ignored);
        assert!(before > 200, "{before}");
        assert!(after < 100, "{before} -> {after}");
    }

    #[test]
    fn watched_videos_are_read_with_their_score() {
        let dir = std::env::temp_dir().join(format!("annntube_watched_{}", now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let conn = crate::db::init_db_at(&dir.join("t.db")).unwrap();
        let now = 100 * 86_400_000;
        let old = now - 86_400_000;
        conn.execute_batch(&format!(
            "INSERT INTO media_meta(uri,source_id,title,updated_at,details) VALUES('https://s/v/1','yt','Online one',1,'{{\"uploader\":\" Chan \"}}');
             INSERT INTO history(path,watched_at,plays) VALUES('https://s/v/1',{now},1);
             INSERT INTO progress VALUES('https://s/v/1',600,600,{now});
             INSERT INTO history(path,watched_at,plays) VALUES('D:\\Videos\\Son Tung - Lac Troi.mp4',{now},2);
             INSERT INTO history(path,watched_at,plays) VALUES('https://s/v/untitled',{now},1);
             INSERT INTO history(path,watched_at,plays) VALUES('https://s/v/1',{old},1);
             INSERT INTO probe_cache VALUES('D:\\Videos\\Son Tung - Lac Troi.mp4',1,{now},'{{}}');
             INSERT INTO probe_cache VALUES('D:\\Videos\\Cooking Pho Bo.mp4',1,{now},'{{}}');"
        ))
        .unwrap();
        let list = watched_videos(&conn, now);
        let got: Vec<(&str, Option<&str>, f64)> = list
            .iter()
            .map(|w| {
                (
                    w.title.as_str(),
                    w.uploader.as_deref(),
                    (w.score * 100.0).round() / 100.0,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                // Two rows of an older history: watched twice.
                ("Online one", Some("Chan"), 1.69),
                // Two other videos were watched after it (one without a
                // title): its lasting half has faded a little.
                ("Son Tung Lac Troi", None, 0.83),
                ("Cooking Pho Bo", None, NEW_FILE_SCORE),
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn seeded_shuffle_is_stable_per_seed() {
        let base: Vec<u32> = (0..10).collect();
        let shuffled = |seed| {
            let mut v = base.clone();
            seeded_shuffle(&mut v, seed);
            v
        };
        assert_eq!(shuffled(7), shuffled(7));
        assert_ne!(shuffled(7), shuffled(8));
        let mut sorted = shuffled(7);
        sorted.sort();
        assert_eq!(sorted, base);
    }
}
