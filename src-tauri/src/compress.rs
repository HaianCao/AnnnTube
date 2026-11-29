use crate::db::DbState;
use crate::scanner::probe_duration;
use crate::utils::{
    ffmpeg_path, ffprobe_path, is_audio_only_path, now_ms, recycle_delete, run_output, silent_cmd,
};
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
        let w = it
            .next()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(1280);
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
    .args(["-c:a", "copy", "-progress", "pipe:1"])
    .arg(seg_out)
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let child = cmd
        .spawn()
        .map_err(|e| format!("Không khởi chạy được ffmpeg: {e}"))?;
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
        return Err("Không lấy được tiến trình ffmpeg".to_string());
    };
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

    let dur = probe_duration(&src);
    if dur <= 0.0 {
        set_job(
            &app,
            &src_str,
            "error",
            0.0,
            Some("Không đọc được thời lượng video"),
        );
        return;
    }
    let (w, h) = video_dims(&src);
    let kbps = target_bitrate_kbps(&preset, w, h);
    let n_segs = ((dur + SEG_SECS - 1.0) / SEG_SECS).ceil() as u32;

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
            Some(&format!("Không tạo được thư mục tạm: {e}")),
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
                Some("Đã dừng — mở app lên bấm Nén lại để chạy tiếp từ đoạn này"),
            );
            return;
        }
        let seg = work_dir.join(format!("seg-{i:04}.mp4"));
        let expected_dur = (dur - i as f64 * SEG_SECS).min(SEG_SECS);
        let min_valid_dur = (expected_dur * 0.85).max(0.5);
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
        match encode_segment(&app, &src, &seg, start, start, dur, kbps) {
            Ok(()) => {}
            Err(e) if e == "cancelled" => {
                let _ = std::fs::remove_file(&seg);
                set_job(
                    &app,
                    &src_str,
                    "cancelled",
                    (i as f64 / n_segs as f64) * 100.0,
                    Some("Đã dừng — mở app lên bấm Nén lại để chạy tiếp từ đoạn này"),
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
            Some("Không ghi được danh sách đoạn ghép"),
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
    if !matches!(mux, Ok(s) if s.success()) || probe_duration(&tmp_out) <= 0.0 {
        set_job(&app, &src_str, "error", 99.0, Some("Ghép các đoạn nén lỗi"));
        return;
    }
    if std::fs::rename(&tmp_out, &out).is_err() {
        if let Err(e) = std::fs::copy(&tmp_out, &out) {
            set_job(
                &app,
                &src_str,
                "error",
                99.0,
                Some(&format!(
                    "Không lưu được file đích (kiểm tra dung lượng ổ đĩa): {e}"
                )),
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
            Some("File sau nén không tồn tại, giữ nguyên file gốc"),
        );
        return;
    }
    let _ = std::fs::remove_dir_all(&work_dir);
    let _ = recycle_delete(&src);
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
    set_job(&app, &src_str, "done", 100.0, None);
}

#[tauri::command]
pub fn start_compress(app: AppHandle, path: String, preset: String) -> Result<(), String> {
    if path.to_lowercase().ends_with(".annntube.mp4") {
        return Err("File này đã được nén trước đó".to_string());
    }
    let src = PathBuf::from(&path);
    if is_audio_only_path(&src) {
        return Err("File âm thanh không cần nén video AV1".to_string());
    }
    if COMPRESS_RUNNING.swap(true, Ordering::SeqCst) {
        return Err("Đang nén một video khác — chờ xong hoặc huỷ trước".to_string());
    }
    if !src.exists() {
        COMPRESS_RUNNING.store(false, Ordering::SeqCst);
        return Err("File gốc không còn tồn tại".to_string());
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
        mark_interrupted(
            &app,
            &path,
            "Tiến trình nén đã dừng (app tắt/máy tắt) — bấm Nén tiếp để chạy tiếp từ đoạn dở",
        );
        return Ok(());
    };
    if !suspend_proc(true, pid) {
        mark_interrupted(
            &app,
            &path,
            "Tiến trình nén vừa kết thúc — bấm Nén tiếp để chạy tiếp từ đoạn dở",
        );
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
        mark_interrupted(
            &app,
            &path,
            "Tiến trình nén đã dừng (app tắt/máy tắt) — bấm Nén tiếp để chạy tiếp từ đoạn dở",
        );
        return Ok(());
    };
    if !suspend_proc(false, pid) {
        mark_interrupted(
            &app,
            &path,
            "Tiến trình nén vừa kết thúc — bấm Nén tiếp để chạy tiếp từ đoạn dở",
        );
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
                mark_interrupted(
                    app,
                    &path,
                    "Đã dừng giữa chừng (đóng app/tắt máy) — bấm Nén tiếp để chạy tiếp từ đoạn dở",
                );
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
