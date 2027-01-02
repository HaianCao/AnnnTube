//! Making captions while a video plays: which stretch to do next, and what to
//! do when one broke off. A stretch itself is made in `stretch`.

use super::cues::{Cue, Parts};
use super::service::Plan;
use super::sound::Source;
use super::stretch::Stretch;
use crate::plugins::js::JsScript;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A new stretch starts once what is there ends this soon.
const START_WITHIN: f64 = 25.0;
/// Services speak no faster than anybody does, so a voice gets no further
/// ahead of the video than where it started: this far.
pub(super) const VOICE_LEAD: f64 = 6.0;
/// The player keeps the voice around where it is: this long behind.
const VOICE_BEHIND: f64 = 90.0;
/// A live stream cannot be read further than now, so the player is held back
/// until it is this far behind: whole sentences and the voice need that long.
const LIVE_LEAD: f64 = 6.5;
/// Not held back more than this in all: sites forget old sound soon.
const MOST_HELD: f64 = 25.0;
/// Changes when lines kept by an older version are not worth keeping.
const VERSION: u32 = 4;
/// Took a video whose sound broke off for one that is done up to its end.
const VERSION_DONE_TOO_FAR: u32 = 3;
/// The player tells where it is twice a second; silent for this long, it is gone.
const PLAYER_GONE: Duration = Duration::from_secs(90);
/// After a stretch that gave nothing.
const EMPTY_WAIT: Duration = Duration::from_secs(1);
/// Waits before trying again after the connection broke.
pub(super) const RETRIES: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(8),
];

/// The captions of one video by one service into one language.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Captions {
    version: u32,
    pub parts: Parts,
    /// As translated, and as spoken.
    pub text: Vec<Cue>,
    pub source: Vec<Cue>,
}

impl Default for Captions {
    fn default() -> Self {
        Self {
            version: VERSION,
            parts: Parts::default(),
            text: Vec::new(),
            source: Vec::new(),
        }
    }
}

