//! Re-encoding library videos to AV1 to save disk space.
//!
//! One job runs at a time. The video is encoded in parts of a few minutes, kept
//! in a hidden folder next to it, so a stopped job carries on where it was. Only
//! once the parts are joined into a smaller file as long as the original does
//! the original go to the trash.

mod encoder;
mod process;

use crate::db::DbState;
use crate::platform;
use crate::utils::{ffmpeg_path, is_audio_only_path, lines_of, now_ms, silent_cmd};
use encoder::{
    audio_args, detect_av1_encoder, encoder_args, target_bitrate_kbps, text_subtitles, video_filter,
};
use process::{
    is_our_ffmpeg, kill_pid, parse_time_to_secs, pump_progress, suspend_proc, wait_for,
    PumpOutcome, WaitOutcome,
};
use rusqlite::params;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

/// How a compressed file is named after its original.
const COMPRESSED_SUFFIX: &str = ".annntube.mp4";
/// Folder, next to the video, holding the parts of unfinished jobs.
const WORK_DIR: &str = ".annntube-work";
/// File in a job's folder saying which video and settings its parts are for.
const MARKER: &str = "job.txt";

/// Changed whenever parts are made in a way that does not join with older ones.
const PART_FORMAT: u32 = 2;

/// Length of one part.
const SEG_SECS: f64 = 300.0;
/// A tail shorter than this is not worth its own segment (and an encoder fed an
/// empty input can hang instead of exiting).
const MIN_TAIL_SECS: f64 = 0.5;
/// ffmpeg reports progress every 0.5 s; this long without a report means it hung.
const STALL_TIMEOUT: Duration = Duration::from_secs(180);

/// How far a compressed file's duration may be from the `want` seconds it
/// should last and still count as all of it. Encoding and joining keep it to
/// a few milliseconds; what is off by more lost or repeated part of the
/// video, and the original must not go to the trash for it.
pub fn duration_tolerance(want: f64) -> f64 {
    (want * 0.002).max(2.0)
}

/// Whether a compressed part or file lasting `got` seconds holds all the
/// `want` seconds it should.
pub fn lasts_as_long(got: f64, want: f64) -> bool {
    (got - want).abs() <= duration_tolerance(want)
}

/// Number of `SEG_SECS` segments needed to cover `dur` seconds.
pub fn segment_count(dur: f64) -> u32 {
    if !dur.is_finite() || dur <= 0.0 {
        return 0;
    }
    let full = (dur / SEG_SECS).floor();
    let tail = dur - full * SEG_SECS;
    let n = if tail > MIN_TAIL_SECS {
        full + 1.0
    } else {
        full
    };
    (n as u32).max(1)
}

/// Why the running job was told to stop.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// The app is closing: keep the finished parts for later.
    Keep,
    /// The user cancelled: remove the parts and the job.
    Discard,
}

/// The job being worked on.
struct Active {
    path: String,
    /// The ffmpeg running for it, if any (none between two parts).
    pid: Option<u32>,
    paused: bool,
    stop: Option<Stop>,
}

static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

fn active() -> MutexGuard<'static, Option<Active>> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Clears the running job however its thread ends.
struct ActiveGuard;
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        *active() = None;
    }
}

pub fn is_compress_running() -> bool {
    active().is_some()
}

fn stop_request() -> Option<Stop> {
    active().as_ref().and_then(|a| a.stop)
}

fn is_paused() -> bool {
    active().as_ref().is_some_and(|a| a.paused)
}

