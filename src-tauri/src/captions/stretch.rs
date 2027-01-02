//! One connection to the service: sending it the sound of a stretch, and
//! turning what it says into lines and voice.

use super::cues::{merge, Lines};
use super::service::{Heard, Said, Service};
use super::session::{Ended, Event, Session, VOICE_LEAD};
use super::sound::{Next, Source, CHUNK_BYTES, CHUNK_SECS};
use super::speech::Speech;
use super::voice::Voice;
use super::LiveSound;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How far ahead of what is playing captions are made, in seconds. More would
/// send sound the user may never play.
const AHEAD: f64 = 60.0;
/// With less than this left before the player is there, a voice would come too
/// late, and starts further on.
const VOICE_LEAST: f64 = 4.0;
/// While captions are being made, they are kept each time this much is new.
const KEEP_EVERY: f64 = 60.0;
/// Playing this far past what was sent means the user jumped ahead.
const JUMP: f64 = 10.0;
/// Paused with enough made: the service is let go after this.
const IDLE: Duration = Duration::from_secs(20);
const READY_TIMEOUT: Duration = Duration::from_secs(20);
const SOUND_TIMEOUT: Duration = Duration::from_secs(30);
/// At the end: how long words may take, and how much silence brings them out.
const LAST_WORDS: Duration = Duration::from_secs(10);
const LAST_PAUSE: Duration = Duration::from_secs(3);
const END_SILENCE: f64 = 2.0;
/// A live voice waits this long, so that pieces arriving late leave no hole.
const LIVE_VOICE_WAIT: f64 = 1.2;
/// Live lines stay a little, as the next words come when they are said.
const LIVE_HOLD: f64 = 2.0;
/// A live stream with no sound for this long is paused: the service is let go.
const LIVE_QUIET: Duration = Duration::from_secs(20);

pub(super) struct Stretch {
    pub from: f64,
    /// How much of the sound was sent, as a moment of the video.
    pub pos: f64,
    /// Where captions made before begin.
    limit: f64,
    /// Made from what the player plays, as it is heard.
    pub live: bool,
    text: Lines,
    source: Lines,
    speech: Speech,
    voice: Voice,
    /// Some sound came.
    pub heard: bool,
    /// Up to here, lines of an earlier time have made way.
    cleared: f64,
}

impl Stretch {
    pub fn new(from: f64, limit: f64, joining: &[String]) -> Self {
        Self {
            from,
            pos: from,
            limit,
            live: false,
            text: Lines::new(joining),
            source: Lines::new(joining),
            speech: Speech::default(),
            voice: Voice::default(),
            heard: false,
            cleared: from,
        }
    }

    /// How it ended, and whether every word sent was heard back.
    pub fn run(&mut self, s: &mut Session<'_>, from: f64) -> (Ended, bool) {
        let mut sound = match (s.open_sound)(from) {
            Ok(sound) => sound,
            Err(e) => return (Ended::Refused(e), false),
        };
        let mut service = match Service::connect(s.script, s.plan) {
            Ok(service) => service,
            Err(e) => return (Ended::Broke(e), false),
        };
        if let Err(ended) = Self::wait_ready(s, &mut service) {
            return (ended, false);
        }
        let ended = match self.send_all(s, &mut service, sound.as_mut()) {
            Ok(ended) => ended,
            Err(ended) => return (ended, false),
        };
        drop(sound);
        // The user is elsewhere: no waiting for the last words.
        let here = !s.control.ends() && !self.jumped(s, self.from);
        let whole = here && self.last_words(s, &mut service).is_ok();
        service.close();
        (ended, whole)
    }

    /// Whether the user went where this stretch is of no use. Being before it
    /// is fine while all up to it is made.
    fn jumped(&self, s: &Session<'_>, from: f64) -> bool {
        let at = s.control.at();
        let lead = if s.voice { VOICE_LEAD } else { 0.0 };
        (at < from - lead - 2.0 && s.there().gap_from(at) < from)
            || at
                > self.pos
                    + if s.voice {
                        1.0 - s.plan.lag.voice
                    } else {
                        JUMP
                    }
    }

    fn wait_ready(s: &Session<'_>, service: &mut Service<'_>) -> Result<(), Ended> {
        let since = Instant::now();
        loop {
            if s.control.ends() {
                return Err(Ended::Enough);
            }
            if since.elapsed() > READY_TIMEOUT {
                return Err(Ended::Broke(err!("captions.offline")));
            }
            match service.hear().map_err(Ended::Refused)? {
                Heard::Closed(reason) => {
                    // Before any sound: a wrong key, or nothing left to use.
                    return Err(match reason {
                        Some(r) => Ended::Refused(err!("captions.refused", detail = r)),
                        None => Ended::Broke(err!("captions.offline")),
                    });
                }
                Heard::Said(said) => {
                    if let Some(e) = said.error {
                        return Err(Ended::Refused(err!("captions.refused", detail = e)));
                    }
                    if said.ready {
                        return Ok(());
                    }
                }
                Heard::Nothing => {}
            }
        }
    }

