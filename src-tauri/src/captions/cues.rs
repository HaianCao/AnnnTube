//! Lines of subtitles out of words that come in small pieces, and which
//! stretches of a video already have them.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// More words may come. A line that is not open stays as it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
}

/// What two rows on the screen hold. A longer sentence is cut, best near
/// `GOOD_WIDTH`.
const MAX_WIDTH: usize = 84;
const GOOD_WIDTH: usize = 56;
/// A sentence shorter than this shares its line with the next one.
const SHORT: usize = 16;
/// Silence that ends a line, in seconds.
const PAUSE: f64 = 2.5;
/// Reading time of one character, in seconds.
const READ: f64 = 0.065;

const SENTENCE_ENDS: [char; 7] = ['.', '!', '?', '…', '。', '！', '？'];
const COMMAS: [char; 7] = [',', ';', ':', '，', '、', '；', '：'];
/// The first two may open a quotation just as well.
const CLOSING: [char; 8] = ['"', '\'', '”', '’', ')', '」', '』', '）'];
fn round(t: f64) -> f64 {
    (t * 100.0).round() / 100.0
}

/// Letters of East Asian scripts are twice as wide.
fn width(text: &str) -> usize {
    let one = |c: char| if c >= '\u{2E80}' { 2 } else { 1 };
    text.trim().chars().map(one).sum()
}

