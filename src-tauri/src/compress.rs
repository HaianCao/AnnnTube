use crate::db::DbState;
use crate::scanner::probe_duration;
use crate::utils::{ffmpeg_path, ffprobe_path, now_ms, recycle_delete, run_output, silent_cmd};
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

pub fn encoder_args(encoder: Av1Encoder, bitrate_kbps: u32) -> Vec<String> {
    let b = format!("{bitrate_kbps}k");
    let max_b = format!("{}k", (bitrate_kbps as f64 * 1.5) as u32);
    let buf = format!("{}k", bitrate_kbps * 2);
    match encoder {
        Av1Encoder::Nvenc => vec![
            "-c:v", "av1_nvenc", "-preset", "p5", "-rc", "vbr",
            "-b:v", &b, "-maxrate", &max_b, "-bufsize", &buf,
        ],
        Av1Encoder::Amf => vec![
            "-c:v", "av1_amf", "-quality", "quality", "-rc", "hqvbr",
            "-b:v", &b, "-maxrate", &max_b, "-bufsize", &buf,
            "-preanalysis", "true", "-pa_lookahead_buffer_depth", "16",
            "-pa_caq_strength", "medium", "-pa_static_scene_detection_enable", "true",
        ],
        Av1Encoder::Qsv => vec![
            "-c:v", "av1_qsv", "-preset", "medium",
            "-b:v", &b, "-maxrate", &max_b, "-bufsize", &buf,
        ],
        Av1Encoder::D3d12va => vec![
            "-c:v", "av1_d3d12va",
            "-b:v", &b, "-maxrate", &max_b, "-bufsize", &buf,
        ],
        Av1Encoder::SvtAv1 => vec![
            "-c:v", "libsvtav1", "-preset", "8",
            "-b:v", &b, "-maxrate", &max_b,
        ],
        Av1Encoder::Libaom => vec![
            "-c:v", "libaom-av1", "-cpu-used", "6", "-row-mt", "1", "-tiles", "2x2",
            "-b:v", &b,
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

fn video_dims(path: &Path) -> (u32, u32) {
    let mut c = silent_cmd(ffprobe_path());
    c.args([
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=width,height",
        "-of",
        "csv=p=0",
    ])
    .arg(path);
    if let Some(out) = run_output(c) {
        let mut it = out.trim().split(',');
        let w = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(1280);
        let h = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(720);
        return (w, h);
    }
    (1280, 720)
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
    seg_start_global: f64,
    total_dur: f64,
    bitrate_kbps: u32,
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
    .args(["-t", &format!("{SEG_SECS:.3}")])
    .args(&enc_args)
    .args([
        "-c:a",
        "copy",
        "-progress",
        "pipe:1",
    ])
    .arg(seg_out)
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let child = cmd
        .spawn()
        .map_err(|e| format!("Không khởi chạy được ffmpeg: {e}"))?;
    let pid = child.id();
    {
        let mut guard = COMPRESS_PID.lock().unwrap();
        *guard = Some(pid);
    }
    set_job_pid(app, &src.to_string_lossy(), Some(pid));
    {
        let mut guard = COMPRESS_CHILD.lock().unwrap();
        *guard = Some(child);
    }
    let err_buf: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let mut guard = COMPRESS_CHILD.lock().unwrap();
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
        let mut guard = COMPRESS_CHILD.lock().unwrap();
        guard.take()
    };
    let child_ref = took_child.as_mut().unwrap();
    if let Some(stdout) = child_ref.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if let Some(t) = line.strip_prefix("out_time=") {
                if let Some(secs) = parse_time_to_secs(t.trim()) {
                    if total_dur > 0.0 {
                        let pct = ((seg_start_global + secs) / total_dur * 100.0).clamp(0.0, 100.0);
                        let path_str = src.to_string_lossy();
                        set_job(app, &path_str, "running", pct, None);
                    }
                }
            }
            if COMPRESS_CANCELLED.load(Ordering::SeqCst) {
                break;
            }
            if COMPRESS_PAUSED.load(Ordering::SeqCst) {
                while COMPRESS_PAUSED.load(Ordering::SeqCst)
                    && !COMPRESS_CANCELLED.load(Ordering::SeqCst)
                {
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }
    }
    let status = took_child.as_mut().unwrap().wait();
    {
        let mut guard = COMPRESS_PID.lock().unwrap();
        *guard = None;
    }
    set_job_pid(app, &src.to_string_lossy(), None);
    COMPRESS_PAUSED.store(false, Ordering::SeqCst);
    if COMPRESS_CANCELLED.load(Ordering::SeqCst) {
        return Err("cancelled".to_string());
    }
    std::thread::sleep(Duration::from_millis(120));
    if !matches!(status, Ok(s) if s.success()) {
        let tail = err_tail(&err_buf);
        let t: String = tail.chars().take(300).collect();
        return Err(if t.trim().is_empty() {
            "ffmpeg nén lỗi (exit không thành công)".to_string()
        } else {
            format!("ffmpeg: {t}")
        });
    }
    Ok(())
}
