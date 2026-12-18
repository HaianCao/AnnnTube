//! What the feed searches for: the user's own topics, and explore topics for someone new.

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

/// The queries one page of the feed is built from: up to two topics of the
/// user's own and one explore topic. See `pick_seed_queries`.
///
/// The user's topics come from, in this order: online videos they watched,
/// videos on this computer they watched, then the newest videos in their
/// library. So someone who has only ever played their own files, or not even
/// that yet, still gets a feed about what they keep.
pub(super) fn build_seed_queries(db: &DbState, page_idx: u32, seed: u32) -> (Vec<String>, String) {
    let titles: Vec<String> = db
        .0
        .lock()
        .ok()
        .map(|conn| {
            let column = |sql: &str| -> Vec<String> {
                conn.prepare(sql)
                    .and_then(|mut stmt| {
                        stmt.query_map([], |r| r.get::<_, String>(0))
                            .map(|rows| rows.flatten().collect())
                    })
                    .unwrap_or_default()
            };
            let online = column("SELECT title FROM media_meta ORDER BY updated_at DESC LIMIT 30");
            let local_paths = column(
                "SELECT path FROM history WHERE path NOT LIKE 'http%' \
                 GROUP BY path ORDER BY MAX(watched_at) DESC LIMIT 30",
            )
            .into_iter()
            .chain(column(
                "SELECT path FROM probe_cache ORDER BY modified DESC LIMIT 60",
            ));
            online
                .into_iter()
                .chain(local_paths.filter_map(|p| local_video_title(&p)))
                .collect()
        })
        .unwrap_or_default();
    let topics = explore_topics(&current_locale());
    pick_seed_queries(&history_topics(&titles), &topics, page_idx, seed)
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

/// Up to ten topics from the titles of what the user watched, newest first:
/// the first three words of each title, skipping a title that shares a word
/// with one already taken.
pub(super) fn history_topics(titles: &[String]) -> Vec<String> {
    let mut topics = Vec::new();
    let mut seen_words = std::collections::HashSet::new();
    for title in titles {
        let words: Vec<String> = title
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 2)
            .take(3)
            .map(|w| w.to_lowercase())
            .collect();
        if words.is_empty() || words.iter().any(|w| seen_words.contains(w)) {
            continue;
        }
        seen_words.extend(words.iter().cloned());
        topics.push(words.join(" "));
        if topics.len() >= 10 {
            break;
        }
    }
    topics
}

/// Picks one page's queries. With a history: two of its topics, going round
/// them as the user scrolls, and one explore topic beside them. Without one
/// (someone new): three explore topics, shuffled by the seed so Refresh brings
/// others, and taken three at a time so the pages that follow do not repeat
/// them until every topic has had its turn.
pub(super) fn pick_seed_queries(
    history: &[String],
    topics: &[&str; EXPLORE_TOPIC_COUNT],
    page_idx: u32,
    seed: u32,
) -> (Vec<String>, String) {
    let page_idx = page_idx as usize;
    if history.is_empty() {
        let mut order: Vec<&str> = topics.to_vec();
        seeded_shuffle(&mut order, seed);
        // 3 and 16 share no factor, so these steps reach every topic.
        let at = |i: usize| order[(page_idx * 3 + i) % order.len()].to_string();
        return (vec![at(0), at(1)], at(2));
    }
    let mut own = history.to_vec();
    if seed != 0 {
        seeded_shuffle(&mut own, seed);
    }
    let mut picked: Vec<String> = Vec::new();
    for i in 0..own.len().min(2) {
        let topic = own[(page_idx + i) % own.len()].clone();
        if !picked.contains(&topic) {
            picked.push(topic);
        }
    }
    (picked, topics[page_idx % topics.len()].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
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

        // No history: every page still has three different queries.
        let (own, explore) = pick_seed_queries(&[], topics, 0, 42);
        assert_eq!(own.len(), 2);
        assert!(!explore.is_empty());
        assert!(own[0] != own[1] && !own.contains(&explore));

        // Scrolling goes through every topic before one comes back.
        let mut seen = std::collections::HashSet::new();
        for page in 0..6 {
            let (own, explore) = pick_seed_queries(&[], topics, page, 42);
            seen.extend(own);
            seen.insert(explore);
        }
        assert_eq!(seen.len(), EXPLORE_TOPIC_COUNT);

        // Another seed (Refresh) starts from other topics.
        assert_ne!(
            pick_seed_queries(&[], topics, 0, 42),
            pick_seed_queries(&[], topics, 0, 43)
        );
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
    fn a_history_gives_its_own_topics() {
        let titles: Vec<String> = [
            "Lofi Hip Hop Radio - beats to relax",
            "lofi girl live",
            "Alan Walker - Faded",
            "#1",
        ]
        .iter()
        .map(|t| t.to_string())
        .collect();
        let history = history_topics(&titles);
        // "lofi girl live" shares "lofi" and "#1" has no word of two letters.
        assert_eq!(history, vec!["lofi hip hop", "alan walker faded"]);
        let (own, explore) = pick_seed_queries(&history, &EXPLORE_TOPICS_EN, 1, 0);
        assert_eq!(own, vec!["alan walker faded", "lofi hip hop"]);
        assert_eq!(explore, EXPLORE_TOPICS_EN[1]);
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