/// Waits while the job is paused; returns early when it is told to stop.
fn wait_while_paused() {
    while is_paused() && stop_request().is_none() {
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Why a job did not finish.
enum JobEnd {
    Stopped,
    Failed(String),
}

impl From<String> for JobEnd {
    fn from(e: String) -> Self {
        JobEnd::Failed(e)
    }
}

#[derive(Serialize)]
pub struct JobItem {
    pub path: String,
    pub name: String,
    pub status: String,
    pub progress: f64,
    pub error: Option<String>,
}

fn set_job(app: &AppHandle, path: &str, status: &str, progress: f64, error: Option<&str>) {
    if let Some(db) = app.try_state::<DbState>() {
        if let Ok(conn) = db.0.lock() {
            let _ = conn.execute(
                "INSERT INTO jobs(path,status,progress,error,updated_at) VALUES(?1,?2,?3,?4,?5)
                 ON CONFLICT(path) DO UPDATE SET status=?2, progress=?3, error=?4, updated_at=?5",
                params![path, status, progress, error, now_ms()],
            );
        }
    }
    let payload = serde_json::json!({
        "path": path, "status": status, "progress": progress, "error": error
    });
    let _ = app.emit("job://update", payload);
}

fn set_job_pid(app: &AppHandle, path: &str, pid: Option<u32>) {
    if let Some(db) = app.try_state::<DbState>() {
        if let Ok(conn) = db.0.lock() {
            let _ = conn.execute(
                "UPDATE jobs SET pid=?2 WHERE path=?1",
                params![path, pid.map(|p| p as i64)],
            );
        }
    }
}

fn job_progress_of(app: &AppHandle, path: &str) -> f64 {
    let Some(db) = app.try_state::<DbState>() else {
        return 0.0;
    };
    let Ok(c) = db.0.lock() else {
        return 0.0;
    };
    c.query_row(
        "SELECT progress FROM jobs WHERE path=?1",
        params![path],
        |r| r.get::<_, f64>(0),
    )
    .unwrap_or(0.0)
}

#[tauri::command]
pub fn list_jobs(db: State<'_, DbState>) -> Result<Vec<JobItem>, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare("SELECT path,status,progress,error FROM jobs ORDER BY updated_at DESC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows.flatten() {
        let name = Path::new(&row.0)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        out.push(JobItem {
            path: row.0,
            name,
            status: row.1,
            progress: row.2,
            error: row.3,
        });
    }
    Ok(out)
}

fn probe_duration(path: &Path) -> f64 {
    platform::get().probe.duration(path)
}

fn err_tail(buf: &Arc<Mutex<Vec<String>>>) -> String {
    buf.lock()
        .map(|v| {
            v.iter()
                .rev()
                .find(|l| {
                    let l = l.to_lowercase();
                    l.contains("error") || l.contains("failed") || l.contains("invalid")
                })
                .cloned()
                .or_else(|| v.last().cloned())
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

/// The folder holding the parts of a job. Named by a hash of the path, so two
/// videos never share one however alike their titles are.
fn work_dir_of(src: &Path) -> PathBuf {
    let key = crate::plugins::js::sha256_hex(src.to_string_lossy().as_bytes());
    src.with_file_name(WORK_DIR).join(&key[..16])
}

/// Deletes the parts in `folder` that no job will go on with: its video is
/// gone, or it is on the list no more. Only those from before `before`.
pub fn remove_unused_parts(folder: &Path, jobs: &[PathBuf], before: std::time::SystemTime) {
    let all = folder.join(WORK_DIR);
    let Ok(entries) = std::fs::read_dir(&all) else {
        return;
    };
    let used: Vec<PathBuf> = jobs
        .iter()
        .filter(|src| src.is_file())
        .map(|src| work_dir_of(src))
        .collect();
    for dir in entries.flatten().map(|e| e.path()) {
        let unused = !used.iter().any(|u| u.file_name() == dir.file_name());
        if unused && dir.is_dir() && crate::cleanup::older_than(&dir, before) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    // Only when it is empty.
    let _ = std::fs::remove_dir(all);
}

/// Describes what the parts of a job are made from. Parts made from another
/// version of the file or with other settings must not be joined with new ones.
fn marker_of(src: &Path, preset: &str) -> std::io::Result<String> {
    let meta = std::fs::metadata(src)?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    Ok(format!("{PART_FORMAT} {} {modified} {preset}", meta.len()))
}

/// Opens the job's folder, emptying it first unless its parts match `marker`.
fn prepare_work_dir(dir: &Path, marker: &str) -> std::io::Result<()> {
    let marker_file = dir.join(MARKER);
    if dir.exists() && std::fs::read_to_string(&marker_file).ok().as_deref() != Some(marker) {
        std::fs::remove_dir_all(dir)?;
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(marker_file, marker)
}

fn remove_work_dir(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
    // The parent goes too once no other job uses it (fails while not empty).
    if let Some(parent) = dir.parent() {
        let _ = std::fs::remove_dir(parent);
    }
}

/// Where the compressed copy of `src` goes: a name no file has yet, so
/// `a.mkv` and `a.mp4` in one folder do not overwrite each other's copy.
fn output_path(src: &Path) -> PathBuf {
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "video".to_string());
    let first = src.with_file_name(format!("{stem}{COMPRESSED_SUFFIX}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| src.with_file_name(format!("{stem} ({n}){COMPRESSED_SUFFIX}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Whether the part `seg` left by an earlier run holds all its `expected` seconds.
fn part_is_complete(seg: &Path, expected: f64) -> bool {
    let big_enough = std::fs::metadata(seg).is_ok_and(|m| m.len() > 10 * 1024);
    let min = (expected - duration_tolerance(expected)).max(expected * 0.5);
    big_enough && probe_duration(seg) >= min
}

/// What every part of a job is encoded with.
struct EncodePlan<'a> {
    src: &'a Path,
    src_str: &'a str,
    duration: f64,
    bitrate_kbps: u32,
    audio: Vec<String>,
}

/// Starts ffmpeg for the running job, once it is not paused. Done while
/// holding the job, so that a pause, a cancel or the app closing either comes
/// before and keeps it from starting, or finds its process.
fn start_when_allowed(cmd: &mut Command) -> Result<Child, JobEnd> {
    loop {
        wait_while_paused();
        let mut current = active();
        let Some(job) = current.as_mut().filter(|a| a.stop.is_none()) else {
            return Err(JobEnd::Stopped);
        };
        if job.paused {
            continue;
        }
        let child = cmd.spawn().map_err(|e| err!("ffmpeg.start", e = e))?;
        job.pid = Some(child.id());
        return Ok(child);
    }
}

fn encode_segment(
    app: &AppHandle,
    plan: &EncodePlan<'_>,
    seg_out: &Path,
    start: f64,
) -> Result<(), JobEnd> {
    let enc = detect_av1_encoder();
    let mut cmd = silent_cmd(ffmpeg_path());
    cmd.args([
        "-y",
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-nostats",
        "-ss",
        &format!("{start:.3}"),
        "-i",
    ])
    .arg(plan.src)
    // "V" is a video track that is not a cover picture. Chapters and
    // subtitles are taken from the original when the parts are joined.
    .args(["-t", &format!("{SEG_SECS:.3}"), "-map", "0:V:0"])
    .args(["-map_chapters", "-1"]);
    if let Some(vf) = video_filter(enc) {
        cmd.args(["-vf", vf]);
    }
    cmd.args(encoder_args(enc, plan.bitrate_kbps))
        .args(&plan.audio)
        .args(["-progress", "pipe:1"])
        .arg(seg_out)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = start_when_allowed(&mut cmd)?;
    set_job_pid(app, plan.src_str, Some(child.id()));
    let err_buf: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let err_reader = child.stderr.take().map(|err| {
        let buf = err_buf.clone();
        std::thread::spawn(move || {
            for line in lines_of(err) {
                let t = line.trim().to_string();
                if t.is_empty() {
                    continue;
                }
                if let Ok(mut v) = buf.lock() {
                    v.push(t);
                    if v.len() > 200 {
                        v.remove(0);
                    }
                }
            }
        })
    });
    let outcome = pump_progress(
        &mut child,
        STALL_TIMEOUT,
        &|| stop_request().is_some(),
        &is_paused,
        |line| {
            let secs = line
                .strip_prefix("out_time=")
                .and_then(|t| parse_time_to_secs(t.trim()));
            // Lines still in the pipe when the job was paused must not show it
            // as running again.
            if let Some(secs) = secs.filter(|_| !is_paused()) {
                // Leave the last percent for joining, so 100% means finished.
                let pct = ((start + secs) / plan.duration * 100.0).clamp(0.0, 99.0);
                set_job(app, plan.src_str, "running", pct, None);
            }
        },
    );
    if matches!(outcome, PumpOutcome::Cancelled) {
        let _ = child.kill();
    }
    let status = child.wait();
    if let Some(a) = active().as_mut() {
        a.pid = None;
    }
    set_job_pid(app, plan.src_str, None);
    if stop_request().is_some() {
        let _ = std::fs::remove_file(seg_out);
        return Err(JobEnd::Stopped);
    }
    if matches!(outcome, PumpOutcome::Stalled) {
        return Err(err!("compress.stalled", seconds = STALL_TIMEOUT.as_secs()).into());
    }
    if !matches!(status, Ok(s) if s.success()) {
        if let Some(reader) = err_reader {
            let _ = reader.join();
        }
        let tail: String = err_tail(&err_buf).chars().take(300).collect();
        return Err(if tail.trim().is_empty() {
            err!("compress.ffmpegFailed")
        } else {
            format!("ffmpeg: {tail}")
        }
        .into());
    }
    Ok(())
}

/// How long joining parts of this many bytes may take: they are copied twice,
/// maybe on a slow disk, and ffmpeg says nothing meanwhile that would tell a
/// slow copy from one that hangs.
fn join_limit(bytes: u64) -> Duration {
    Duration::from_secs(600 + bytes / (1024 * 1024))
}

/// Joins the parts of a job into one file in its folder, with the subtitle
/// tracks `subtitles` (by number), the chapters and the title of `src`.
fn join_segments(
    src: &Path,
    subtitles: &[usize],
    work_dir: &Path,
    n_segs: u32,
    dur: f64,
) -> Result<PathBuf, JobEnd> {
    let list_path = work_dir.join("list.txt");
    let list: String = (0..n_segs)
        .map(|i| format!("file 'seg-{i:04}.mp4'\n"))
        .collect();
    std::fs::write(&list_path, &list).map_err(|_| err!("compress.concatList"))?;
    let joined = work_dir.join("joined.mp4");
    let mut cmd = silent_cmd(ffmpeg_path());
    cmd.args([
        "-y",
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-f",
        "concat",
        "-safe",
        "0",
        "-i",
    ])
    .arg(&list_path)
    .arg("-i")
    .arg(src)
    .args(["-map", "0:v", "-map", "0:a?"])
    .args(
        subtitles
            .iter()
            .flat_map(|n| ["-map".into(), format!("1:s:{n}")]),
    )
    .args(["-map_metadata", "1", "-map_chapters", "1"])
    .args(["-c", "copy", "-c:s", "mov_text", "-movflags", "+faststart"])
    .arg(&joined)
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    let bytes = (0..n_segs)
        .filter_map(|i| std::fs::metadata(work_dir.join(format!("seg-{i:04}.mp4"))).ok())
        .map(|m| m.len())
        .sum();
    let ended = wait_for(&mut cmd, join_limit(bytes), &|| stop_request().is_some());
    if matches!(ended, WaitOutcome::Cancelled) {
        let _ = std::fs::remove_file(&joined);
        return Err(JobEnd::Stopped);
    }
    let got = probe_duration(&joined);
    if !matches!(ended, WaitOutcome::Finished(true)) || got <= 0.0 {
        return Err(err!("compress.joinFailed").into());
    }
    // The original goes to the trash next: only for a file that is all of it.
    if !lasts_as_long(got, dur) {
        let _ = std::fs::remove_file(&joined);
        return Err(err!(
            "compress.wrongLength",
            got = format!("{got:.1}"),
            want = format!("{dur:.1}")
        )
        .into());
    }
    Ok(joined)
}

/// Moves the joined file to its place next to the original.
fn save_output(joined: &Path, out: &Path) -> Result<(), JobEnd> {
    if std::fs::rename(joined, out).is_err() {
        if let Err(e) = std::fs::copy(joined, out) {
            let _ = std::fs::remove_file(out);
            return Err(err!("compress.saveFailed", e = e).into());
        }
    }
    if !out.exists() {
        return Err(err!("compress.noOutput").into());
    }
    Ok(())
}

/// Whether `bytes` lasting `duration` seconds already take no more than a
/// video of `bitrate_kbps` would.
fn is_small_already(bytes: u64, duration: f64, bitrate_kbps: u32) -> bool {
    bytes as f64 * 8.0 / 1000.0 / duration <= f64::from(bitrate_kbps)
}

/// A finished compressed copy.
struct Compressed {
    path: PathBuf,
    /// It holds everything the original does. Not so when that has subtitles
    /// made of pictures, which an MP4 cannot hold.
    whole: bool,
}

/// Encodes `src` next to itself.
fn compress_file(app: &AppHandle, src: &Path, preset: &str) -> Result<Compressed, JobEnd> {
    let src_str = src.to_string_lossy();
    let info = platform::get().probe.info(src);
    if info.duration <= 0.0 {
        return Err(err!("compress.noDuration").into());
    }
    let (w, h) = (info.width.unwrap_or(1280), info.height.unwrap_or(720));
    let plan = EncodePlan {
        src,
        src_str: &src_str,
        duration: info.duration,
        bitrate_kbps: target_bitrate_kbps(preset, w, h),
        audio: audio_args(&info.audio_tracks),
    };
    let src_bytes = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
    if is_small_already(src_bytes, plan.duration, plan.bitrate_kbps) {
        return Err(err!("compress.noGain").into());
    }
    let (subtitles, whole) = text_subtitles(&info.subtitle_tracks);
    let work_dir = work_dir_of(src);
    marker_of(src, preset)
        .and_then(|marker| prepare_work_dir(&work_dir, &marker))
        .map_err(|e| err!("compress.tempDir", e = e))?;

    let n_segs = segment_count(plan.duration);
    for i in 0..n_segs {
        wait_while_paused();
        if stop_request().is_some() {
            return Err(JobEnd::Stopped);
        }
        let start = i as f64 * SEG_SECS;
        let seg = work_dir.join(format!("seg-{i:04}.mp4"));
        if part_is_complete(&seg, (plan.duration - start).min(SEG_SECS)) {
            let pct = ((i + 1) as f64 / n_segs as f64 * 100.0).min(99.0);
            set_job(app, &src_str, "running", pct, None);
            continue;
        }
        encode_segment(app, &plan, &seg, start)?;
    }

    wait_while_paused();
    set_job(app, &src_str, "running", 99.0, None);
    let joined = join_segments(src, &subtitles, &work_dir, n_segs, plan.duration)?;
    if stop_request().is_some() {
        return Err(JobEnd::Stopped);
    }
    // Replacing the original by a file as big would only cost quality.
    if std::fs::metadata(&joined).is_ok_and(|m| m.len() >= src_bytes) {
        remove_work_dir(&work_dir);
        return Err(err!("compress.noGain").into());
    }
    let out = output_path(src);
    save_output(&joined, &out)?;
    remove_work_dir(&work_dir);
    Ok(Compressed { path: out, whole })
}

/// Moves what the app remembers about the original (place reached, details,
/// history, captions, the lists it is in) to the compressed copy that takes its place.
fn move_records(conn: &rusqlite::Connection, from: &str, to: &str) {
    for sql in [
        "UPDATE OR IGNORE media_meta SET uri=?2 WHERE uri=?1",
        "UPDATE OR IGNORE progress SET path=?2 WHERE path=?1",
        "UPDATE history SET path=?2 WHERE path=?1",
        "UPDATE OR IGNORE captions SET uri=?2 WHERE uri=?1",
        "UPDATE OR IGNORE playlist_items SET link=?2, uri=?2 WHERE uri=?1",
    ] {
        let _ = conn.execute(sql, params![from, to]);
    }
}

fn run_compress(app: &AppHandle, src: &Path, preset: &str) {
    let guard = ActiveGuard;
    let src_str = src.to_string_lossy().to_string();
    set_job(app, &src_str, "running", 0.0, None);
    let (out, whole) = match compress_file(app, src, preset) {
        Ok(c) => (c.path.to_string_lossy().to_string(), c.whole),
        Err(JobEnd::Stopped) if stop_request() == Some(Stop::Discard) => {
            // While it still holds the slot, so no new job of this file can
            // have its parts removed.
            discard_job(app, src);
            return;
        }
        Err(end) => {
            // Free the slot first: the queue starts its next job on this news.
            drop(guard);
            let pct = job_progress_of(app, &src_str);
            let (status, note) = match end {
                JobEnd::Stopped => ("cancelled", err!("compress.stopped")),
                JobEnd::Failed(e) => ("error", e),
            };
            set_job(app, &src_str, status, pct, Some(&note));
            return;
        }
    };
    let trashed = whole && platform::get().storage.move_to_trash(src);
    if let Some(db) = app.try_state::<DbState>() {
        if let Ok(conn) = db.0.lock() {
            move_records(&conn, &src_str, &out);
        }
    }
    // The uninstaller offers to delete the files the app added. The copy of a
    // video that was the user's own is still the user's own.
    if crate::db::is_managed_file(app, &src_str) {
        crate::db::record_managed_file(app, &out);
        if trashed {
            crate::db::remove_managed_file(app, &src_str);
        }
    }
    // When the original stays (for what only it holds, or because it is open
    // in the player), say so instead of silently keeping both.
    let note = if !whole {
        Some(err!("compress.keptOriginal"))
    } else {
        (!trashed).then(|| err!("compress.trashOriginal"))
    };
    drop(guard);
    set_job(app, &src_str, "done", 100.0, note.as_deref());
}

#[tauri::command]
pub fn start_compress(app: AppHandle, path: String, preset: String) -> Result<(), String> {
    platform::require(platform::capabilities().compress, "compress")?;
    if path.to_lowercase().ends_with(COMPRESSED_SUFFIX) {
        return Err(err!("compress.already"));
    }
    let src = PathBuf::from(&path);
    if is_audio_only_path(&src) {
        return Err(err!("compress.audio"));
    }
    if !src.exists() {
        return Err(err!("compress.sourceGone"));
    }
    {
        let mut current = active();
        if current.is_some() {
            return Err(err!("compress.busy"));
        }
        *current = Some(Active {
            path: path.clone(),
            pid: None,
            paused: false,
            stop: None,
        });
    }
    set_job(&app, &path, "queued", 0.0, None);
    std::thread::spawn(move || run_compress(&app, &src, &preset));
    Ok(())
}

fn mark_interrupted(app: &AppHandle, path: &str, note: &str) {
    let pct = job_progress_of(app, path);
    set_job_pid(app, path, None);
    set_job(app, path, "cancelled", pct, Some(note));
}

/// Pauses or continues the job of `path`, which must be the running one.
fn set_paused(app: &AppHandle, path: &str, paused: bool) {
    let pid = {
        let mut current = active();
        let Some(a) = current.as_mut().filter(|a| a.path == path) else {
            drop(current);
            mark_interrupted(app, path, &err!("compress.interrupted"));
            return;
        };
        a.paused = paused;
        a.pid
    };
    // Between two parts there is no process: the job waits before the next one.
    if let Some(pid) = pid {
        suspend_proc(paused, pid);
    }
    let status = if paused { "paused" } else { "running" };
    set_job(app, path, status, job_progress_of(app, path), None);
}

// The commands below are off the UI thread: they start processes and wait.

#[tauri::command(async)]
pub fn pause_compress(app: AppHandle, path: String) {
    set_paused(&app, &path, true);
}

#[tauri::command(async)]
pub fn resume_compress(app: AppHandle, path: String) {
    set_paused(&app, &path, false);
}

/// Removes a job, with the parts it made so far. A finished compressed file
/// is never touched.
fn discard_job(app: &AppHandle, src: &Path) {
    remove_work_dir(&work_dir_of(src));
    let path = src.to_string_lossy().to_string();
    if let Some(db) = app.try_state::<DbState>() {
        if let Ok(conn) = db.0.lock() {
            let _ = conn.execute("DELETE FROM jobs WHERE path=?1", params![path]);
        }
    }
    let _ = app.emit(
        "job://update",
        serde_json::json!({"path": path, "status": "wiped", "progress": 0.0, "error": null}),
    );
}

/// Stops the job of `path` if it is the running one, or drops it from the list.
#[tauri::command(async)]
pub fn cancel_compress(app: AppHandle, path: String) {
    let is_active = || active().as_ref().is_some_and(|a| a.path == path);
    if let Some(a) = active().as_mut().filter(|a| a.path == path) {
        a.stop = Some(Stop::Discard);
    }
    // The job's own thread ends its ffmpeg and cleans up after it.
    for _ in 0..200 {
        if !is_active() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if !is_active() {
        discard_job(&app, Path::new(&path));
    }
}

/// At startup: jobs that were running when the app last ended did not finish.
/// Their parts are kept, so starting them again carries on from there.
pub fn reconcile_jobs(app: &AppHandle) {
    let stuck: Vec<(String, Option<i64>)> = {
        let Some(db) = app.try_state::<DbState>() else {
            return;
        };
        let Ok(conn) = db.0.lock() else { return };
        let Ok(mut stmt) = conn
            .prepare("SELECT path, pid FROM jobs WHERE status IN ('queued','running','paused')")
        else {
            return;
        };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))) else {
            return;
        };
        rows.flatten().collect()
    };
    for (path, pid) in stuck {
        // After a crash its ffmpeg may still run (or hang, if it was paused).
        if let Some(pid) = pid.and_then(|p| u32::try_from(p).ok()) {
            if is_our_ffmpeg(pid) {
                kill_pid(pid);
            }
        }
        mark_interrupted(app, &path, &err!("compress.stoppedMidway"));
    }
}

pub fn kill_active_ffmpeg_on_exit() {
    let pid = active().as_mut().and_then(|a| {
        a.stop.get_or_insert(Stop::Keep);
        a.pid
    });
    if let Some(pid) = pid {
        kill_pid(pid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_known_of_the_original_goes_to_the_compressed_copy() {
        let dir = std::env::temp_dir().join(format!("annntube_moved_{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::db::init_db_at(&dir.join("test.db")).unwrap();
        conn.execute_batch(
            "INSERT INTO media_meta(uri,source_id,title,updated_at) VALUES('a.mkv', 'local', 'A', 1);
             INSERT INTO progress(path,pos,dur,updated_at) VALUES('a.mkv', 5, 9, 1);
             INSERT INTO history(path,watched_at) VALUES('a.mkv', 1);
             INSERT INTO captions(uri,service,lang,made,updated_at) VALUES('a.mkv', 'c', 'vi', '{}', 1);
             INSERT INTO playlist_items(playlist,link,uri,source_id,title,media_kind,added_at,place)
               VALUES('x', 'a.mkv', 'a.mkv', 'local', 'A', 'video', 1, 1);",
        )
        .unwrap();
        move_records(&conn, "a.mkv", "a.annntube.mp4");
        for place in [
            "media_meta.uri",
            "progress.path",
            "history.path",
            "captions.uri",
            "playlist_items.uri",
            "playlist_items.link",
        ] {
            let (table, column) = place.split_once('.').unwrap();
            let now: String = conn
                .query_row(&format!("SELECT {column} FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(now, "a.annntube.mp4", "{place}");
        }
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parts_stay_only_while_a_job_can_go_on_with_them() {
        let root = std::env::temp_dir().join(format!("annn-parts-{}", now_ms()));
        std::fs::create_dir_all(&root).unwrap();
        let [listed, gone, dropped] = ["a.mp4", "b.mp4", "c.mp4"].map(|n| root.join(n));
        std::fs::write(&listed, b"x").unwrap();
        std::fs::write(&dropped, b"x").unwrap();
        for src in [&listed, &gone, &dropped] {
            std::fs::create_dir_all(work_dir_of(src)).unwrap();
        }
        let jobs = [listed.clone(), gone.clone()];
        let now = std::time::SystemTime::now();
        remove_unused_parts(&root, &jobs, now - Duration::from_secs(60));
        assert!(work_dir_of(&dropped).exists(), "made since the app started");
        let later = now + Duration::from_secs(60);
        remove_unused_parts(&root, &jobs, later);
        assert!(work_dir_of(&listed).exists());
        assert!(!work_dir_of(&gone).exists() && !work_dir_of(&dropped).exists());
        remove_unused_parts(&root, &[], later);
        assert!(!root.join(WORK_DIR).exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn segment_count_covers_the_video_without_empty_segments() {
        // The old formula gave 2 for a 60 s clip; the empty 2nd segment hung the encoder.
        assert_eq!(segment_count(59.86), 1);
        assert_eq!(segment_count(300.0), 1);
        assert_eq!(
            segment_count(300.3),
            1,
            "a sub-second tail is not a segment"
        );
        assert_eq!(segment_count(301.0), 2);
        assert_eq!(segment_count(26_568.6), 89);
        assert_eq!(segment_count(0.2), 1);
        assert_eq!(segment_count(0.0), 0);
        assert_eq!(segment_count(f64::NAN), 0);
    }

    #[test]
    fn only_a_file_as_long_as_the_original_counts_as_all_of_it() {
        // Measured: three AV1 parts of a 620 s video joined to 620.005 s.
        assert!(lasts_as_long(620.005, 620.0));
        assert!(lasts_as_long(300.003, 300.0));
        assert!(lasts_as_long(618.5, 620.0));
        // A part lost, cut short, or repeated.
        assert!(!lasts_as_long(320.0, 620.0));
        assert!(!lasts_as_long(615.0, 620.0));
        assert!(!lasts_as_long(920.0, 620.0));
        // Long videos get a little more room: 2 h may be 14.4 s off.
        assert!(lasts_as_long(7190.0, 7200.0));
        assert!(!lasts_as_long(7180.0, 7200.0));
    }

    #[test]
    fn a_video_already_at_the_target_is_not_compressed() {
        // 10 minutes at 400 kbps are 30 MB.
        assert!(is_small_already(29_000_000, 600.0, 400));
        assert!(!is_small_already(31_000_000, 600.0, 400));
    }

    #[test]
    fn joining_keeps_every_track_the_chapters_and_the_title() {
        if !crate::utils::check_ffmpeg_available() {
            eprintln!("ffmpeg not found; skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("annn-tracks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ffmpeg = |args: &str| {
            let ok = silent_cmd(ffmpeg_path())
                .current_dir(&dir)
                .args(["-y", "-v", "error"])
                .args(args.split(' '))
                .status()
                .is_ok_and(|s| s.success());
            assert!(ok, "ffmpeg {args}");
        };
        let srt = "1\n00:00:01,000 --> 00:00:03,000\nXin chào\n";
        std::fs::write(dir.join("s.srt"), srt).unwrap();
        let meta = ";FFMETADATA1\ntitle=Phim\n[CHAPTER]\nTIMEBASE=1/1\nSTART=0\nEND=4\n";
        std::fs::write(dir.join("m.txt"), meta).unwrap();
        ffmpeg(
            "-f lavfi -i testsrc2=s=128x128:d=4 -f lavfi -i sine=440:d=4 -f lavfi -i sine=880:d=4 \
             -i s.srt -i m.txt -map 0 -map 1 -map 2 -map 3 -map_metadata 4 -map_chapters 4 \
             -c:v mpeg4 -c:a:0 aac -c:a:1 flac -c:s ass src.mkv",
        );
        let src = dir.join("src.mkv");
        let info = platform::get().probe.info(&src);
        for (i, start) in [0, 2].iter().enumerate() {
            let audio = audio_args(&info.audio_tracks).join(" ");
            ffmpeg(&format!(
                "-ss {start} -i src.mkv -t 2 -map 0:V:0 -map_chapters -1 -c:v mpeg4 {audio} seg-{i:04}.mp4"
            ));
        }
        let (subs, whole) = text_subtitles(&info.subtitle_tracks);
        assert!(whole);
        let Ok(joined) = join_segments(&src, &subs, &dir, 2, 4.0) else {
            panic!("could not join the parts");
        };
        let got = platform::get().probe.info(&joined);
        assert_eq!(got.audio_tracks, ["aac", "flac"]);
        assert_eq!(got.subtitle_tracks, ["mov_text"]);
        let details = silent_cmd(ffmpeg_path())
            .args(["-hide_banner", "-i"])
            .arg(&joined)
            .output()
            .unwrap();
        let details = String::from_utf8_lossy(&details.stderr).into_owned();
        assert!(details.contains("Chapter #0:0"), "{details}");
        assert!(details.contains(": Phim"), "{details}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn videos_with_similar_titles_do_not_share_parts() {
        let a = work_dir_of(Path::new("v/Tập một.mp4"));
        let b = work_dir_of(Path::new("v/Tạp mọt.mp4"));
        assert_ne!(a, b);
        assert_eq!(a, work_dir_of(Path::new("v/Tập một.mp4")));
        assert_eq!(a.parent(), Some(Path::new("v/.annntube-work")));
        assert_ne!(
            work_dir_of(Path::new("v/a.mkv")),
            work_dir_of(Path::new("v/a.mp4"))
        );
    }

    #[test]
    fn parts_are_reused_only_for_the_same_file_and_settings() {
        let root = std::env::temp_dir().join(format!("annn-compress-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let src = root.join("a.mkv");
        std::fs::write(&src, b"one").unwrap();
        let dir = work_dir_of(&src);
        let seg = dir.join("seg-0000.mp4");

        prepare_work_dir(&dir, &marker_of(&src, "light").unwrap()).unwrap();
        std::fs::write(&seg, b"part").unwrap();
        prepare_work_dir(&dir, &marker_of(&src, "light").unwrap()).unwrap();
        assert!(seg.exists(), "carries on with the parts already made");

        prepare_work_dir(&dir, &marker_of(&src, "quality").unwrap()).unwrap();
        assert!(!seg.exists(), "other settings start over");

        std::fs::write(&seg, b"part").unwrap();
        std::fs::write(&src, b"another video").unwrap();
        prepare_work_dir(&dir, &marker_of(&src, "quality").unwrap()).unwrap();
        assert!(!seg.exists(), "a replaced file starts over");

        remove_work_dir(&dir);
        assert!(!root.join(WORK_DIR).exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_copy_never_takes_the_name_of_an_existing_file() {
        let root = std::env::temp_dir().join(format!("annn-compress-out-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let src = root.join("a.mkv");
        assert_eq!(output_path(&src), root.join("a.annntube.mp4"));
        std::fs::write(root.join("a.annntube.mp4"), b"x").unwrap();
        assert_eq!(output_path(&src), root.join("a (2).annntube.mp4"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
