//! Where in the sound somebody starts to speak again after a pause. The words
//! of a service come later than they were said, by a time that changes from
//! one sentence to the next; a sentence starts at such a place.

/// 20 ms of 16 kHz sound, in samples.
const FRAME: usize = 320;
const FRAME_SECS: f64 = 0.02;
/// This many quiet frames are a pause, this many loud ones speech.
const PAUSE: u32 = 10;
const SPEECH: u32 = 3;
/// How far a sentence may be moved, back and on, in seconds.
const BACK: f64 = 1.5;
const ON: f64 = 1.0;
const KEPT: usize = 200;

#[derive(Default)]
pub struct Speech {
    starts: Vec<f64>,
    rest: Vec<f64>,
    quiet: u32,
    loud: u32,
    /// The loudness of silence and of speech lately.
    floor: Option<f64>,
    peak: f64,
}

impl Speech {
    /// Takes in 16-bit sound that begins at `at`.
    pub fn hear(&mut self, at: f64, pcm: &[u8]) {
        let mut at = at - self.rest.len() as f64 / FRAME as f64 * FRAME_SECS;
        self.rest.extend(
            pcm.as_chunks::<2>()
                .0
                .iter()
                .map(|b| f64::from(i16::from_le_bytes(*b))),
        );
        let samples = std::mem::take(&mut self.rest);
        let (frames, rest) = samples.as_chunks::<FRAME>();
        self.rest = rest.to_vec();
        for frame in frames {
            let loudness = (frame.iter().map(|s| s * s).sum::<f64>() / FRAME as f64).sqrt();
            self.frame(at, loudness);
            at += FRAME_SECS;
        }
    }

    fn frame(&mut self, at: f64, loudness: f64) {
        let floor = self
            .floor
            .map_or(loudness + 1.0, |f| (f * 1.004 + 0.05).min(loudness + 1.0));
        self.floor = Some(floor);
        self.peak = (self.peak * 0.9985).max(loudness).max(floor);
        let line = (floor * 3.0)
            .max(floor + (self.peak - floor) * 0.08)
            .max(40.0);
        if loudness > line {
            self.loud += 1;
            if self.loud == SPEECH {
                if self.quiet >= PAUSE {
                    self.starts.push(at - f64::from(SPEECH - 1) * FRAME_SECS);
                    if self.starts.len() > KEPT {
                        self.starts.remove(0);
                    }
                }
                self.quiet = 0;
            }
        } else {
            // A click is no speech.
            self.quiet += 1 + if self.loud < SPEECH { self.loud } else { 0 };
            self.loud = 0;
        }
    }

    /// Where a sentence that seems to start at `at` does.
    pub fn start_near(&self, at: f64) -> f64 {
        self.starts
            .iter()
            .copied()
            .filter(|s| (at - BACK..=at + ON).contains(s))
            .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
            .unwrap_or(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(secs: f64, height: f64) -> Vec<u8> {
        (0..(secs * 16000.0) as usize)
            .flat_map(|i| (((i as f64 * 0.12).sin() * height) as i16).to_le_bytes())
            .collect()
    }

    #[test]
    fn a_sentence_moves_to_where_speech_starts_again() {
        let sound = [
            tone(2.0, 6000.0),
            tone(0.5, 30.0),
            tone(2.0, 6000.0),
            // Too short to be the end of anything.
            tone(0.1, 30.0),
            tone(2.0, 5000.0),
        ]
        .concat();
        let mut speech = Speech::default();
        for (i, chunk) in sound.chunks(3210).enumerate() {
            speech.hear(10.0 + i as f64 * 3210.0 / 32000.0, chunk);
        }
        assert!((speech.start_near(13.2) - 12.5).abs() < 0.06);
        assert!((speech.start_near(11.7) - 12.5).abs() < 0.06);
        assert_eq!(speech.start_near(14.8), 14.8, "nothing near");
    }
}
