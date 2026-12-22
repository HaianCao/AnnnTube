//! Reading video titles: the words that say what a video is about, and
//! whether two titles name the same video.

/// Words that say nothing of what a video is about: formats, labels and the
/// small words of English and Vietnamese.
const NOISE: &[&str] = &[
    // Labels and formats.
    "official",
    "mv",
    "music",
    "video",
    "videos",
    "lyric",
    "lyrics",
    "audio",
    "full",
    "hd",
    "uhd",
    "4k",
    "8k",
    "1080p",
    "720p",
    "60fps",
    "hq",
    "live",
    "ft",
    "feat",
    "featuring",
    "vs",
    "remix",
    "cover",
    "shorts",
    "short",
    "trailer",
    "teaser",
    "clip",
    "vietsub",
    "engsub",
    "sub",
    "subs",
    "new",
    "best",
    "top",
    "episode",
    "ep",
    "part",
    "pt",
    "vol",
    "version",
    "ver",
    "edit",
    "reaction",
    "highlights",
    "compilation",
    "channel",
    // English.
    "the",
    "and",
    "of",
    "a",
    "an",
    "in",
    "on",
    "at",
    "to",
    "for",
    "with",
    "by",
    "from",
    "is",
    "are",
    "was",
    "be",
    "it",
    "its",
    "this",
    "that",
    "my",
    "your",
    "you",
    "we",
    "our",
    "how",
    "what",
    "why",
    "when",
    "who",
    "all",
    "about",
    "into",
    "out",
    "not",
    "no",
    "so",
    "or",
    "but",
    "as",
    "do",
    "does",
    "did",
    "can",
    "will",
    "just",
    "get",
    "got",
    "me",
    "i",
    // Vietnamese.
    "và",
    "của",
    "có",
    "là",
    "những",
    "các",
    "cho",
    "với",
    "trong",
    "một",
    "này",
    "khi",
    "thì",
    "đã",
    "được",
    "không",
    "nhất",
    "mới",
    "chính",
    "thức",
    "tập",
    "phần",
    "bản",
    "cực",
    "hay",
    "nhé",
    "nè",
    "ơi",
    "ạ",
    "từ",
    "đến",
    "về",
    "ra",
    "vào",
    "lên",
    "xuống",
    "rất",
    "quá",
    "lại",
    "cũng",
    "đi",
    "để",
    "mà",
    "nhưng",
    "hơn",
    "bạn",
    "tôi",
    "mình",
    "triệu",
    "view",
    "views",
    "bxh",
    "hot",
    "trend",
    "trực",
    "tiếp",
];

/// The names of the installed sources, lowercase: titles often name the site
/// ("... on Tube"), which says nothing of what the video is about.
static SOURCES: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// Tells which sources are installed. Only a name of one word counts: the words
/// of a longer one ("Internet Archive") can well be what a video is about.
pub(super) fn know_sources<'a>(names: impl Iterator<Item = &'a str>) {
    let mut words: Vec<String> = names
        .filter_map(|n| title_words(n).try_into().ok())
        .map(|[word]: [String; 1]| word)
        .collect();
    words.sort();
    if SOURCES.read().is_ok_and(|known| *known == words) {
        return;
    }
    if let Ok(mut known) = SOURCES.write() {
        *known = words;
    }
}

pub(super) fn is_noise(word: &str) -> bool {
    NOISE.contains(&word)
        || SOURCES
            .read()
            .is_ok_and(|known| known.iter().any(|w| w == word))
}

/// The parts of a title, each as its words, lowercase and in order: a title
/// is cut at brackets, `|`, `♫`, `~`, a dash between spaces and the like, so
/// "Song - Singer" is two parts. Hashtags and mentions are left out; a dash
/// inside a word ("M-TP") only splits the word.
pub(super) fn title_parts(title: &str) -> Vec<Vec<String>> {
    let mut parts: Vec<String> = vec![String::new()];
    let mut depth = 0i32;
    let chars: Vec<char> = title.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let spaced = |j: Option<usize>| {
            j.and_then(|j| chars.get(j))
                .is_none_or(|c| c.is_whitespace())
        };
        let cut = match c {
            '(' | '[' | '【' | '{' | '「' => {
                depth += 1;
                true
            }
            ')' | ']' | '】' | '}' | '」' => {
                depth = (depth - 1).max(0);
                true
            }
            '|' | '♫' | '♪' | '~' | '•' | '·' | '/' | ':' | ';' | ',' | '!' | '?' | '–' | '—' => {
                true
            }
            '-' => spaced(i.checked_sub(1)) || spaced(Some(i + 1)),
            _ => false,
        };
        if cut {
            parts.push(String::new());
        } else if depth == 0 {
            parts.last_mut().expect("never empty").push(c);
        }
    }
    parts
        .iter()
        .map(|part| {
            part.split_whitespace()
                .filter(|w| !w.starts_with('#') && !w.starts_with('@'))
                .flat_map(|w| w.split(|c: char| !c.is_alphanumeric()))
                .filter(|w| !w.is_empty())
                .map(|w| w.to_lowercase())
                .collect::<Vec<String>>()
        })
        .filter(|words| !words.is_empty())
        .collect()
}

/// The words of a title, lowercase and in order, outside brackets, hashtags
/// and mentions; numbers included.
pub(super) fn title_words(title: &str) -> Vec<String> {
    title_parts(title).concat()
}

/// The words of a title that can name a topic: no numbers, labels or small
/// words.
pub(super) fn topic_words(title: &str) -> Vec<String> {
    title_words(title)
        .into_iter()
        .filter(|w| w.chars().count() >= 2 && !w.chars().all(|c| c.is_numeric()) && !is_noise(w))
        .collect()
}

