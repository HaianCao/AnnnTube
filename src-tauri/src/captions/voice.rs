//! Where the voice of a service goes. It comes as one stream that goes on
//! through the pauses, in pieces that arrive now sooner, now later; laid down
//! as they arrive it would stammer, so each follows the one before.

/// Pieces may arrive this much late before the stream is taken for broken off.
const HOLE: f64 = 1.0;
/// Behind by this much, pauses are left out until it is not.
const BEHIND: f64 = 0.3;
/// Nobody speaks in a piece more silent than this.
const SILENCE: f64 = 60.0;

#[derive(Default)]
pub struct Voice {
    /// Where the last piece ends.
    end: Option<f64>,
}

impl Voice {
    /// The place of a piece that by its arrival belongs `at`; None to leave
    /// it out.
    pub fn place(&mut self, at: f64, rate: u32, pcm: &[u8]) -> Option<f64> {
        let start = match self.end {
            Some(end) if at - end < HOLE => {
                if end - at > BEHIND && is_silent(pcm) {
                    return None;
                }
                end
            }
            _ => at,
        };
        self.end = Some(start + pcm.len() as f64 / 2.0 / f64::from(rate));
        Some(start)
    }
}

fn is_silent(pcm: &[u8]) -> bool {
    let samples = pcm.as_chunks::<2>().0;
    let sum: f64 = samples
        .iter()
        .map(|b| f64::from(i16::from_le_bytes(*b)).powi(2))
        .sum();
    sum <= SILENCE * SILENCE * samples.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_that_arrive_unevenly_follow_each_other() {
        let loud: Vec<u8> = [0, 16].repeat(6000);
        let mut v = Voice::default();
        let mut place = |at: f64, pcm: &[u8]| v.place(at, 24000, pcm);
        assert_eq!(place(10.0, &loud), Some(10.0));
        assert_eq!(place(10.4, &loud), Some(10.25), "late");
        assert_eq!(place(10.4, &loud), Some(10.5), "early");
        // A hole is a hole.
        assert_eq!(place(12.0, &loud), Some(12.0));
        // What piled up is said whole; the pauses after it make up for it.
        for i in 1..4 {
            assert_eq!(place(12.0, &loud), Some(12.0 + f64::from(i) * 0.25));
        }
        let silent = vec![0; 12000];
        assert_eq!(place(12.25, &silent), None);
        assert_eq!(place(12.5, &silent), None);
        assert_eq!(place(12.75, &silent), Some(13.0));
        assert_eq!(place(13.0, &loud), Some(13.25));
    }
}
