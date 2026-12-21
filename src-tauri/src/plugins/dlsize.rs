//! How big a download is going to be and how far it got, read from what
//! yt-dlp and ffmpeg print, and whether the disk has room for it.

use super::download::DISK_RESERVE;
use serde_json::Value;

/// yt-dlp prints the sizes of what it is about to download on lines that
/// start with these (see `PRINT_SIZES`).
pub const SIZE_LINE: &str = "ANNNSIZE ";
pub const PARTS_LINE: &str = "ANNNPARTS ";

/// `--print` templates for yt-dlp, run before it downloads: the size of the
/// chosen format, and of each stream when it downloads video and audio apart
/// and joins them (`NA` when there are none).
pub const PRINT_SIZES: [&str; 2] = [
    "before_dl:ANNNSIZE %(.{filesize,filesize_approx,tbr,duration})j",
    "before_dl:ANNNPARTS %(requested_formats.:.{filesize,filesize_approx,tbr})j",
];

/// Room kept on top of an estimate, which can be off by some percent.
const ESTIMATE_MARGIN: f64 = 1.10;

/// A byte count as yt-dlp prints one: `12.34MiB`, `~ 812.40MiB`, `950B`.
pub fn parse_size(text: &str) -> Option<u64> {
    let t = text.trim().trim_start_matches('~').trim();
    let unit_at = t.find(|c: char| c.is_ascii_alphabetic())?;
    let number: f64 = t[..unit_at].trim().parse().ok()?;
    let scale = match &t[unit_at..] {
        "B" => 1.0,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        "KB" | "kB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => return None,
    };
    (number >= 0.0).then_some((number * scale) as u64)
}

/// `03`, `01:02` or `1:02:03` as seconds.
fn parse_clock(text: &str) -> Option<u64> {
    text.split(':').try_fold(0u64, |acc, part| {
        Some(acc * 60 + part.trim().parse::<u64>().ok()?)
    })
}

/// One progress line of yt-dlp, for the file it is downloading now.
#[derive(Debug, Clone, PartialEq)]
pub struct LineProgress {
    pub percent: f64,
    pub total: Option<u64>,
    pub speed: Option<u64>,
    pub eta: Option<u64>,
}

/// `[download]  42.5% of ~  12.34MiB at    2.10MiB/s ETA 00:03 (frag 3/20)`.
pub fn parse_progress(line: &str) -> Option<LineProgress> {
    let rest = line.trim().strip_prefix("[download]")?.trim_start();
    let pct_at = rest.find('%')?;
    let percent = rest[..pct_at].trim().parse::<f64>().ok()?.clamp(0.0, 100.0);
    let after = &rest[pct_at + 1..];
    let total = after.trim_start().strip_prefix("of").and_then(|t| {
        let t = t.trim_start();
        let t = t.strip_prefix('~').map(str::trim_start).unwrap_or(t);
        parse_size(t.split_whitespace().next()?)
    });
    let speed = after
        .split_whitespace()
        .skip_while(|w| *w != "at")
        .nth(1)
        .and_then(|s| parse_size(s.strip_suffix("/s")?));
    let eta = after
        .split_whitespace()
        .skip_while(|w| *w != "ETA")
        .nth(1)
        .and_then(parse_clock);
    Some(LineProgress {
        percent,
        total,
        speed,
        eta,
    })
}

/// The bytes of one stream: its size, its estimated size, or its bitrate
/// (kbit/s) times the video's length.
fn stream_bytes(v: &Value, duration: Option<f64>) -> Option<u64> {
    let num = |k: &str| v.get(k).and_then(Value::as_f64).filter(|n| *n > 0.0);
    num("filesize")
        .or_else(|| num("filesize_approx"))
        .or_else(|| Some(num("tbr")? * 125.0 * duration.filter(|d| *d > 0.0)?))
        .map(|b| b as u64)
}

/// What yt-dlp is going to write: the size of each file it downloads, in
/// order, and whether it joins them into one afterwards.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub parts: Vec<u64>,
    pub merged: bool,
}

impl Plan {
    pub fn total(&self) -> u64 {
        self.parts.iter().sum()
    }

    /// The most the download takes on the disk at once: joining writes the
    /// whole video again before the parts are deleted.
    pub fn needed(&self) -> u64 {
        needed(self.total(), self.merged)
    }
}

