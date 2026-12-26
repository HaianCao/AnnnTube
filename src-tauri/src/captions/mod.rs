//! Captions made while a video plays, from its sound, by a service an
//! extension connects to. The app takes the sound of what it plays anyway,
//! sends it a little ahead of the picture, puts the words into lines and
//! keeps them, so a stretch is made once.

mod cues;
mod live;
mod service;
mod session;
mod sound;
mod speech;
mod stretch;
mod voice;

/// Some sound of a live stream, and where the player was.
pub struct LiveSound {
    pub at: f64,
    pub pcm: Vec<u8>,
}
