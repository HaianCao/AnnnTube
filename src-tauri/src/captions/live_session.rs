//! Making captions of a live stream. It is read a second time, ahead of the
//! player (see `live`); where that cannot be done, from what the player plays.

use super::cues::Parts;
use super::live::{moved, Ear, Feed};
use super::session::{Captions, Control, Ended, Event, Held, Session, RETRIES};
use super::sound::{Source, CHUNK_BYTES, CHUNK_SECS};
use super::stretch::Stretch;
use super::LiveSound;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Finding the place of the player takes no longer, or cannot be done; and
/// how often it is looked at again.
const FIND_TIMEOUT: Duration = Duration::from_secs(25);
const FIND_AGAIN: Duration = Duration::from_secs(10);
/// Losing the player again within this time, so many times in a row, is as bad
/// as not finding it.
const LOST_SOON: Duration = Duration::from_secs(60);
const MOST_LOST: u32 = 5;

impl Session<'_> {
    /// Makes captions of a live stream. `heard` is what the player plays, by
    /// which its place is found in the stream that `open` reads.
    pub fn run_live(
        self,
        heard: Receiver<LiveSound>,
        open: &(dyn Fn() -> Result<Box<dyn Source>, String> + Sync),
    ) {
        let heard = &Mutex::new(heard);
        let mut found_before = false;
        let mut lost = 0;
        while !self.control.over() {
            self.control.lost.store(false, Ordering::Relaxed);
            let began = Instant::now();
            (self.tell)(Event::Working {
                from: Some(self.control.at()),
                to: None,
            });
            let feed = Feed::default();
            let done = AtomicBool::new(false);
            let ended = std::thread::scope(|threads| {
                threads.spawn(|| match open() {
                    Ok(mut sound) => {
                        feed.read(sound.as_mut(), &|| done.load(Ordering::Relaxed));
                    }
                    Err(_) => feed.end(),
                });
                let ended = self.find_player(heard, &feed).map(|offset| {
                    let control = self.control;
                    let (feed, done) = (&feed, &done);
                    threads.spawn(move || watch(control, heard, feed, offset, done));
                    let mut session = Session {
                        open_sound: &|from| Ok(Box::new(feed.from(from - offset))),
                        made: Captions::default(),
                        voiced: Parts::default(),
                        live: Some(Held::default()),
                        ..self
                    };
                    session.make()
                });
                done.store(true, Ordering::Relaxed);
                ended
            });
            match ended {
                Some(Some(error)) => {
                    (self.tell)(Event::Failed { error });
                    return;
                }
                Some(None) => {
                    found_before = true;
                    lost = if began.elapsed() < LOST_SOON {
                        lost + 1
                    } else {
                        0
                    };
                    if lost >= MOST_LOST {
                        break;
                    }
                }
                // The site may have hung up for a moment.
                None if found_before => found_before = false,
                None => break,
            }
        }
        if let Ok(heard) = heard.lock() {
            self.run_as_heard(&heard);
        };
    }

    /// Waits until the player is found in `feed`; what to add to its clock.
    fn find_player(&self, heard: &Mutex<Receiver<LiveSound>>, feed: &Feed) -> Option<f64> {
        let heard = heard.lock().ok()?;
        let mut ear = Ear::default();
        let mut listened = Duration::ZERO;
        let mut looked = Instant::now();
        while !self.control.over() && listened < FIND_TIMEOUT && !feed.is_over() {
            // Not counted while the player is paused.
            if let Ok(sound) = heard.recv_timeout(Duration::from_millis(200)) {
                listened += Duration::from_secs_f64(
                    sound.pcm.len() as f64 / CHUNK_BYTES as f64 * CHUNK_SECS,
                );
                ear.hear(&sound);
            }
            if ear.is_ready() && looked.elapsed() > Duration::from_millis(700) {
                looked = Instant::now();
                if let Some(offset) = feed.match_with(&ear) {
                    return Some(offset);
                }
            }
        }
        None
    }

    /// Makes captions of a live stream from what the player plays, as it is
    /// heard: they come late, but need nothing else.
    fn run_as_heard(mut self, sound: &Receiver<LiveSound>) {
        self.control.lost.store(false, Ordering::Relaxed);
        (self.tell)(self.everything());
        let mut failures = 0;
        while !self.control.over() {
            let Ok(first) = sound.recv_timeout(Duration::from_millis(200)) else {
                continue;
            };
            (self.tell)(Event::Working {
                from: Some(first.at),
                to: None,
            });
            let mut run = Stretch::new(first.at, f64::INFINITY, &self.plan.joining);
            run.live = true;
            let ended = run.run_live(&mut self, first, sound);
            (self.tell)(Event::Working {
                from: None,
                to: None,
            });
            if !self.made.source.is_empty() || !self.made.text.is_empty() {
                failures = 0;
                self.made = Captions::default();
            }
            let error = match ended {
                Ended::Enough | Ended::Sound | Ended::SoundEarly => continue,
                Ended::Broke(e) => match RETRIES.get(failures) {
                    Some(wait) => {
                        failures += 1;
                        self.control.rest(*wait);
                        // Not what was said meanwhile, or it would lag for good.
                        while sound.try_recv().is_ok() {}
                        continue;
                    }
                    None => e,
                },
                Ended::Refused(e) => e,
            };
            if !self.control.over() {
                (self.tell)(Event::Failed { error });
            }
            return;
        }
    }
}

/// Looks now and then whether the player is still where it was found.
fn watch(
    control: &Control,
    heard: &Mutex<Receiver<LiveSound>>,
    feed: &Feed,
    offset: f64,
    done: &AtomicBool,
) {
    let Ok(heard) = heard.lock() else {
        return;
    };
    let mut ear = Ear::default();
    let mut looked = Instant::now();
    let mut jumped = false;
    while !done.load(Ordering::Relaxed) {
        if let Ok(sound) = heard.recv_timeout(Duration::from_millis(200)) {
            jumped |= ear.hear(&sound);
        }
        if !ear.is_ready() || (!jumped && looked.elapsed() < FIND_AGAIN) {
            continue;
        }
        jumped = false;
        looked = Instant::now();
        if feed.match_with(&ear).is_some_and(|now| moved(offset, now)) {
            control.lost.store(true, Ordering::Relaxed);
            return;
        }
        ear.forget();
    }
}