/// Reads the `SIZE_LINE` and `PARTS_LINE` values; `None` when a size is not
/// known for every file.
pub fn plan_from(size: &str, parts: Option<&str>) -> Option<Plan> {
    let top: Value = serde_json::from_str(size.trim()).ok()?;
    let duration = top.get("duration").and_then(Value::as_f64);
    let streams: Option<Vec<Value>> = parts
        .and_then(|p| serde_json::from_str::<Value>(p.trim()).ok())
        .and_then(|v| v.as_array().cloned())
        .filter(|a| !a.is_empty());
    match streams {
        Some(list) => Some(Plan {
            parts: list
                .iter()
                .map(|s| stream_bytes(s, duration))
                .collect::<Option<Vec<_>>>()?,
            merged: list.len() > 1,
        }),
        None => Some(Plan {
            parts: vec![stream_bytes(&top, duration)?],
            merged: false,
        }),
    }
}

/// The most a download of about `total` bytes takes on the disk at once,
/// with room for the estimate to be short.
pub fn needed(total: u64, merged: bool) -> u64 {
    let peak = if merged { total * 2 } else { total };
    (peak as f64 * ESTIMATE_MARGIN) as u64
}

/// Whether a disk with `free` bytes, after `written` of the download's bytes
/// are on it already, has room for the rest of `needed` and still keeps
/// `DISK_RESERVE` free. A disk the system cannot measure is let through.
pub fn has_room_for(free: Option<u64>, written: u64, needed: u64) -> bool {
    match free {
        Some(free) => free > needed.saturating_sub(written) + DISK_RESERVE,
        None => true,
    }
}

/// ffmpeg reports what it wrote in steps of this much.
const FFMPEG_STEP: u64 = 8 << 20;

/// The size of a file ffmpeg is copying, from the `written` bytes it reported
/// at `percent` of the video's length: one to show (from 5%), and one never
/// short to check the disk with, once enough is written for the steps ffmpeg
/// reports in to matter little.
pub fn ffmpeg_estimate(written: u64, percent: f64) -> (Option<u64>, Option<u64>) {
    let scale = |bytes: u64| (bytes as f64 * 100.0 / percent) as u64;
    let shown = (percent >= 5.0 && written > 0).then(|| scale(written + FFMPEG_STEP / 2));
    let upper =
        (percent >= 2.0 && written >= 8 * FFMPEG_STEP).then(|| scale(written + FFMPEG_STEP));
    (shown, upper)
}

/// Where a download stands, over all the files it writes.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub percent: f64,
    pub written: u64,
    pub total: Option<u64>,
    pub speed: Option<u64>,
    pub eta: Option<u64>,
}

impl Snapshot {
    pub fn json(&self) -> Value {
        serde_json::json!({
            "downloaded": self.written,
            "total": self.total,
            "speed": self.speed,
            "eta": self.eta,
        })
    }
}

/// Adds up yt-dlp's progress lines, which start again from 0% for each file
/// (video, then audio), into the progress of the whole download.
#[derive(Debug, Default)]
pub struct Tracker {
    pub plan: Option<Plan>,
    file: usize,
    last_percent: f64,
    file_total: Option<u64>,
    done_before: u64,
}

impl Tracker {
    pub fn new(plan: Option<Plan>) -> Self {
        Tracker {
            plan,
            ..Default::default()
        }
    }

    pub fn update(&mut self, p: &LineProgress) -> Snapshot {
        // Back near 0% after reaching the end: the next file has begun.
        if p.percent + 1.0 < self.last_percent && self.last_percent >= 99.0 {
            self.done_before += self.file_total.unwrap_or(0);
            self.file += 1;
        }
        self.last_percent = p.percent;
        let planned = self
            .plan
            .as_ref()
            .and_then(|pl| pl.parts.get(self.file).copied());
        self.file_total = p.total.or(planned).or(self.file_total);
        let written =
            self.done_before + (self.file_total.unwrap_or(0) as f64 * p.percent / 100.0) as u64;
        let total = match &self.plan {
            Some(pl) => Some(pl.total().max(written)),
            None => self.file_total.map(|t| self.done_before + t),
        };
        let percent = match total {
            Some(t) if t > 0 => (written as f64 / t as f64 * 100.0).min(100.0),
            _ => p.percent,
        };
        let eta = match (total, p.speed) {
            (Some(t), Some(s)) if s > 0 => Some(t.saturating_sub(written) / s),
            _ => p.eta,
        };
        Snapshot {
            percent,
            written,
            total,
            speed: p.speed,
            eta,
        }
    }

