use crate::db::DbState;
use crate::platform;
use crate::utils::{ffmpeg_path, is_audio_only_path, now_ms, silent_cmd};
use rusqlite::params;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

static COMPRESS_CHILD: Mutex<Option<std::process::Child>> = Mutex::new(None);
static COMPRESS_RUNNING: AtomicBool = AtomicBool::new(false);
static COMPRESS_CANCELLED: AtomicBool = AtomicBool::new(false);
static COMPRESS_PAUSED: AtomicBool = AtomicBool::new(false);
static COMPRESS_PID: Mutex<Option<u32>> = Mutex::new(None);
static COMPRESS_WIPED: AtomicBool = AtomicBool::new(false);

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

/// Audio codecs an MP4 container can hold as-is; anything else is re-encoded to AAC.
pub fn audio_args(codec: Option<&str>) -> Vec<&'static str> {
    match codec {
        None => vec!["-an"],
        Some("aac" | "mp3" | "opus" | "ac3" | "eac3" | "flac" | "alac") => vec!["-c:a", "copy"],
        Some(_) => vec!["-c:a", "aac", "-b:a", "160k"],
    }
}

pub enum PumpOutcome {
    Finished,
    Cancelled,
    Stalled,
}

/// Feeds each stdout line of `child` to `on_line` until the process closes its
/// output, the job is cancelled, or nothing arrives for `stall` (time spent paused
/// does not count). A stalled process is killed.
pub fn pump_progress(
    child: &mut std::process::Child,
    stall: Duration,
    cancelled: &dyn Fn() -> bool,
    paused: &dyn Fn() -> bool,
    mut on_line: impl FnMut(&str),
) -> PumpOutcome {
    use std::io::{BufRead, BufReader};
    use std::sync::mpsc::{channel, RecvTimeoutError};
    let Some(stdout) = child.stdout.take() else {
        return PumpOutcome::Finished;
    };
    let (tx, rx) = channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut last = std::time::Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(line) => {
                last = std::time::Instant::now();
                on_line(&line);
            }
            Err(RecvTimeoutError::Disconnected) => return PumpOutcome::Finished,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if cancelled() {
            return PumpOutcome::Cancelled;
        }
        if paused() {
            last = std::time::Instant::now();
            continue;
        }
        if last.elapsed() > stall {
            let _ = child.kill();
            return PumpOutcome::Stalled;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Av1Encoder {
    Nvenc,
    Amf,
    Qsv,
    D3d12va,
    SvtAv1,
    Libaom,
}

static DETECTED_ENCODER: OnceLock<Av1Encoder> = OnceLock::new();

fn probe_av1_encoder(name: &str) -> bool {
    let mut cmd = silent_cmd(ffmpeg_path());
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=black:s=256x256:d=0.1",
        "-frames:v",
        "1",
        "-c:v",
        name,
        "-f",
        "null",
        "-",
    ])
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    matches!(cmd.status(), Ok(s) if s.success())
}

pub fn detect_av1_encoder() -> Av1Encoder {
    *DETECTED_ENCODER.get_or_init(|| {
        let candidates = [
            ("av1_nvenc", Av1Encoder::Nvenc),
            ("av1_amf", Av1Encoder::Amf),
            ("av1_qsv", Av1Encoder::Qsv),
            ("av1_d3d12va", Av1Encoder::D3d12va),
            ("libsvtav1", Av1Encoder::SvtAv1),
        ];
        for (name, kind) in candidates {
            if probe_av1_encoder(name) {
                return kind;
            }
        }
        Av1Encoder::Libaom
    })
}