fn has_words(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// Whether `word` before a full stop looks shortened, in any language written
/// with these letters: an initial, or a few letters nobody could say ("Dr").
fn is_shortened(word: &str) -> bool {
    let vowel = |c: char| !c.is_ascii() || "aeiouyAEIOUY".contains(c);
    let len = word.chars().count();
    word.starts_with(char::is_uppercase) && (len == 1 || (len <= 3 && !word.contains(vowel)))
}

/// Where the sentences in `text` end, as far as can be told.
fn sentence_ends(text: &str) -> Vec<usize> {
    let mut ends = Vec::new();
    for (i, c) in text.char_indices() {
        if !SENTENCE_ENDS.contains(&c) {
            continue;
        }
        let after = &text[i + c.len_utf8()..];
        let rest = after.trim_start_matches(CLOSING);
        if rest.starts_with(SENTENCE_ENDS) {
            continue;
        }
        // "3.5" and "a.b".
        if c < '\u{2E80}' && !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            continue;
        }
        // "Ờ... thì".
        if rest.trim_start().starts_with(char::is_lowercase) {
            continue;
        }
        let before = &text[..i];
        let word = before
            .rsplit(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap_or("");
        let number = before.ends_with(|c: char| c.is_ascii_digit());
        if c == '.' && (is_shortened(word) || (number && rest.is_empty())) {
            continue;
        }
        ends.push(text.len() - rest.len());
    }
    ends
}

/// Where the first line of `text` ends, and whether a sentence does there too.
/// None while more words may belong to it. `joining` are the words a long
/// sentence is best cut before.
fn cut(text: &str, joining: &[String]) -> Option<(usize, bool)> {
    let ends = sentence_ends(text);
    let line = ends.iter().copied().find(|i| width(&text[..*i]) >= SHORT);
    if let Some(i) = line.filter(|i| width(&text[..*i]) <= MAX_WIDTH) {
        return Some((i, true));
    }
    if width(text) <= MAX_WIDTH {
        return None;
    }
    // The lower, the better a place to cut.
    let mut best: Option<(usize, usize)> = None;
    let mut widest = 0;
    for (i, c) in text.char_indices() {
        let head = width(&text[..i]);
        if head > MAX_WIDTH {
            break;
        }
        if head == 0 {
            continue;
        }
        widest = i;
        let word = text[i..].split_whitespace().next().unwrap_or("");
        let cost = if ends.contains(&i) {
            0
        } else if text[..i].ends_with(COMMAS) && (c.is_whitespace() || c >= '\u{2E80}') {
            20
        } else if c.is_whitespace() && joining.iter().any(|j| j == word) {
            30
        } else if c.is_whitespace() {
            50
        } else {
            continue;
        };
        let small = if head < SHORT * 3 / 2 { 100 } else { 0 };
        let cost = cost + small + head.abs_diff(GOOD_WIDTH);
        if best.is_none_or(|(least, _)| cost < least) {
            best = Some((cost, i));
        }
    }
    let i = best.map_or(widest, |(_, i)| i);
    Some((i, ends.contains(&i)))
}

/// Puts pieces of text together into lines.
#[derive(Default)]
pub struct Lines {
    joining: Vec<String>,
    start: f64,
    /// What the line that is being made has so far, and from which byte on it
    /// was said when. Empty between lines.
    text: String,
    said: Vec<(usize, f64)>,
    /// The line before it, and whether that stopped within a sentence.
    before: Option<Cue>,
    within: bool,
    /// When the last piece came, in the sound.
    last: f64,
}

impl Lines {
    pub fn new(joining: &[String]) -> Self {
        Self {
            joining: joining.to_vec(),
            ..Self::default()
        }
    }

    /// Adds `text`, said around `at`; `place` tells better where a sentence
    /// that seems to start at a moment does. Returns the lines that changed; a
    /// line keeps its `start`, by which the ones already shown are replaced.
    pub fn push(&mut self, at: f64, text: &str, place: &dyn Fn(f64) -> f64) -> Vec<Cue> {
        let at = round(at.max(0.0));
        let mut changed: Vec<Cue> = self.pause(at).into_iter().collect();
        let text = text.replace(['\n', '\r'], " ");
        if self.text.is_empty() {
            // Models close a silence with a stray full stop.
            if !has_words(&text) {
                return changed;
            }
            self.begin(&text, at, place, &mut changed);
        } else {
            self.said.push((self.text.len(), at));
            self.text.push_str(&text);
        }
        self.last = at;
        while let Some((i, whole)) = cut(&self.text, &self.joining) {
            let rest = self.text.split_off(i);
            let next = self.said.iter().rev().find(|(from, _)| *from <= i);
            let next = next.map_or(at, |(_, at)| *at);
            changed.push(self.finish(!whole));
            if !has_words(&rest) {
                break;
            }
            self.begin(&rest, next, place, &mut changed);
            // Those of the rest are no longer known apart.
            if next < at {
                self.said.push((self.text.len(), at));
            }
        }
        if !self.text.is_empty() {
            changed.push(self.line(true));
        }
        changed
    }

    /// Ends the line when nothing was said for long before `at`.
    pub fn pause(&mut self, at: f64) -> Option<Cue> {
        (at - self.last > PAUSE).then(|| {
            self.within = false;
            (!self.text.is_empty()).then(|| self.finish(false))
        })?
    }

    fn begin(&mut self, text: &str, at: f64, place: &dyn Fn(f64) -> f64, changed: &mut Vec<Cue>) {
        let skip = |c: char| c.is_whitespace() || CLOSING[2..].contains(&c) || COMMAS.contains(&c);
        self.text = text.trim_start_matches(skip).to_string();
        // Half a sentence starts where its first words came.
        self.start = if self.within { at } else { round(place(at)) };
        self.said = vec![(0, at)];
        if let Some(before) = &mut self.before {
            self.start = self.start.max(round(before.start + 0.3));
            if before.end > self.start {
                before.end = self.start;
                match changed.last_mut().filter(|c| c.start == before.start) {
                    Some(c) => *c = before.clone(),
                    None => changed.push(before.clone()),
                }
            }
        }
    }

    fn finish(&mut self, within: bool) -> Cue {
        let line = self.line(false);
        self.within = within;
        self.text.clear();
        self.before = Some(line.clone());
        line
    }

    fn line(&self, open: bool) -> Cue {
        let read = (self.text.trim().chars().count() as f64 * READ).max(1.5);
        let said = self.said.iter().rev();
        let last = said
            .map(|(from, at)| (from, *at))
            .find(|(from, _)| **from < self.text.len())
            .map_or(self.start, |(_, at)| at);
        Cue {
            start: self.start,
            end: round((last + 1.5).max(self.start + read)),
            text: self.text.trim().to_string(),
            open,
        }
    }
}

/// Replaces the lines of `all` that `changed` brings anew, in order of time.
pub fn merge(all: &mut Vec<Cue>, changed: &[Cue]) {
    for cue in changed {
        match all.binary_search_by(|c| c.start.total_cmp(&cue.start)) {
            Ok(i) => all[i] = cue.clone(),
            Err(i) => all.insert(i, cue.clone()),
        }
    }
}

/// Stretches of a video, in seconds, apart and in order.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(transparent)]
pub struct Parts(Vec<(f64, f64)>);

/// Parts closer than this are one.
const JOIN: f64 = 0.5;

impl Parts {
    pub fn add(&mut self, from: f64, to: f64) {
        if to <= from {
            return;
        }
        self.0.push((round(from), round(to)));
        self.0.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out: Vec<(f64, f64)> = Vec::new();
        for &(a, b) in &self.0 {
            match out.last_mut() {
                Some(last) if a <= last.1 + JOIN => last.1 = last.1.max(b),
                _ => out.push((a, b)),
            }
        }
        self.0 = out;
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The first moment from `at` on that is in no part.
    pub fn gap_from(&self, at: f64) -> f64 {
        self.0
            .iter()
            .find(|(a, b)| at >= a - JOIN && at < *b)
            .map_or(at, |p| p.1)
    }

    pub fn has(&self, at: f64) -> bool {
        self.0.iter().any(|(a, b)| (*a..*b).contains(&at))
    }

    /// Forgets all outside `from..to`.
    pub fn keep(&mut self, from: f64, to: f64) {
        self.0 = std::mem::take(&mut self.0)
            .into_iter()
            .map(|(a, b)| (a.max(from), b.min(to)))
            .filter(|(a, b)| a < b)
            .collect();
    }

    /// Where the first part after `at` starts.
    pub fn next_start(&self, at: f64) -> Option<f64> {
        self.0.iter().map(|p| p.0).find(|a| *a > at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(pieces: &[(f64, &str)]) -> Vec<Cue> {
        let mut l = Lines::new(&["và".into(), "nhưng".into()]);
        let mut all = Vec::new();
        for (at, text) in pieces {
            merge(&mut all, &l.push(*at, text, &|at| at));
        }
        all
    }

    fn texts(cues: &[Cue]) -> Vec<&str> {
        cues.iter().map(|c| c.text.as_str()).collect()
    }

    #[test]
    fn a_sentence_is_a_line_and_is_done_with_its_last_word() {
        let mut l = Lines::default();
        let mut all = Vec::new();
        for (at, text) in [
            (1.0, "Chào buổi sáng"),
            (2.4, " mọi người,"),
            (3.4, " cảm ơn đã đến."),
        ] {
            assert!(all.iter().all(|c: &Cue| c.open));
            merge(&mut all, &l.push(at, text, &|at| at));
        }
        assert_eq!(texts(&all), ["Chào buổi sáng mọi người, cảm ơn đã đến."]);
        assert!(!all[0].open);
        merge(&mut all, &l.push(4.4, " Hôm nay", &|at| at));
        assert_eq!((all[0].start, all[0].end), (1.0, 4.4), "gives way");
        assert!(all[1].open && all[1].end >= 5.9);
        // Nothing more is said.
        assert_eq!(l.pause(5.0), None);
        assert!(l.pause(7.0).is_some_and(|c| !c.open && c.text == "Hôm nay"));
        assert_eq!(l.pause(9.0), None);
    }

    #[test]
    fn sentences_are_told_apart_within_a_piece() {
        let cues = lines(&[
            (1.0, "Rồi sẽ có ngày thôi khổ đau. Đời đâu chỉ"),
            (2.0, " có những nỗi buồn. Sao nỡ quên những ngày cũ?"),
        ]);
        assert_eq!(
            texts(&cues),
            [
                "Rồi sẽ có ngày thôi khổ đau.",
                "Đời đâu chỉ có những nỗi buồn.",
                "Sao nỡ quên những ngày cũ?"
            ]
        );
        assert!(cues.windows(2).all(|c| c[0].end <= c[1].start));
        // Short ones go with the next.
        let cues = lines(&[(1.0, "Vâng."), (1.5, " Đúng vậy, tôi cũng nghĩ thế.")]);
        assert_eq!(texts(&cues), ["Vâng. Đúng vậy, tôi cũng nghĩ thế."]);
    }

    #[test]
    fn not_every_full_stop_ends_a_sentence() {
        for text in [
            "Giá xăng hôm nay tăng thêm 3.500 đồng mỗi lít",
            "Chuyến bay này sẽ hạ cánh xuống TP. Hồ Chí Minh",
            "Hôm nay chúng ta gặp Dr. Smith và J. Brown ở đây",
            "Tôi cũng không biết... chắc là như vậy",
            "Tất cả mọi người đều biết là số 3.",
        ] {
            assert_eq!(cut(text, &[]), None, "{text}");
        }
    }

    #[test]
    fn a_long_sentence_is_cut_where_it_breathes() {
        let cues = lines(&[
            (1.0, "Chúng tôi đã đi rất xa để đến được nơi này trong đêm,"),
            (4.0, " nhưng khi đến nơi thì trời đã sáng"),
            (6.0, " và mọi người đã về hết."),
        ]);
        assert_eq!(
            texts(&cues),
            [
                "Chúng tôi đã đi rất xa để đến được nơi này trong đêm,",
                "nhưng khi đến nơi thì trời đã sáng và mọi người đã về hết."
            ]
        );
        assert_eq!(cues[1].start, 4.0, "when its words were said");
        // No good place at all.
        let cues = lines(&[(0.0, &"字".repeat(100))]);
        assert_eq!(cues.len(), 3);
        assert!(cues.iter().all(|c| width(&c.text) <= MAX_WIDTH));
    }

    #[test]
    fn a_sentence_starts_where_it_is_told_half_of_one_does_not() {
        let mut l = Lines::default();
        let mut all = Vec::new();
        for (at, text) in [
            (1.0, "một câu dài đến mức phải nằm trên hai dòng phụ đề,"),
            (3.0, " vẫn còn tiếp thêm một đoạn nữa mới hết được."),
            (6.0, "Hết."),
        ] {
            merge(&mut all, &l.push(at, text, &|at| at - 0.5));
        }
        let starts: Vec<f64> = all.iter().map(|c| c.start).collect();
        assert_eq!(starts, [0.5, 3.0, 5.5]);
        assert!(all[1].end <= 5.5);
    }

    #[test]
    fn stray_marks_make_no_line_and_starts_stay_apart() {
        assert!(lines(&[(1.0, ".."), (2.0, " ")]).is_empty());
        let one = "Đây là câu thứ nhất.";
        let cues = lines(&[(1.0, one), (1.0, one), (1.0, one)]);
        assert_eq!(cues.len(), 3);
        assert!(cues[2].start > cues[1].start);
    }

    #[test]
    fn parts_join_and_tell_where_a_gap_is() {
        let mut p = Parts::default();
        assert_eq!(p.gap_from(3.0), 3.0);
        p.add(10.0, 20.0);
        p.add(30.0, 40.0);
        p.add(5.0, 5.0);
        assert_eq!(p.gap_from(3.0), 3.0);
        assert_eq!(p.next_start(3.0), Some(10.0));
        assert_eq!(p.gap_from(12.0), 20.0);
        p.add(20.2, 30.0);
        assert_eq!(p, Parts(vec![(10.0, 40.0)]));
        assert_eq!(p.gap_from(39.0), 40.0);
        assert_eq!(p.next_start(40.0), None);
    }
}
