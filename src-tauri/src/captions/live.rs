//! The sound of a live stream, taken before the player gets to it. The app
//! opens the stream a second time and reads as far as the site has it; what
//! the player plays is found in there by ear, as the two share no clock.
//! Then the player only has to stay a few seconds behind (see `Event::Hold`).

use super::sound::{Next, Source, CHUNK_BYTES};
use super::LiveSound;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Bytes of sound in a second.
const SECOND: usize = CHUNK_BYTES * 10;
/// Kept for a player that is paused meanwhile.
const KEPT: usize = SECOND * 600;
/// 20 ms, in which loudness is compared.
const FRAME: usize = SECOND / 50;
const FRAME_SECS: f64 = 0.02;
/// This many frames of the player are looked for, among the last of the feed.
const HEARD: usize = 300;
const LOOKED_AT: usize = 50 * 180;
/// How alike they must be, and how much more than anywhere else.
const ALIKE: f64 = 0.8;
const CLEARLY: f64 = 0.08;
/// The player went elsewhere when its clock is this far off its sound.
const APART: f64 = 0.4;

#[derive(Default)]
struct Kept {
    /// Bytes forgotten at the front.
    gone: usize,
    pcm: Vec<u8>,
    over: bool,
}

/// What was read of a live stream, on a clock that starts with it.
#[derive(Clone, Default)]
pub struct Feed(Arc<Mutex<Kept>>);

impl Feed {
    /// Reads `sound` until it ends or `stop` says so.
    pub fn read(&self, sound: &mut dyn Source, stop: &dyn Fn() -> bool) {
        while !stop() {
            match sound.next(Duration::from_millis(200)) {
                Next::Chunk(pcm) => self.add(&pcm),
                Next::Wait => {}
                Next::End { .. } => break,
            }
        }
        self.end();
    }

    fn add(&self, pcm: &[u8]) {
        if let Ok(mut kept) = self.0.lock() {
            kept.pcm.extend_from_slice(pcm);
            // Not a little each time, as all that stays has to move.
            if kept.pcm.len() > KEPT + SECOND * 60 {
                let more = SECOND * 60;
                kept.pcm.drain(..more);
                kept.gone += more;
            }
        }
    }

    /// Notes that nothing more comes.
    pub fn end(&self) {
        if let Ok(mut kept) = self.0.lock() {
            kept.over = true;
        }
    }

    pub fn is_over(&self) -> bool {
        self.0.lock().map_or(true, |k| k.over)
    }

    /// The feed from `at` on, a moment of its own clock.
    pub fn from(&self, at: f64) -> FeedSound {
        FeedSound {
            feed: self.clone(),
            next: (at.max(0.0) * 16000.0) as usize * 2,
        }
    }

    /// What to add to the clock of the feed to get the player's, by finding
    /// what `ear` heard. None when it is not there, or could be anywhere.
    pub fn match_with(&self, ear: &Ear) -> Option<f64> {
        let heard = ear.pcm.get(ear.pcm.len().checked_sub(HEARD * FRAME)?..)?;
        let (first, feed) = {
            let kept = self.0.lock().ok()?;
            let from = kept.pcm.len().saturating_sub(LOOKED_AT * FRAME) / FRAME * FRAME;
            (
                (kept.gone + from) as f64 / SECOND as f64,
                loudness(&kept.pcm[from..]),
            )
        };
        let place = find(&loudness(heard), &feed)?;
        let start = ear.end - HEARD as f64 * FRAME_SECS;
        Some(start - (first + place as f64 * FRAME_SECS))
    }
}

pub struct FeedSound {
    feed: Feed,
    next: usize,
}

impl Source for FeedSound {
    fn next(&mut self, wait: Duration) -> Next {
        if let Ok(kept) = self.feed.0.lock() {
            let Some(start) = self.next.checked_sub(kept.gone) else {
                return Next::End { ok: false };
            };
            if let Some(chunk) = kept.pcm.get(start..start + CHUNK_BYTES) {
                self.next += CHUNK_BYTES;
                return Next::Chunk(chunk.to_vec());
            }
            if kept.over {
                return Next::End { ok: false };
            }
        }
        std::thread::sleep(wait);
        Next::Wait
    }
}

/// What the player was heard to play lately, in one piece.
#[derive(Default)]
pub struct Ear {
    pcm: Vec<u8>,
    /// Where the player was at the end of it.
    end: f64,
}

impl Ear {
    /// Whether the player had moved is what comes back.
    pub fn hear(&mut self, sound: &LiveSound) -> bool {
        let moved = (sound.at - self.end).abs() > APART;
        if moved {
            self.pcm.clear();
        }
        let end = sound.at + sound.pcm.len() as f64 / SECOND as f64;
        let on = self.end + sound.pcm.len() as f64 / SECOND as f64;
        // The player's clock moves in steps, the sound does not.
        self.end = if self.pcm.is_empty() {
            end
        } else {
            on + (end - on) * 0.1
        };
        self.pcm.extend_from_slice(&sound.pcm);
        let much = 2 * HEARD * FRAME;
        if self.pcm.len() > 2 * much {
            self.pcm.drain(..much);
        }
        moved
    }

    pub fn is_ready(&self) -> bool {
        self.pcm.len() >= HEARD * FRAME
    }