/// AMD's AV1 encoder pads the frame to a width that is a multiple of 64 and a
/// height that is a multiple of 16, and only marks the padding as cropped in the
/// bitstream. Browsers (and so the player) ignore that mark and show it as a black
/// strip: 720x1280 came out 768 wide. Scale to aligned sizes first instead; the
/// pixel aspect ratio is adjusted so the picture keeps its shape (sources without
/// one are treated as square pixels).
pub fn video_filter(encoder: Av1Encoder) -> Option<&'static str> {
    match encoder {
        Av1Encoder::Amf => Some(
            "setsar=if(gt(sar\\,0)\\,sar\\,1),\
             scale=w=max(64\\,trunc(iw/64)*64):h=max(16\\,round(ih/16)*16):flags=lanczos",
        ),
        _ => None,
    }
}

pub fn encoder_args(encoder: Av1Encoder, bitrate_kbps: u32) -> Vec<String> {
    let b = format!("{bitrate_kbps}k");
    let max_b = format!("{}k", (bitrate_kbps as f64 * 1.5) as u32);
    let buf = format!("{}k", bitrate_kbps * 2);
    match encoder {
        Av1Encoder::Nvenc => vec![
            "-c:v",
            "av1_nvenc",
            "-preset",
            "p5",
            "-rc",
            "vbr",
            "-b:v",
            &b,
            "-maxrate",
            &max_b,
            "-bufsize",
            &buf,
        ],
        Av1Encoder::Amf => vec![
            "-c:v",
            "av1_amf",
            "-quality",
            "quality",
            "-rc",
            "hqvbr",
            "-b:v",
            &b,
            "-maxrate",
            &max_b,
            "-bufsize",
            &buf,
            "-preanalysis",
            "true",
            "-pa_lookahead_buffer_depth",
            "16",
            "-pa_caq_strength",
            "medium",
            "-pa_static_scene_detection_enable",
            "true",
        ],
        Av1Encoder::Qsv => vec![
            "-c:v", "av1_qsv", "-preset", "medium", "-b:v", &b, "-maxrate", &max_b, "-bufsize",
            &buf,
        ],
        Av1Encoder::D3d12va => vec![
            "-c:v",
            "av1_d3d12va",
            "-b:v",
            &b,
            "-maxrate",
            &max_b,
            "-bufsize",
            &buf,
        ],
        Av1Encoder::SvtAv1 => vec![
            "-c:v",
            "libsvtav1",
            "-preset",
            "8",
            "-b:v",
            &b,
            "-maxrate",
            &max_b,
        ],
        Av1Encoder::Libaom => vec![
            "-c:v",
            "libaom-av1",
            "-cpu-used",
            "6",
            "-row-mt",
            "1",
            "-tiles",
            "2x2",
            "-b:v",
            &b,
        ],
    }
    .into_iter()
    .map(String::from)
    .collect()
}

pub fn is_compress_running() -> bool {
    COMPRESS_RUNNING.load(Ordering::SeqCst)
}