    /// Sends sound until there is enough. Err when the connection broke.
    fn send_all(
        &mut self,
        s: &mut Session<'_>,
        service: &mut Service<'_>,
        sound: &mut dyn Source,
    ) -> Result<Ended, Ended> {
        let pace = Self::pace(s);
        if let Some(ended) = self.skip_ahead(s, sound) {
            return Ok(ended);
        }
        let from = self.from;
        let mut due = Instant::now();
        let mut enough_since: Option<Instant> = None;
        let mut sound_at = Instant::now();
        let mut kept = from;
        loop {
            let at = s.control.at();
            if s.control.ends() || self.jumped(s, from) || self.pos >= self.limit {
                return Ok(Ended::Enough);
            }
            let now = Instant::now();
            if self.pos >= at + AHEAD {
                if enough_since.get_or_insert(now).elapsed() > IDLE {
                    return Ok(Ended::Enough);
                }
                sound_at = now;
            } else if now >= due {
                enough_since = None;
                match sound.next(Duration::from_millis(20)) {
                    Next::Chunk(pcm) => {
                        service.send_sound(&pcm).map_err(Ended::Broke)?;
                        self.heard = true;
                        self.speech.hear(self.pos, &pcm);
                        self.pos += pcm.len() as f64 / CHUNK_BYTES as f64 * CHUNK_SECS;
                        // Catches up after a short wait, but not a long one.
                        due = (due + pace).max(now.checked_sub(pace * 4).unwrap_or(now));
                        sound_at = now;
                    }
                    Next::Wait if sound_at.elapsed() > SOUND_TIMEOUT => {
                        return Err(Ended::Broke(err!("captions.noSound")));
                    }
                    Next::Wait => s.hold(self.pos),
                    Next::End { ok } => return self.sound_over(s, ok, from),
                }
            }
            if self.pos >= kept + KEEP_EVERY {
                kept = self.pos;
                s.made.parts.add(from, self.pos - s.plan.lag.text - 1.0);
                (s.save)(&s.made);
            }
            if self.hear(s, service)? {
                // A service that ends each connection at once is of no use.
                if self.pos < from + s.plan.lag.text + 1.0 {
                    return Err(Ended::Broke(err!("captions.offline")));
                }
                return Ok(Ended::Enough);
            }
        }
    }

    /// How long a chunk takes to send. A voice is made no faster than it is
    /// spoken, so its sound need not be either.
    fn pace(s: &Session<'_>) -> Duration {
        Duration::from_secs_f64(CHUNK_SECS / if s.voice { 1.0 } else { s.plan.speed })
    }

    /// Connecting took its time: a voice starts where it can still be in time.
    fn skip_ahead(&mut self, s: &mut Session<'_>, sound: &mut dyn Source) -> Option<Ended> {
        let since = Instant::now();
        while s.voice && self.pos < s.control.at() + VOICE_LEAST {
            if s.control.ends() || since.elapsed() > SOUND_TIMEOUT {
                return Some(Ended::Enough);
            }
            match sound.next(Duration::from_millis(20)) {
                Next::Chunk(pcm) => {
                    self.pos += pcm.len() as f64 / CHUNK_BYTES as f64 * CHUNK_SECS;
                }
                Next::Wait => s.hold(self.pos),
                Next::End { .. } => {
                    // What was passed over has no lines.
                    self.from = self.pos;
                    return Some(self.at_end(s));
                }
            }
        }
        self.from = self.pos;
        self.cleared = self.pos;
        None
    }

    /// Whether the sound ended with the video or before it.
    fn at_end(&self, s: &Session<'_>) -> Ended {
        if s.live.is_none() && s.control.length() - self.pos >= 5.0 {
            Ended::SoundEarly
        } else {
            Ended::Sound
        }
    }

    fn sound_over(&self, s: &Session<'_>, ok: bool, from: f64) -> Result<Ended, Ended> {
        if s.live.is_some() {
            s.control.lost.store(true, Ordering::Relaxed);
            return Ok(Ended::Enough);
        }
        let ended = self.at_end(s);
        if ok || ended == Ended::Sound {
            return Ok(ended);
        }
        let error = err!("captions.noSound");
        // Nothing at all, and never before: the video has none to give.
        // Otherwise the network may be gone for a moment.
        Err(if self.pos <= from && !s.heard {
            Ended::Refused(error)
        } else {
            Ended::Broke(error)
        })
    }

    /// Takes in what the service says now; true when it is about to close.
    fn hear(&mut self, s: &mut Session<'_>, service: &mut Service<'_>) -> Result<bool, Ended> {
        match service.hear().map_err(Ended::Refused)? {
            Heard::Nothing => {
                self.take(s, Said::default());
                Ok(false)
            }
            Heard::Closed(reason) => Err(Ended::Broke(match reason {
                Some(r) => err!("captions.refused", detail = r),
                None => err!("captions.offline"),
            })),
            Heard::Said(said) => {
                if let Some(e) = said.error {
                    return Err(Ended::Broke(err!("captions.refused", detail = e)));
                }
                let closing = said.closing;
                self.take(s, said);
                Ok(closing)
            }
        }
    }