    /// Whether the files of this download are joined at the end.
    pub fn merged(&self) -> bool {
        self.plan.as_ref().is_some_and(|p| p.merged) || self.file > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    #[test]
    fn sizes_and_progress_lines_are_read() {
        assert_eq!(parse_size("12.5MiB"), Some(12 * MIB + MIB / 2));
        assert_eq!(parse_size("~ 1.00GiB"), Some(1 << 30));
        assert_eq!(parse_size("950B"), Some(950));
        assert_eq!(parse_size("Unknown"), None);
        assert_eq!(
            parse_progress(
                "[download]  42.5% of ~  12.00MiB at    2.00MiB/s ETA 00:03 (frag 3/20)"
            ),
            Some(LineProgress {
                percent: 42.5,
                total: Some(12 * MIB),
                speed: Some(2 * MIB),
                eta: Some(3)
            })
        );
        assert_eq!(
            parse_progress("[download] 100% of   10.00MiB in 00:00:05 at 2.00MiB/s"),
            Some(LineProgress {
                percent: 100.0,
                total: Some(10 * MIB),
                speed: Some(2 * MIB),
                eta: None
            })
        );
        let unknown =
            parse_progress("[download]   3.0% of Unknown B at Unknown B/s ETA Unknown").unwrap();
        assert_eq!(
            (unknown.total, unknown.speed, unknown.eta),
            (None, None, None)
        );
        assert_eq!(parse_progress("random output"), None);
        assert_eq!(parse_clock("1:02:03"), Some(3723));
    }

    #[test]
    fn a_plan_adds_up_every_stream_it_downloads() {
        // Video and audio apart: both sizes, joined afterwards.
        let plan = plan_from(
            r#"{"filesize": null, "filesize_approx": null, "tbr": 1500, "duration": 600}"#,
            Some(r#"[{"filesize": 100000000}, {"filesize_approx": 10000000}]"#),
        )
        .unwrap();
        assert_eq!(
            plan,
            Plan {
                parts: vec![100_000_000, 10_000_000],
                merged: true
            }
        );
        assert_eq!(plan.needed(), 242_000_000);
        // One file: its size, or its bitrate times the length.
        let one = plan_from(
            r#"{"filesize_approx": 5000000, "duration": 60}"#,
            Some("NA"),
        )
        .unwrap();
        assert_eq!((one.parts, one.merged), (vec![5_000_000], false));
        let by_rate = plan_from(r#"{"tbr": 800, "duration": 100}"#, None).unwrap();
        assert_eq!(by_rate.parts, vec![10_000_000]);
        // A stream with no size at all: no estimate rather than a short one.
        assert_eq!(
            plan_from(r#"{"duration": 60}"#, Some(r#"[{"filesize": 1}, {}]"#)),
            None
        );
        assert_eq!(plan_from("NA", None), None);
    }

    #[test]
    fn ffmpeg_estimates_are_never_short_when_they_count() {
        // Measured copying a 499 MB file: ffmpeg had reported 8 MiB at 2.1%
        // and 240 MiB at 50.7%.
        let real = 498_980_830u64;
        assert_eq!(
            ffmpeg_estimate(8 * MIB, 2.1),
            (None, None),
            "too early to tell"
        );
        let (shown, upper) = ffmpeg_estimate(251_396_096, 50.7);
        let shown = shown.unwrap() as f64;
        assert!(
            (shown - real as f64).abs() / (real as f64) < 0.02,
            "{shown}"
        );
        assert!(upper.unwrap() >= real);
        assert!(ffmpeg_estimate(64 * MIB, 13.0).1.unwrap() >= real);
    }

    #[test]
    fn room_is_counted_after_what_is_written_and_the_reserve() {
        let need = 2 << 30;
        assert!(has_room_for(Some(DISK_RESERVE + need + 1), 0, need));
        assert!(!has_room_for(Some(DISK_RESERVE + need), 0, need));
        // Half written already: only the rest is needed.
        assert!(has_room_for(
            Some(DISK_RESERVE + need / 2 + 1),
            need / 2,
            need
        ));
        assert!(has_room_for(None, 0, u64::MAX));
    }

    #[test]
    fn video_then_audio_add_up_to_one_progress() {
        let mut t = Tracker::new(Some(Plan {
            parts: vec![90 * MIB, 10 * MIB],
            merged: true,
        }));
        let line = |percent: f64, total: u64| LineProgress {
            percent,
            total: Some(total * MIB),
            speed: Some(MIB),
            eta: None,
        };
        let s = t.update(&line(50.0, 90));
        assert_eq!(
            (s.written, s.total, s.percent),
            (45 * MIB, Some(100 * MIB), 45.0)
        );
        assert_eq!(s.eta, Some(55));
        t.update(&line(100.0, 90));
        let s = t.update(&line(50.0, 10));
        assert_eq!((s.written, s.percent), (95 * MIB, 95.0));
        assert!(t.merged());
        // Without a plan: the file being downloaded, and a second one counts as joined.
        let mut t = Tracker::new(None);
        assert_eq!(t.update(&line(10.0, 20)).total, Some(20 * MIB));
        t.update(&line(100.0, 20));
        assert_eq!(t.update(&line(0.0, 5)).total, Some(25 * MIB));
        assert!(t.merged());
    }
}