struct CompressRunningGuard;
impl Drop for CompressRunningGuard {
    fn drop(&mut self) {
        COMPRESS_RUNNING.store(false, Ordering::SeqCst);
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

pub fn parse_time_to_secs(t: &str) -> Option<f64> {
    let mut parts = t.split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next()?.parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

fn probe_duration(path: &Path) -> f64 {
    platform::get().probe.duration(path)
}

pub fn target_bitrate_kbps(preset: &str, width: u32, height: u32) -> u32 {
    let scale = (width as f64 * height as f64) / (1280.0 * 720.0);
    let base = match preset {
        "light" => 400.0,
        "quality" => 1350.0,
        _ => 750.0,
    };
    (base * scale).clamp(150.0, 4000.0) as u32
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

fn encode_segment(
    app: &AppHandle,
    src: &Path,
    seg_out: &Path,
    start: f64,
    total_dur: f64,
    bitrate_kbps: u32,
    audio: &[&str],
) -> Result<(), String> {
    use std::io::{BufRead, BufReader};
    let enc = detect_av1_encoder();
    let enc_args = encoder_args(enc, bitrate_kbps);
    let mut cmd = silent_cmd(ffmpeg_path());
    cmd.args([
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostats",
        "-ss",
        &format!("{start:.3}"),
        "-i",
    ])
    .arg(src)
    .args(["-t", &format!("{SEG_SECS:.3}")]);
    if let Some(vf) = video_filter(enc) {
        cmd.args(["-vf", vf]);
    }
    cmd.args(&enc_args)
        .args(audio)
        .args(["-progress", "pipe:1"])
        .arg(seg_out)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let child = cmd.spawn().map_err(|e| err!("ffmpeg.start", e = e))?;
    let pid = child.id();
    {
        let mut guard = COMPRESS_PID.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(pid);
    }
    set_job_pid(app, &src.to_string_lossy(), Some(pid));
    {
        let mut guard = COMPRESS_CHILD.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(child);
    }
    let err_buf: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let mut guard = COMPRESS_CHILD.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ch) = guard.as_mut() {
            if let Some(mut err) = ch.stderr.take() {
                let buf = err_buf.clone();
                std::thread::spawn(move || {
                    let reader = BufReader::new(&mut err);
                    for line in reader.lines() {
                        let Ok(line) = line else { break };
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
                });
            }
        }
    }
    let mut took_child: Option<std::process::Child> = {
        let mut guard = COMPRESS_CHILD.lock().unwrap_or_else(|e| e.into_inner());
        guard.take()
    };
    let Some(child_ref) = took_child.as_mut() else {
        return Err(err!("ffmpeg.process"));
    };
    let path_str = src.to_string_lossy().to_string();
    let outcome = pump_progress(
        child_ref,
        STALL_TIMEOUT,
        &|| COMPRESS_CANCELLED.load(Ordering::SeqCst),
        &|| COMPRESS_PAUSED.load(Ordering::SeqCst),
        |line| {
            if let Some(secs) = line
                .strip_prefix("out_time=")
                .and_then(|t| parse_time_to_secs(t.trim()))
            {
                if total_dur > 0.0 {
                    // Leave the last percent for joining, so 100% means finished.
                    let pct = ((start + secs) / total_dur * 100.0).clamp(0.0, 99.0);
                    set_job(app, &path_str, "running", pct, None);
                }
            }
        },
    );
    let stalled = matches!(outcome, PumpOutcome::Stalled);
    let status = child_ref.wait();
    {
        let mut guard = COMPRESS_PID.lock().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }
    set_job_pid(app, &src.to_string_lossy(), None);
    COMPRESS_PAUSED.store(false, Ordering::SeqCst);
    if COMPRESS_CANCELLED.load(Ordering::SeqCst) {
        return Err("cancelled".to_string());
    }
    if stalled {
        return Err(err!("compress.stalled", seconds = STALL_TIMEOUT.as_secs()));
    }
    std::thread::sleep(Duration::from_millis(120));
    if !matches!(status, Ok(s) if s.success()) {
        let tail = err_tail(&err_buf);
        let t: String = tail.chars().take(300).collect();
        return Err(if t.trim().is_empty() {
            err!("compress.ffmpegFailed")
        } else {
            format!("ffmpeg: {t}")
        });
    }
    Ok(())
}

fn run_compress(app: AppHandle, src: PathBuf, preset: String) {
    let _running_guard = CompressRunningGuard;
    let src_str = src.to_string_lossy().to_string();
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "video".to_string());
    let dir = src
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let out = dir.join(format!("{stem}.annntube.mp4"));

    COMPRESS_CANCELLED.store(false, Ordering::SeqCst);
    COMPRESS_WIPED.store(false, Ordering::SeqCst);
    {
        let mut guard = COMPRESS_CHILD.lock().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }
    set_job(&app, &src_str, "running", 0.0, None);

    let info = platform::get().probe.info(&src);
    let dur = info.duration;
    if dur <= 0.0 {
        set_job(
            &app,
            &src_str,
            "error",
            0.0,
            Some(&err!("compress.noDuration")),
        );
        return;
    }
    let (w, h) = (info.width.unwrap_or(1280), info.height.unwrap_or(720));
    let kbps = target_bitrate_kbps(&preset, w, h);
    let n_segs = segment_count(dur);
    let audio = audio_args(info.audio_codec.as_deref());

    let work_key: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let work_dir = dir.join(".annntube-work").join(&work_key);
    if let Err(e) = std::fs::create_dir_all(&work_dir) {
        set_job(
            &app,
            &src_str,
            "error",
            0.0,
            Some(&err!("compress.tempDir", e = e)),
        );
        return;
    }

    for i in 0..n_segs {
        if COMPRESS_WIPED.load(Ordering::SeqCst) {
            return;
        }
        if COMPRESS_CANCELLED.load(Ordering::SeqCst) {
            set_job(
                &app,
                &src_str,
                "cancelled",
                (i as f64 / n_segs as f64) * 100.0,
                Some(&err!("compress.stopped")),
            );
            return;
        }
        let seg = work_dir.join(format!("seg-{i:04}.mp4"));
        let expected_dur = (dur - i as f64 * SEG_SECS).min(SEG_SECS);
        // A part left by an earlier run is kept only if it is all there.
        let min_valid_dur =
            (expected_dur - duration_tolerance(expected_dur)).max(expected_dur * 0.5);
        if seg.exists() && probe_duration(&seg) < min_valid_dur {
            let _ = std::fs::remove_file(&seg);
        }
        let done = seg.exists()
            && std::fs::metadata(&seg)
                .map(|m| m.len() > 10 * 1024)
                .unwrap_or(false)
            && probe_duration(&seg) >= min_valid_dur;
        if done {
            let pct = ((i + 1) as f64 / n_segs as f64) * 100.0;
            set_job(&app, &src_str, "running", pct.min(100.0), None);
            continue;
        }
        let pid = {
            let guard = COMPRESS_PID.lock().unwrap_or_else(|e| e.into_inner());
            *guard
        };
        if let Some(pid) = pid {
            if COMPRESS_PAUSED.load(Ordering::SeqCst) {
                let _ = suspend_proc(false, pid);
                COMPRESS_PAUSED.store(false, Ordering::SeqCst);
                let deadline = std::time::Instant::now() + Duration::from_secs(120);
                while std::time::Instant::now() < deadline {
                    let still = {
                        let guard = COMPRESS_PID.lock().unwrap_or_else(|e| e.into_inner());
                        *guard
                    };
                    if still.is_none() || COMPRESS_CANCELLED.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(300));
                }
                if seg.exists()
                    && std::fs::metadata(&seg)
                        .map(|m| m.len() > 10 * 1024)
                        .unwrap_or(false)
                    && probe_duration(&seg) >= min_valid_dur
                {
                    let pct = ((i + 1) as f64 / n_segs as f64) * 100.0;
                    set_job(&app, &src_str, "running", pct.min(100.0), None);
                    continue;
                }
            }
        }
        let start = i as f64 * SEG_SECS;
        match encode_segment(&app, &src, &seg, start, dur, kbps, &audio) {
            Ok(()) => {}
            Err(e) if e == "cancelled" => {
                let _ = std::fs::remove_file(&seg);
                set_job(
                    &app,
                    &src_str,
                    "cancelled",
                    (i as f64 / n_segs as f64) * 100.0,
                    Some(&err!("compress.stopped")),
                );
                return;
            }
            Err(e) => {
                set_job(
                    &app,
                    &src_str,
                    "error",
                    (i as f64 / n_segs as f64) * 100.0,
                    Some(&e),
                );
                return;
            }
        }
    }

    set_job(&app, &src_str, "running", 99.0, None);
    let list_path = work_dir.join("list.txt");
    let mut list = String::new();
    for i in 0..n_segs {
        list.push_str(&format!("file 'seg-{i:04}.mp4'\n"));
    }
    if std::fs::write(&list_path, &list).is_err() {
        set_job(
            &app,
            &src_str,
            "error",
            99.0,
            Some(&err!("compress.concatList")),
        );
        return;
    }
    let tmp_out = work_dir.join("joined.mp4");
    let mut cmd = silent_cmd(ffmpeg_path());
    let mux = cmd
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "concat",
            "-safe",
            "0",
            "-i",
        ])
        .arg(&list_path)
        .args(["-c", "copy", "-movflags", "+faststart"])
        .arg(&tmp_out)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .status();
    let joined_dur = probe_duration(&tmp_out);
    if !matches!(mux, Ok(s) if s.success()) || joined_dur <= 0.0 {
        set_job(
            &app,
            &src_str,
            "error",
            99.0,
            Some(&err!("compress.joinFailed")),
        );
        return;
    }
    // The original goes to the trash next: only for a file that is all of it.
    if !lasts_as_long(joined_dur, dur) {
        let _ = std::fs::remove_file(&tmp_out);
        set_job(
            &app,
            &src_str,
            "error",
            99.0,
            Some(&err!(
                "compress.wrongLength",
                got = format!("{joined_dur:.1}"),
                want = format!("{dur:.1}")
            )),
        );
        return;
    }
    if std::fs::rename(&tmp_out, &out).is_err() {
        if let Err(e) = std::fs::copy(&tmp_out, &out) {
            set_job(
                &app,
                &src_str,
                "error",
                99.0,
                Some(&err!("compress.saveFailed", e = e)),
            );
            return;
        }
        let _ = std::fs::remove_file(&tmp_out);
    }
    if !out.exists() {
        set_job(
            &app,
            &src_str,
            "error",
            99.0,
            Some(&err!("compress.noOutput")),
        );
        return;
    }
    let _ = std::fs::remove_dir_all(&work_dir);
    // Drops `.annntube-work` too once no other job uses it (fails while not empty).
    if let Some(parent) = work_dir.parent() {
        let _ = std::fs::remove_dir(parent);
    }
    let trashed = platform::get().storage.move_to_trash(&src);
    let out_str = out.to_string_lossy().to_string();
    if let Some(db) = app.try_state::<DbState>() {
        if let Ok(conn) = db.0.lock() {
            let _ = conn.execute(
                "UPDATE OR IGNORE media_meta SET uri=?2 WHERE uri=?1",
                params![src_str, out_str],
            );
            let _ = conn.execute(
                "UPDATE OR IGNORE progress SET path=?2 WHERE path=?1",
                params![src_str, out_str],
            );
            let _ = conn.execute(
                "UPDATE history SET path=?2 WHERE path=?1",
                params![src_str, out_str],
            );
        }
    }
    crate::db::record_managed_file(&app, &out_str);
    if trashed {
        crate::db::remove_managed_file(&app, &src_str);
        set_job(&app, &src_str, "done", 100.0, None);
    } else {
        // The copy is saved; only the clean-up of the original failed (often because
        // it is open in the player). Say so instead of silently keeping both.
        set_job(
            &app,
            &src_str,
            "done",
            100.0,
            Some(&err!("compress.trashOriginal")),
        );
    }
}

