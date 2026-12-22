//! Which sources the user watches on, overall and for each of their topics:
//! someone may listen to music on one site and follow a game on another.

use super::titles::topic_words;
use super::topics::Watched;
use std::collections::{HashMap, HashSet};

/// How much watching, spread evenly over the sources, is taken as given
/// before there is any: two videos watched to the end just now.
const EVEN_WATCHING: f64 = 2.0;
/// How much watching of a topic it takes for the sources it was watched on to
/// count as much as the user's habit overall.
const TOPIC_WATCHING: f64 = 2.0;

#[derive(Default)]
pub(super) struct SourceTaste {
    /// Each source's share of what was watched; together 1.
    overall: HashMap<String, f64>,
    /// How much of a topic (by its place in the user's list) was watched on
    /// each source, and in all.
    by_topic: HashMap<usize, (HashMap<String, f64>, f64)>,
}

impl SourceTaste {
    /// `topics` are the words of each of the user's topics, `sources` the
    /// ones the feed asks. What was watched elsewhere does not count.
    pub(super) fn new<'a>(
        watched: &[Watched],
        topics: impl Iterator<Item = &'a [String]> + Clone,
        sources: &[String],
    ) -> Self {
        let even = EVEN_WATCHING / sources.len().max(1) as f64;
        let mut mass: HashMap<String, f64> = sources.iter().map(|s| (s.clone(), even)).collect();
        let mut by_topic: HashMap<usize, (HashMap<String, f64>, f64)> = HashMap::new();
        for w in watched {
            let Some(source) = &w.source else { continue };
            let Some(m) = mass.get_mut(source) else {
                continue;
            };
            *m += w.score;
            let words: HashSet<String> = topic_words(&w.title).into_iter().collect();
            for (i, topic) in topics.clone().enumerate() {
                if topic.iter().all(|t| words.contains(t)) {
                    let (on, all) = by_topic.entry(i).or_default();
                    *on.entry(source.clone()).or_default() += w.score;
                    *all += w.score;
                }
            }
        }
        let total: f64 = mass.values().sum();
        SourceTaste {
            overall: mass.into_iter().map(|(s, m)| (s, m / total)).collect(),
            by_topic,
        }
    }

    /// The source's share for a topic: the user's habit overall, giving way
    /// to where they watched the topic the more of it they watched.
    fn share(&self, source: &str, topic: Option<usize>) -> f64 {
        let overall = self.overall.get(source).copied().unwrap_or(0.0);
        match topic.and_then(|t| self.by_topic.get(&t)) {
            Some((on, all)) => {
                let here = on.get(source).copied().unwrap_or(0.0);
                (here + TOPIC_WATCHING * overall) / (all + TOPIC_WATCHING)
            }
            None => overall,
        }
    }

    /// How well a source fits: 1 for the one used most (for the topic, when
    /// the video is about one), towards 0 for one never used; 1 for each when
    /// nothing was watched.
    pub(super) fn fit(&self, source: &str, topic: Option<usize>) -> f64 {
        let top = self
            .overall
            .keys()
            .map(|s| self.share(s, topic))
            .fold(0.0, f64::max);
        if top <= 0.0 {
            1.0
        } else {
            self.share(source, topic) / top
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watched(title: &str, source: &str, score: f64) -> Watched {
        Watched {
            path: format!("https://{source}.test/{title}"),
            title: title.into(),
            uploader: None,
            source: Some(source.into()),
            score,
        }
    }

    #[test]
    fn the_source_used_for_a_topic_fits_it_best() {
        let sources = ["tube", "tunes", "other"].map(String::from);
        let topics = [vec!["lofi".to_string(), "mix".to_string()]];
        let mut history = vec![
            watched("Lofi mix one", "tunes", 5.0),
            watched("Chess openings", "tube", 12.0),
        ];
        // Not asked by the feed: a library file, a source turned off.
        history.push(watched("Holiday", "local", 50.0));
        let taste = SourceTaste::new(&history, topics.iter().map(Vec::as_slice), &sources);

        assert_eq!(taste.fit("tube", None), 1.0, "the most used overall");
        assert!(taste.fit("tunes", None) < 0.6);
        assert_eq!(taste.fit("tunes", Some(0)), 1.0, "but not for this topic");
        assert!(taste.fit("tube", Some(0)) < 0.5);
        assert!(
            taste.fit("other", None) > 0.0,
            "one never used has a chance"
        );
        assert_eq!(taste.fit("gone", None), 0.0);
    }

    #[test]
    fn without_a_history_no_source_comes_first() {
        let sources = ["a", "b"].map(String::from);
        let taste = SourceTaste::new(&[], std::iter::empty(), &sources);
        assert_eq!(taste.fit("a", None), taste.fit("b", Some(3)));
        assert_eq!(SourceTaste::default().fit("a", None), 1.0);
    }
}