impl Captions {
    /// Those kept as `json`, if this version still trusts them.
    pub fn read(json: &str) -> Option<Self> {
        let mut made: Self = serde_json::from_str(json).ok()?;
        if made.version == VERSION_DONE_TOO_FAR {
            // What follows the last line is listened to again.
            let lines = made.text.iter().chain(&made.source);
            let end = lines.map(|c| c.end).fold(0.0, f64::max);
            made.parts.keep(0.0, end);
            made.version = VERSION;
        }
        (made.version == VERSION).then_some(made)
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    /// Everything there is, in place of what was shown.
    All { text: Vec<Cue>, source: Vec<Cue> },
    /// Lines that are new or changed, known by their `start`. Whatever else
    /// starts from `from` up to `to` is out of date.
    Lines {
        from: f64,
        to: f64,
        text: Vec<Cue>,
        source: Vec<Cue>,
    },
    /// A piece of the voice, for `at` or as soon after as the last one ends:
    /// 16-bit mono PCM as base64.
    Voice { at: f64, rate: u32, pcm: String },
    /// Captions are being made from this moment on, or not right now. The
    /// voice from there up to `to` comes anew.
    Working { from: Option<f64>, to: Option<f64> },
    /// The player should pause this long, to stay behind a live stream.
    Hold { secs: f64 },
    /// It stopped for good.
    Failed { error: String },
}

struct Player {
    at: f64,
    /// 0 while unknown.
    length: f64,
    told: Instant,
}

/// What the player tells a session while it runs.
pub struct Control {
    stop: AtomicBool,
    history_cleared: AtomicBool,
    /// The place of the player in a live stream is no longer known.
    pub(super) lost: AtomicBool,
    player: Mutex<Player>,
}

impl Control {
    pub fn new(at: f64) -> Self {
        Self {
            stop: AtomicBool::new(false),
            history_cleared: AtomicBool::new(false),
            lost: AtomicBool::new(false),
            player: Mutex::new(Player {
                at,
                length: 0.0,
                told: Instant::now(),
            }),
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn history_cleared(&self) {
        self.history_cleared.store(true, Ordering::Relaxed);
    }

    /// Whether the user cleared the history since this began.
    pub fn history_is_cleared(&self) -> bool {
        self.history_cleared.load(Ordering::Relaxed)
    }

    pub fn tell(&self, at: f64, length: f64) {
        if let Ok(mut p) = self.player.lock() {
            if at.is_finite() && at >= 0.0 {
                p.at = at;
            }
            p.length = if length.is_finite() { length } else { 0.0 };
            p.told = Instant::now();
        }
    }

    pub fn at(&self) -> f64 {
        self.player.lock().map_or(0.0, |p| p.at)
    }

    pub(super) fn length(&self) -> f64 {
        self.player.lock().map_or(0.0, |p| p.length)
    }

    pub(super) fn over(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
            || self
                .player
                .lock()
                .map_or(true, |p| p.told.elapsed() > PLAYER_GONE)
    }

    /// Whether this run is over, though another may follow.
    pub(super) fn ends(&self) -> bool {
        self.lost.load(Ordering::Relaxed) || self.over()
    }

    /// Sleeps, but not past the end.
    pub(super) fn rest(&self, time: Duration) {
        let until = Instant::now() + time;
        while !self.ends() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// How a stretch ended.
#[derive(Debug, PartialEq)]
pub(super) enum Ended {
    /// Enough for now, or the user is elsewhere: look again.
    Enough,
    /// The sound is over.
    Sound,
    /// The sound ended long before the video does. ffmpeg also says so, without
    /// complaint, when the connection to the video's site is cut.
    SoundEarly,
    /// The connection or the sound broke off; worth another try.
    Broke(String),
    /// No use trying again.
    Refused(String),
}

type OpenSound<'a> = dyn Fn(f64) -> Result<Box<dyn Source>, String> + 'a;

pub struct Session<'a> {
    pub script: &'a JsScript,
    pub plan: &'a Plan,
    pub control: &'a Control,
    pub open_sound: &'a OpenSound<'a>,
    pub tell: &'a dyn Fn(Event),
    pub save: &'a dyn Fn(&Captions),
    pub made: Captions,
    /// Whether the voice is wanted too. It is not kept, so what has lines may
    /// have to be made again for it.
    pub voice: bool,
    /// Where the player has the voice.
    pub voiced: Parts,
    /// For a live stream: how the player was held back.
    pub live: Option<Held>,
    /// Some sound of the video came.
    pub heard: bool,
}

/// How a live player was held back.
#[derive(Default)]
pub struct Held {
    total: f64,
    until: Option<Instant>,
}

/// Where to go on making captions, if it is time to.
fn next_stretch(parts: &Parts, at: f64, length: f64) -> Option<f64> {
    let gap = parts.gap_from(at);
    let left = length <= 0.0 || gap < length - 1.0;
    (left && gap <= at + START_WITHIN).then_some(gap)
}

impl Session<'_> {
    /// Runs until the player stops it or goes away.
    pub fn run(mut self) {
        if let Some(error) = self.make() {
            (self.tell)(Event::Failed { error });
        }
    }

    /// Makes captions until this run ends, or gives up with a reason.
    pub(super) fn make(&mut self) -> Option<String> {
        (self.tell)(self.everything());
        let mut failures = 0;
        // Where the sound ended, for a video whose length is unknown or whose
        // sound is shorter. Not kept, as it may have been cut off there.
        let mut sound_end = 0.0;
        while !self.control.ends() {
            let (at, mut length) = (self.control.at(), self.control.length());
            if sound_end > 0.0 && (length <= 0.0 || sound_end < length) {
                length = sound_end;
            }
            self.voiced.keep(at - VOICE_BEHIND, f64::INFINITY);
            let Some(gap) = next_stretch(self.there(), at, length) else {
                self.control.rest(Duration::from_millis(300));
                continue;
            };
            let from = if self.voice {
                gap.max(at + VOICE_LEAD)
            } else {
                gap
            };
            // The last seconds, too short for a voice.
            if length > 0.0 && from >= length - 1.0 {
                self.control.rest(Duration::from_millis(300));
                continue;
            }
            let limit = self.there().next_start(from);
            (self.tell)(Event::Working {
                from: Some(gap),
                to: limit,
            });
            let (ended, reached) = self.stretch(from, limit.unwrap_or(f64::INFINITY));
            let progress = reached.is_some();
            if progress {
                (self.save)(&self.made);
            }
            // The same last moment may come again and again.
            if reached.is_some_and(|to| to >= from + 1.0) {
                failures = 0;
            }
            if ended == Ended::Sound {
                sound_end = reached.unwrap_or(from);
            }
            (self.tell)(self.everything());
            (self.tell)(Event::Working {
                from: None,
                to: None,
            });
            let error = match ended {
                Ended::Enough | Ended::Sound => {
                    // Skipping about must not open a connection each time.
                    if !progress {
                        self.control.rest(EMPTY_WAIT);
                    }
                    continue;
                }
                Ended::SoundEarly => {
                    match RETRIES.get(failures) {
                        Some(wait) => {
                            failures += 1;
                            self.control.rest(*wait);
                        }
                        // It ends there each time.
                        None => sound_end = reached.unwrap_or(from),
                    }
                    continue;
                }
                Ended::Broke(e) => match RETRIES.get(failures) {
                    Some(wait) => {
                        failures += 1;
                        self.control.rest(*wait);
                        continue;
                    }
                    None => e,
                },
                Ended::Refused(e) => e,
            };
            return (!self.control.ends()).then_some(error);
        }
        None
    }

    /// Asks the player to wait, when a live stream has no sound yet that is
    /// far enough ahead. `pos` is how far there is some.
    pub(super) fn hold(&mut self, pos: f64) {
        let secs = LIVE_LEAD - (pos - self.control.at());
        let Some(held) = &mut self.live else {
            return;
        };
        let waiting = held.until.is_some_and(|t| Instant::now() < t);
        if waiting || secs < 0.3 || held.total + secs > MOST_HELD {
            return;
        }
        held.total += secs;
        // The player tells where it is only now and then.
        held.until = Some(Instant::now() + Duration::from_secs_f64(secs + 1.5));
        (self.tell)(Event::Hold { secs });
    }

    /// What needs no making.
    pub(super) fn there(&self) -> &Parts {
        if self.voice {
            &self.voiced
        } else {
            &self.made.parts
        }
    }

    pub(super) fn everything(&self) -> Event {
        Event::All {
            text: self.made.text.clone(),
            source: self.made.source.clone(),
        }
    }

    /// Makes captions from `from` on, and notes how far they reach; None when
    /// there are none.
    fn stretch(&mut self, from: f64, limit: f64) -> (Ended, Option<f64>) {
        let mut run = Stretch::new(from, limit, &self.plan.joining);
        let (ended, whole) = run.run(self, from);
        self.heard |= run.heard;
        let from = run.from;
        let length = self.control.length();
        let to = match ended {
            Ended::Sound => run.pos.max(length),
            _ if whole => run.pos,
            // The last words said had not come yet.
            _ => run.pos - self.plan.lag.text - 1.0,
        }
        .min(limit);
        self.made.parts.add(from, to);
        if self.voice {
            self.voiced.add(from, to);
        }
        // What came after that is made again.
        let made = &mut self.made;
        for cues in [&mut made.text, &mut made.source] {
            cues.retain(|c| made.parts.has(c.start));
            // Nothing is added to them any more.
            for cue in cues {
                cue.open = false;
            }
        }
        (ended, (to > from).then_some(to))
    }
}