#[tauri::command]
pub fn start_compress(app: AppHandle, path: String, preset: String) -> Result<(), String> {
    platform::require(platform::capabilities().compress, "compress")?;
    if path.to_lowercase().ends_with(".annntube.mp4") {
        return Err(err!("compress.already"));
    }
    let src = PathBuf::from(&path);
    if is_audio_only_path(&src) {
        return Err(err!("compress.audio"));
    }
    if COMPRESS_RUNNING.swap(true, Ordering::SeqCst) {
        return Err(err!("compress.busy"));
    }
    if !src.exists() {
        COMPRESS_RUNNING.store(false, Ordering::SeqCst);
        return Err(err!("compress.sourceGone"));
    }
    set_job(&app, &path, "queued", 0.0, None);
    let app2 = app.clone();
    std::thread::spawn(move || {
        run_compress(app2, src, preset);
    });
    Ok(())
}

pub fn suspend_proc(suspend: bool, pid: u32) -> bool {
    #[cfg(windows)]
    {
        let verb = if suspend { "Suspend" } else { "Resume" };
        let script = format!(
            "Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class N32 {{ [DllImport(\"ntdll.dll\")] public static extern int Nt{verb}Process(IntPtr h); }}'; \
             $p = Get-Process -Id {pid} -ErrorAction SilentlyContinue; \
             if ($p) {{ $r = [N32]::Nt{verb}Process($p.Handle); if ($r -eq 0) {{ exit 0 }} else {{ exit 2 }} }} else {{ exit 1 }}"
        );
        silent_cmd("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(unix)]
    {
        let sig = if suspend { "-STOP" } else { "-CONT" };
        silent_cmd("kill")
            .args([sig, &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

fn kill_pid(pid: u32) {
    #[cfg(windows)]
    let _ = silent_cmd("taskkill")
        .args(["/PID", &pid.to_string(), "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    #[cfg(unix)]
    let _ = silent_cmd("kill")
        .args(["-9", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn is_ffmpeg_pid_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        let Ok(out) = silent_cmd("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!("(Get-Process -Id {pid} -ErrorAction SilentlyContinue).ProcessName"),
            ])
            .output()
        else {
            return false;
        };
        String::from_utf8_lossy(&out.stdout).trim().to_lowercase() == "ffmpeg"
    }
    #[cfg(unix)]
    {
        let Ok(out) = silent_cmd("ps")
            .args(["-p", &pid.to_string(), "-o", "comm="])
            .output()
        else {
            return false;
        };
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .to_lowercase()
            .contains("ffmpeg")
    }
}

fn resume_live_pid(app: &AppHandle, path: &str) -> Option<u32> {
    {
        let guard = COMPRESS_PID.lock().ok()?;
        if let Some(pid) = *guard {
            return Some(pid);
        }
    }
    let db = app.try_state::<DbState>()?;
    let conn = db.0.lock().ok()?;
    let pid: Option<i64> = conn
        .query_row("SELECT pid FROM jobs WHERE path=?1", params![path], |r| {
            r.get(0)
        })
        .ok()?;
    let pid = pid? as u32;
    if is_ffmpeg_pid_alive(pid) {
        Some(pid)
    } else {
        None
    }
}

fn mark_interrupted(app: &AppHandle, path: &str, note: &str) {
    let pct = job_progress_of(app, path);
    set_job_pid(app, path, None);
    COMPRESS_PAUSED.store(false, Ordering::SeqCst);
    {
        let mut guard = COMPRESS_PID.lock().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }
    set_job(app, path, "cancelled", pct, Some(note));
}

#[tauri::command]
pub fn pause_compress(app: AppHandle, path: String) -> Result<(), String> {
    let Some(pid) = resume_live_pid(&app, &path) else {
        mark_interrupted(&app, &path, &err!("compress.interrupted"));
        return Ok(());
    };
    if !suspend_proc(true, pid) {
        mark_interrupted(&app, &path, &err!("compress.ended"));
        return Ok(());
    }
    COMPRESS_PAUSED.store(true, Ordering::SeqCst);
    let pct = job_progress_of(&app, &path);
    set_job(&app, &path, "paused", pct, None);
    Ok(())
}

#[tauri::command]
pub fn resume_compress(app: AppHandle, path: String) -> Result<(), String> {
    let Some(pid) = resume_live_pid(&app, &path) else {
        mark_interrupted(&app, &path, &err!("compress.interrupted"));
        return Ok(());
    };
    if !suspend_proc(false, pid) {
        mark_interrupted(&app, &path, &err!("compress.ended"));
        return Ok(());
    }
    COMPRESS_PAUSED.store(false, Ordering::SeqCst);
    let pct = job_progress_of(&app, &path);
    set_job(&app, &path, "running", pct, None);
    Ok(())
}

#[tauri::command]
pub fn cancel_compress(app: AppHandle, path: String, db: State<'_, DbState>) -> Result<(), String> {
    COMPRESS_WIPED.store(true, Ordering::SeqCst);
    COMPRESS_CANCELLED.store(true, Ordering::SeqCst);
    COMPRESS_PAUSED.store(false, Ordering::SeqCst);
    let pid = {
        let mut guard = COMPRESS_PID.lock().unwrap_or_else(|e| e.into_inner());
        guard.take()
    };
    if let Some(pid) = pid {
        let _ = suspend_proc(false, pid);
        kill_pid(pid);
    }
    for _ in 0..20 {
        if !COMPRESS_RUNNING.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let src_path = PathBuf::from(&path);
    let dir = src_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let stem = src_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let work_key: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let work_dir = dir.join(".annntube-work").join(&work_key);
    let _ = std::fs::remove_dir_all(&work_dir);
    // Drops `.annntube-work` too once no other job uses it (fails while not empty).
    if let Some(parent) = work_dir.parent() {
        let _ = std::fs::remove_dir(parent);
    }
    let out = dir.join(format!("{stem}.annntube.mp4"));
    if out.exists() {
        let done =
            db.0.lock()
                .ok()
                .and_then(|c| {
                    c.query_row(
                        "SELECT status FROM jobs WHERE path=?1",
                        params![path],
                        |r| r.get::<_, String>(0),
                    )
                    .ok()
                })
                .map(|s| s == "done")
                .unwrap_or(false);
        if !done {
            let _ = std::fs::remove_file(&out);
        }
    }
    if let Ok(conn) = db.0.lock() {
        let _ = conn.execute("DELETE FROM jobs WHERE path=?1", params![path]);
    }
    let _ = app.emit(
        "job://update",
        serde_json::json!({"path": path, "status": "wiped", "progress": 0.0, "error": null}),
    );
    Ok(())
}

pub fn reconcile_jobs(app: &AppHandle) {
    let Some(db) = app.try_state::<DbState>() else {
        return;
    };
    let stuck: Vec<(String, Option<i64>, String, f64)> = {
        let Ok(conn) = db.0.lock() else { return };
        let Ok(mut stmt) = conn.prepare(
            "SELECT path, pid, status, progress FROM jobs WHERE status IN ('queued','running','paused')",
        ) else {
            return;
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, f64>(3)?,
            ))
        }) else {
            return;
        };
        rows.flatten().collect()
    };

    for (path, pid, _status, pct) in stuck {
        match pid {
            Some(pid) if resume_live_pid(app, &path) == Some(pid as u32) => {
                let mut guard = COMPRESS_PID.lock().unwrap_or_else(|e| e.into_inner());
                *guard = Some(pid as u32);
                COMPRESS_PAUSED.store(true, Ordering::SeqCst);
                set_job(app, &path, "paused", pct, None);
            }
            _ => {
                mark_interrupted(app, &path, &err!("compress.stoppedMidway"));
            }
        }
    }
}

pub fn kill_active_ffmpeg_on_exit() {
    COMPRESS_CANCELLED.store(true, Ordering::SeqCst);
    let pid = {
        let guard = COMPRESS_PID.lock().unwrap_or_else(|e| e.into_inner());
        *guard
    };
    if let Some(pid) = pid {
        let _ = suspend_proc(false, pid);
        kill_pid(pid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_time_handles_ffmpeg_format() {
        assert_eq!(parse_time_to_secs("00:01:30.50"), Some(90.5));
        assert_eq!(parse_time_to_secs("01:00:00.00"), Some(3600.0));
        assert_eq!(parse_time_to_secs("invalid"), None);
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
    fn amf_output_is_scaled_to_aligned_sizes() {
        assert_eq!(
            video_filter(Av1Encoder::Amf),
            Some(
                "setsar=if(gt(sar\\,0)\\,sar\\,1),scale=w=max(64\\,trunc(iw/64)*64):h=max(16\\,round(ih/16)*16):flags=lanczos"
            )
        );
        assert_eq!(video_filter(Av1Encoder::SvtAv1), None);
    }

    #[test]
    fn audio_is_copied_only_when_mp4_can_hold_it() {
        assert_eq!(audio_args(Some("aac")), vec!["-c:a", "copy"]);
        assert_eq!(audio_args(Some("opus")), vec!["-c:a", "copy"]);
        assert_eq!(
            audio_args(Some("vorbis")),
            vec!["-c:a", "aac", "-b:a", "160k"]
        );
        assert_eq!(
            audio_args(Some("pcm_s16le")),
            vec!["-c:a", "aac", "-b:a", "160k"]
        );
        assert_eq!(audio_args(None), vec!["-an"]);
    }

    #[cfg(windows)]
    fn silent_child(secs: u32, print: bool) -> std::process::Child {
        let script = if print {
            format!("1..{secs} | % {{ Write-Output \"out_time=00:00:0$_.0\"; Start-Sleep -Milliseconds 200 }}")
        } else {
            format!("Start-Sleep -Seconds {secs}")
        };
        silent_cmd("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn a_silent_process_is_killed_as_stalled() {
        let mut child = silent_child(30, false);
        let t = std::time::Instant::now();
        let out = pump_progress(
            &mut child,
            Duration::from_secs(2),
            &|| false,
            &|| false,
            |_| {},
        );
        assert!(matches!(out, PumpOutcome::Stalled));
        assert!(t.elapsed() < Duration::from_secs(10));
        assert!(child.wait().is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn progress_lines_reach_the_callback_and_finish() {
        let mut child = silent_child(5, true);
        let mut seen = Vec::new();
        // Generous: a cold PowerShell on a busy CI runner can take several
        // seconds before its first line, which is not what is tested here.
        let out = pump_progress(
            &mut child,
            Duration::from_secs(60),
            &|| false,
            &|| false,
            |l| seen.extend(l.strip_prefix("out_time=").and_then(parse_time_to_secs)),
        );
        let _ = child.wait();
        assert!(matches!(out, PumpOutcome::Finished));
        assert_eq!(seen, vec![1.0, 2.0, 3.0, 4.0, 5.0]);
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
    fn target_bitrate_scales_and_clamps() {
        assert_eq!(target_bitrate_kbps("light", 1280, 720), 400);
        assert_eq!(target_bitrate_kbps("balanced", 1280, 720), 750);
        assert_eq!(target_bitrate_kbps("quality", 1280, 720), 1350);
        // 480p (854x480) ~ 0.444x of 720p -> ~333 kbps
        let b480 = target_bitrate_kbps("balanced", 854, 480);
        assert!(b480 > 300 && b480 < 360);
        // Clamped at floor 150 and ceiling 4000
        assert_eq!(target_bitrate_kbps("light", 160, 120), 150);
        assert_eq!(target_bitrate_kbps("quality", 3840, 2160), 4000);
    }

    #[test]
    fn encoder_args_support_all_hardware_and_cpu_backends() {
        for (enc, expected) in [
            (Av1Encoder::Nvenc, "av1_nvenc"),
            (Av1Encoder::Amf, "av1_amf"),
            (Av1Encoder::Qsv, "av1_qsv"),
            (Av1Encoder::D3d12va, "av1_d3d12va"),
            (Av1Encoder::SvtAv1, "libsvtav1"),
            (Av1Encoder::Libaom, "libaom-av1"),
        ] {
            let args = encoder_args(enc, 750);
            assert!(args.windows(2).any(|w| w == ["-c:v", expected]));
            assert!(args.windows(2).any(|w| w == ["-b:v", "750k"]));
        }
    }
}