    pub fn forget(&mut self) {
        self.pcm.clear();
    }
}

/// Whether two answers of `Feed::match_with` mean the player moved.
pub fn moved(before: f64, now: f64) -> bool {
    (before - now).abs() > APART
}

/// How loud each frame is, as the ear hears it, a little smoothed: the two
/// were cut into frames at different places.
fn loudness(pcm: &[u8]) -> Vec<f64> {
    let raw: Vec<f64> = pcm
        .as_chunks::<FRAME>()
        .0
        .iter()
        .map(|frame| {
            let sum: f64 = frame
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| f64::from(i16::from_le_bytes(*b)).powi(2))
                .sum();
            (sum / (FRAME / 2) as f64 + 100.0).ln()
        })
        .collect();
    (0..raw.len())
        .map(|i| {
            let around = &raw[i.saturating_sub(1)..(i + 2).min(raw.len())];
            around.iter().sum::<f64>() / around.len() as f64
        })
        .collect()
}

/// Where `part` is in `whole`.
fn find(part: &[f64], whole: &[f64]) -> Option<usize> {
    let n = part.len() as f64;
    let mean = part.iter().sum::<f64>() / n;
    let part: Vec<f64> = part.iter().map(|v| v - mean).collect();
    let size = part.iter().map(|v| v * v).sum::<f64>().sqrt();
    // As good as constant: silence, or a tone.
    if size / n.sqrt() < 0.2 {
        return None;
    }
    let alike: Vec<f64> = whole
        .windows(part.len())
        .map(|w| {
            let (mut sum, mut squares, mut both) = (0.0, 0.0, 0.0);
            for (a, b) in part.iter().zip(w) {
                sum += b;
                squares += b * b;
                both += a * b;
            }
            both / (size * (squares - sum * sum / n).max(1e-9).sqrt())
        })
        .collect();
    let (place, best) = alike
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let other = alike
        .iter()
        .enumerate()
        .filter(|(i, _)| i.abs_diff(place) > 25)
        .map(|(_, v)| *v)
        .fold(0.0, f64::max);
    (best >= ALIKE && best - other >= CLEARLY).then_some(place)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Something like speech: loud and quiet in no order that repeats.
    pub fn babble(secs: usize) -> Vec<u8> {
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed >> 16) / 65536.0
        };
        let mut out = Vec::new();
        while out.len() < secs * SECOND {
            let height = if next() < 0.3 { 20.0 } else { 9000.0 * next() };
            for _ in 0..(800.0 + next() * 4000.0) as usize {
                out.extend((((next() - 0.5) * height) as i16).to_le_bytes());
            }
        }
        out.truncate(secs * SECOND);
        out
    }

    fn heard(sound: &[u8], from: f64, clock: f64, secs: f64) -> Ear {
        let mut ear = Ear::default();
        let start = (from * 16000.0) as usize * 2;
        for i in 0..(secs / 0.256) as usize {
            let at = i as f64 * 0.256;
            let begin = start + i * 8192;
            // Quieter, and its clock never quite right.
            let pcm = sound[begin..begin + 8192]
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|b| (i16::from_le_bytes(*b) / 2).to_le_bytes())
                .collect();
            let shake = if i % 2 == 0 { 0.03 } else { -0.03 };
            ear.hear(&LiveSound {
                at: clock + at + shake,
                pcm,
            });
        }
        ear
    }

    #[test]
    fn what_the_player_plays_is_found_in_the_feed() {
        let sound = babble(60);
        let feed = Feed::default();
        feed.add(&sound);
        let ear = heard(&sound, 21.37, 500.0, 9.0);
        let offset = feed.match_with(&ear).unwrap();
        assert!((offset - (500.0 - 21.37)).abs() < 0.08, "{offset}");
        assert!(!moved(offset, offset + 0.1));
        // Another stream is not.
        let other = babble(80)[SECOND * 65..].to_vec();
        assert_eq!(feed.match_with(&heard(&other, 0.0, 5.0, 9.0)), None);
        // Silence is everywhere.
        let silence = vec![0; SECOND * 12];
        assert_eq!(feed.match_with(&heard(&silence, 0.0, 5.0, 9.0)), None);
    }

    #[test]
    fn the_feed_is_read_from_any_moment_it_still_has() {
        let feed = Feed::default();
        feed.add(&babble(2));
        let mut sound = feed.from(1.85);
        assert!(matches!(sound.next(Duration::ZERO), Next::Chunk(c) if c.len() == CHUNK_BYTES));
        assert!(matches!(sound.next(Duration::ZERO), Next::Wait));
        for _ in 0..14 {
            feed.add(&vec![0; SECOND * 60]);
        }
        assert!(matches!(
            feed.from(1.0).next(Duration::ZERO),
            Next::End { ok: false }
        ));
        assert!(matches!(
            feed.from(700.0).next(Duration::ZERO),
            Next::Chunk(_)
        ));
    }

    #[test]
    fn a_player_that_jumps_is_heard_anew() {
        let sound = babble(30);
        let mut ear = heard(&sound, 0.0, 10.0, 9.0);
        assert!(ear.is_ready());
        ear.hear(&LiveSound {
            at: 60.0,
            pcm: vec![0; 8192],
        });
        assert!(!ear.is_ready());
    }
}
