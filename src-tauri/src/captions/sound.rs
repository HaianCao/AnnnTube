//! The sound of a video as the caption services take it: 16 kHz, mono,
//! 16-bit, from any moment on.

use crate::utils::{ffmpeg_path, silent_cmd};
use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::time::Duration;

/// A tenth of a second.
pub const CHUNK_BYTES: usize = 3200;
pub const CHUNK_SECS: f64 = 0.1;
/// Read ahead by this much, then ffmpeg waits.
const CHUNKS_KEPT: usize = 100;
/// Players start about three segments before the end of a live stream; the
/// place they are at should be among what is read.
const LIVE_SEGMENTS_BACK: i32 = -8;

pub enum Next {
    Chunk(Vec<u8>),
    /// None yet: the video's own site is slow.
    Wait,
    /// The end; `ok` when ffmpeg had nothing to complain about.
    End {
        ok: bool,
    },
}

/// Where the sound comes from.
pub trait Source {
    fn next(&mut self, wait: Duration) -> Next;
}

pub struct Sound {
    child: Child,
    chunks: Receiver<Vec<u8>>,
}

impl Sound {
    /// `input` is an address of the app's own server, as the player has it.
    pub fn open(input: &str, from: f64) -> Result<Self, String> {
        let list = crate::server::playlist(input);
        let best = list.as_deref().and_then(crate::hls::best_streams);
        // The sound alone where the site has it apart.
        let best = best.map(|(picture, sound)| sound.unwrap_or(picture));
        // ffmpeg begins an HLS stream where a segment does, not where it is
        // told to, and the times inside may start anew half way.
        let list = match &best {
            Some(url) => crate::server::playlist(url),
            None => list,
        };
        let segment = list.and_then(|l| crate::hls::segment_start(&l, from));
        let (seek, skip) = match segment {
            Some(start) => (start + 0.05, (from - start).max(0.0)),
            None => (from, 0.0),
        };
        let seek = ["-ss".into(), format!("{seek:.2}")];
        Self::start(best.as_deref().unwrap_or(input), &seek, skip)
    }

    /// A live stream, from a little before its newest sound on.
    pub fn open_live(input: &str) -> Result<Self, String> {
        let list = crate::server::playlist(input);
        let best = list.as_deref().and_then(crate::hls::best_streams);
        let best = best.map(|(picture, sound)| sound.unwrap_or(picture));
        let back = ["-live_start_index".into(), LIVE_SEGMENTS_BACK.to_string()];
        let options = if list.is_some() { &back[..] } else { &[] };
        Self::start(best.as_deref().unwrap_or(input), options, 0.0)
    }

    /// The sound of `url`, but for its first `skip` seconds.
    fn start(url: &str, options: &[String], skip: f64) -> Result<Self, String> {
        let mut cmd = silent_cmd(ffmpeg_path());
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"])
            .args(options)
            .arg("-i")
            .arg(url)
            .args(["-map", "0:a:0", "-vn", "-ac", "1", "-ar", "16000"])
            .args(["-f", "s16le", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().map_err(|e| err!("ffmpeg.start", e = e))?;
        let mut out = child.stdout.take().ok_or("ffmpeg has no output")?;
        let (tx, chunks) = sync_channel(CHUNKS_KEPT);
        std::thread::spawn(move || {
            let skipped = (skip * 10.0 * CHUNK_BYTES as f64) as u64 & !1;
            if std::io::copy(&mut (&mut out).take(skipped), &mut std::io::sink()).is_err() {
                return;
            }
            loop {
                let mut buf = Vec::with_capacity(CHUNK_BYTES);
                let read = (&mut out).take(CHUNK_BYTES as u64).read_to_end(&mut buf);
                if read.is_err() || buf.is_empty() {
                    return;
                }
                // The last one may be short; half a sample would be noise.
                buf.truncate(buf.len() & !1);
                if tx.send(buf).is_err() {
                    return;
                }
            }
        });
        Ok(Self { child, chunks })
    }
}

impl Source for Sound {
    fn next(&mut self, wait: Duration) -> Next {
        match self.chunks.recv_timeout(wait) {
            Ok(chunk) => Next::Chunk(chunk),
            Err(RecvTimeoutError::Timeout) => Next::Wait,
            Err(RecvTimeoutError::Disconnected) => Next::End {
                ok: self.child.wait().is_ok_and(|s| s.success()),
            },
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