/// Whether a word can start or end a topic: not a number, label or small word.
fn means_something(word: &str) -> bool {
    word.chars().count() >= 2 && !word.chars().all(char::is_numeric) && !is_noise(word)
}

/// The phrases of a title that can be searched for as a topic: two to six
/// words in a row, starting and ending with a word that means something.
/// Small words inside stay, so a phrase reads as in the title.
pub(super) fn title_phrases(title: &str) -> std::collections::HashSet<String> {
    let mut phrases = std::collections::HashSet::new();
    for words in title_parts(title) {
        for start in 0..words.len() {
            if !means_something(&words[start]) {
                continue;
            }
            for end in start + 1..words.len().min(start + 6) {
                if means_something(&words[end]) {
                    phrases.insert(words[start..=end].join(" "));
                }
            }
        }
    }
    phrases
}

/// What a title is about at first sight: its first part with two words that
/// mean something, from the first such word, up to four of them.
pub(super) fn lead_phrase(title: &str) -> Option<String> {
    title_parts(title).into_iter().find_map(|words| {
        let start = words.iter().position(|w| means_something(w))?;
        let mut taken = Vec::new();
        let mut meaningful = 0;
        let mut end = start;
        for (i, w) in words.iter().enumerate().skip(start) {
            if means_something(w) {
                meaningful += 1;
                end = i;
                if meaningful == 4 {
                    break;
                }
            }
        }
        if meaningful < 2 {
            return None;
        }
        taken.extend_from_slice(&words[start..=end]);
        Some(taken.join(" "))
    })
}

/// What a title is compared by: its words without labels, and its numbers
/// apart, so "Part 1" and "Part 2" stay two videos.
pub(super) struct TitleKey {
    words: std::collections::HashSet<String>,
    numbers: Vec<String>,
}

impl TitleKey {
    pub(super) fn new(title: &str) -> Self {
        let mut words = std::collections::HashSet::new();
        let mut numbers = Vec::new();
        for w in title_words(title) {
            if w.chars().all(|c| c.is_numeric()) {
                numbers.push(w);
            } else if !is_noise(&w) {
                words.insert(w);
            }
        }
        numbers.sort();
        TitleKey { words, numbers }
    }

    /// Whether the two titles name the same video: the same numbers and
    /// nearly the same words, as a re-upload or a lyrics version has.
    pub(super) fn same_video(&self, other: &TitleKey) -> bool {
        if self.numbers != other.numbers || self.words.is_empty() || other.words.is_empty() {
            return false;
        }
        let shared = self.words.intersection(&other.words).count();
        let all = self.words.union(&other.words).count();
        if self.words.len().min(other.words.len()) < 3 {
            // Too few words to judge likeness: only the same words count.
            return shared == all;
        }
        shared as f64 / all as f64 >= 0.75
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_give_their_meaningful_words() {
        assert_eq!(
            title_words("Sơn Tùng M-TP | Chúng Ta (Official MV) #shorts"),
            ["sơn", "tùng", "m", "tp", "chúng", "ta"]
        );
        assert_eq!(
            topic_words("[4K] The Best Lofi Hip Hop Mix 2026 - Study Music"),
            ["lofi", "hip", "hop", "mix", "study"]
        );
        assert!(topic_words("【MAD】 (live) #1").is_empty());
    }

    #[test]
    fn the_name_of_an_installed_source_is_no_topic() {
        let title = "Zorbtube chess openings internet";
        assert!(topic_words(title).contains(&"zorbtube".to_string()));
        know_sources(["ZorbTube", "Internet Zorb"].into_iter());
        assert_eq!(topic_words(title), ["chess", "openings", "internet"]);
        know_sources(std::iter::empty());
    }

    #[test]
    fn phrases_start_and_end_with_meaning() {
        let phrases = title_phrases("Vốn Dĩ Cuộc Đời Cũng Chỉ Là Một Cuộc Chơi (Remix)");
        assert!(phrases.contains("vốn dĩ"));
        assert!(phrases.contains("cuộc đời cũng chỉ"));
        assert!(!phrases.contains("cũng chỉ"), "starts with a small word");
        assert!(!phrases.contains("chỉ là"), "ends with a small word");
        assert!(!phrases.iter().any(|p| p.contains("remix")));
        assert!(!phrases.iter().any(|p| p.split(' ').count() > 6));
        assert!(
            title_phrases("Faded").is_empty(),
            "one word is not a phrase"
        );
    }

    #[test]
    fn the_same_video_is_told_apart_from_its_next_part() {
        let same = |a: &str, b: &str| TitleKey::new(a).same_video(&TitleKey::new(b));
        assert!(same(
            "Sơn Tùng M-TP | Chúng Ta Của Tương Lai (Official MV)",
            "Sơn Tùng M-TP - Chúng Ta Của Tương Lai | Lyrics Video"
        ));
        assert!(same(
            "Space Documentary: Journey to Mars",
            "SPACE DOCUMENTARY - Journey To Mars [HD]"
        ));
        assert!(!same(
            "Red Bull x Music Festival 2026 Part 1",
            "Red Bull x Music Festival 2026 Part 2"
        ));
        assert!(!same("Cooking pho at home", "Cooking bun cha at home"));
        assert!(!same("Mars", "Venus"));
        assert!(same("Mars", "MARS (Official)"));
        assert!(
            !same("#shorts", "#shorts"),
            "titles without words are not compared"
        );
    }
}