    fn take(&mut self, s: &mut Session<'_>, said: Said) {
        let (lag, source_lag, voice_lag) = if self.live {
            // Shown as they come: when they were said is over already.
            (0.0, 0.0, -LIVE_VOICE_WAIT)
        } else {
            (s.plan.lag.text, s.plan.lag.source, s.plan.lag.voice)
        };
        let (from, live, speech) = (self.from, self.live, &self.speech);
        let place = |at: f64| {
            if live {
                at
            } else {
                speech.start_near(at).max(from)
            }
        };
        let add = |lines: &mut Lines, words: Option<String>, lag: f64| {
            let at = (self.pos - lag).max(from);
            let mut changed = match words {
                Some(w) => lines.push(at, &w, &place),
                None => lines.pause(at).into_iter().collect(),
            };
            if let Some(last) = changed.last_mut().filter(|_| live) {
                last.end += LIVE_HOLD;
            }
            changed
        };
        let text = add(&mut self.text, said.text, lag);
        let source = add(&mut self.source, said.source, source_lag);
        if let Some(rate) = s.plan.voice_rate.filter(|_| s.voice) {
            for pcm in said.voice {
                let Ok(sound) = crate::plugins::jsutil::base64_decode(&pcm) else {
                    continue;
                };
                if let Some(at) = self.voice.place(self.pos - voice_lag, rate, &sound) {
                    (s.tell)(Event::Voice { at, rate, pcm });
                }
            }
        }
        if text.is_empty() && source.is_empty() {
            return;
        }
        let start = self.cleared;
        let last = text.iter().chain(&source).map(|c| c.start);
        self.cleared = last.fold(start, |a, b| a.max(b + 0.01));
        for (made, new) in [(&mut s.made.text, &text), (&mut s.made.source, &source)] {
            made.retain(|c| c.start < start || c.start >= self.cleared);
            merge(made, new);
        }
        (s.tell)(Event::Lines {
            from: start,
            to: self.cleared,
            text,
            source,
        });
    }

    /// One connection of a live stream.
    pub fn run_live(
        &mut self,
        s: &mut Session<'_>,
        first: LiveSound,
        sound: &Receiver<LiveSound>,
    ) -> Ended {
        let mut service = match Service::connect(s.script, s.plan) {
            Ok(service) => service,
            Err(e) => return Ended::Broke(e),
        };
        if let Err(ended) = Self::wait_ready(s, &mut service) {
            return ended;
        }
        let mut next = Some(first);
        let mut heard = Instant::now();
        let ended = loop {
            if s.control.ends() || heard.elapsed() > LIVE_QUIET {
                break Ended::Enough;
            }
            if let Some(LiveSound { at, pcm }) = next.take() {
                heard = Instant::now();
                self.pos = at + pcm.len() as f64 / CHUNK_BYTES as f64 * CHUNK_SECS;
                if let Err(e) = service.send_sound(&pcm) {
                    break Ended::Broke(e);
                }
            }
            match self.hear(s, &mut service) {
                Ok(false) => {}
                Ok(true) if self.pos < self.from + s.plan.lag.text + 1.0 => {
                    break Ended::Broke(err!("captions.offline"));
                }
                Ok(true) => break Ended::Enough,
                Err(ended) => break ended,
            }
            next = match sound.recv_timeout(Duration::from_millis(10)) {
                Ok(sound) => Some(sound),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break Ended::Enough,
            };
        };
        service.close();
        ended
    }

    /// Brings out the words still on their way: services give the last ones
    /// only after a silence.
    fn last_words(&mut self, s: &mut Session<'_>, service: &mut Service<'_>) -> Result<(), Ended> {
        let end = self.pos;
        let pace = Self::pace(s);
        let silence = [0u8; CHUNK_BYTES];
        let mut result = Ok(());
        let mut left = (END_SILENCE / CHUNK_SECS) as u32;
        let began = Instant::now();
        let mut quiet = Instant::now();
        let mut due = Instant::now();
        while began.elapsed() < LAST_WORDS && quiet.elapsed() < LAST_PAUSE && !s.control.ends() {
            if left > 0 && Instant::now() >= due {
                if service.send_sound(&silence).is_err() {
                    break;
                }
                due += pace;
                left -= 1;
                quiet = Instant::now();
                if left == 0 {
                    let _ = service.send_end();
                }
            }
            // Still as if the sound went on, but no line starts past its end.
            self.pos = (end + began.elapsed().as_secs_f64() * CHUNK_SECS / pace.as_secs_f64())
                .min(end + s.plan.lag.text);
            let lines = s.made.text.len() + s.made.source.len();
            match self.hear(s, service) {
                Ok(_) => {}
                Err(e) => {
                    // Closing after the end is what it should do.
                    if left > 0 {
                        result = Err(e);
                    }
                    break;
                }
            }
            if s.made.text.len() + s.made.source.len() != lines {
                quiet = Instant::now();
            }
        }
        self.pos = end;
        result
    }
}
