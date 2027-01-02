//! Downloading a video into the library: one at a time, the others waiting
//! their turn in the order they were asked for.

use super::*;
use std::collections::VecDeque;

/// What a download leaves free on the disk it writes to, for the system and
/// other apps: none starts below it, and one running stops when it gets there.
pub const DISK_RESERVE: u64 = 1 << 30;
/// How often a running download checks the disk.
const DISK_CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
/// Why the running download was stopped for lack of room, as its error.
static STOPPED_FOR: Mutex<Option<String>> = Mutex::new(None);

/// Whether a disk with `free` bytes has room for a download to go on (one the
/// system cannot measure is let through).
pub fn has_room(free: Option<u64>) -> bool {
    match free {
        Some(free) => free > DISK_RESERVE,
        None => true,
    }
}

fn gigabytes(bytes: Option<u64>) -> String {
    format!("{:.1} GB", bytes.unwrap_or(0) as f64 / (1u64 << 30) as f64)
}

fn disk_full(free: Option<u64>) -> String {
    err!(
        "download.diskFull",
        free = gigabytes(free),
        reserve = gigabytes(Some(DISK_RESERVE))
    )
}

fn too_big(needed: u64, free: Option<u64>) -> String {
    err!(
        "download.tooBig",
        need = gigabytes(Some(needed)),
        free = gigabytes(free),
        reserve = gigabytes(Some(DISK_RESERVE))
    )
}

/// Stops the running download because the disk has no room for it.
fn stop_for(reason: String) {
    if let Ok(mut g) = STOPPED_FOR.lock() {
        g.get_or_insert(reason);
    }
    stop_running();
}

/// Checks, at most once a second, whether the disk holding `dir` still has
/// room for a download that wrote `written` of the `needed` bytes it takes,
/// and stops the download when not.
struct RoomCheck {
    dir: PathBuf,
    last: Option<std::time::Instant>,
    stopped: bool,
}

impl RoomCheck {
    fn new(dir: &Path) -> Self {
        RoomCheck {
            dir: dir.to_path_buf(),
            last: None,
            stopped: false,
        }
    }

    fn check(&mut self, written: u64, needed: u64, now: bool) {
        if self.stopped
            || (!now
                && self
                    .last
                    .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(1)))
        {
            return;
        }
        self.last = Some(std::time::Instant::now());
        let free = crate::platform::free_space(&self.dir);
        if !dlsize::has_room_for(free, written, needed) {
            self.stopped = true;
            // What the disk had before this download wrote to it.
            stop_for(too_big(needed, free.map(|f| f + written)));
        }
    }
}

/// Stops the running download's process.
fn stop_running() {
    DOWNLOAD_CANCELLED.store(true, Ordering::SeqCst);
    let pid = DOWNLOAD_PID.lock().ok().and_then(|mut g| g.take());
    if let Some(pid) = pid {
        kill_tree(pid);
    }
}

/// Makes `child` the process a cancel stops. A cancel that came while it was
/// starting found nothing to stop, so it is stopped here.
fn set_running(child: &std::process::Child) {
    if let Ok(mut g) = DOWNLOAD_PID.lock() {
        *g = Some(child.id());
    }
    if DOWNLOAD_CANCELLED.load(Ordering::SeqCst) {
        stop_running();
    }
}

/// Watches the disk while the download `id` runs: when it is about to fill
/// up, stops that download and drops the ones waiting, which would fail too.
fn watch_disk(id: String, dir: PathBuf) {
    std::thread::spawn(move || loop {
        std::thread::sleep(DISK_CHECK_EVERY);
        let still_running = DOWNLOAD_RUNNING.load(Ordering::SeqCst)
            && DOWNLOAD_CURRENT
                .lock()
                .map(|g| g.as_deref() == Some(id.as_str()))
                .unwrap_or(false);
        if !still_running {
            return;
        }
        let free = crate::platform::free_space(&dir);
        if !has_room(free) {
            if let Ok(mut q) = DOWNLOAD_QUEUE.lock() {
                q.clear();
            }
            stop_for(disk_full(free));
            return;
        }
    });
}

/// Downloads waiting for their turn, by id, oldest first.
static DOWNLOAD_QUEUE: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
/// Taken by the download whose turn it is, from leaving the queue until it ends.
static DOWNLOAD_TURN: AtomicBool = AtomicBool::new(false);
/// The id of the download that has the turn, for the job it starts.
static DOWNLOAD_CURRENT: Mutex<Option<String>> = Mutex::new(None);

struct TurnGuard;

impl Drop for TurnGuard {
    fn drop(&mut self) {
        if let Ok(mut g) = DOWNLOAD_CURRENT.lock() {
            *g = None;
        }
        DOWNLOAD_TURN.store(false, Ordering::SeqCst);
    }
}

/// Puts the download `id` at the end of the queue.
fn join_queue(id: &str) {
    if let Ok(mut q) = DOWNLOAD_QUEUE.lock() {
        q.push_back(id.to_string());
    }
}

/// Where the download `id` stands: `Some(true)` when it is first in line and
/// no download has the turn (it then has it, and a cancel from then on is its),
/// `Some(false)` while it waits, `None` once it left the queue (cancelled).
fn take_turn(id: &str) -> Option<bool> {
    let mut q = DOWNLOAD_QUEUE.lock().ok()?;
    if !q.iter().any(|x| x == id) {
        return None;
    }
    if q.front().map(String::as_str) == Some(id)
        && DOWNLOAD_TURN
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    {
        q.pop_front();
        // Set while the queue is still held: a cancel sees this download either
        // waiting or current, never in between, and one that comes later is not
        // wiped out by a clearing that comes too late.
        if let Ok(mut g) = DOWNLOAD_CURRENT.lock() {
            *g = Some(id.to_string());
        }
        DOWNLOAD_CANCELLED.store(false, Ordering::SeqCst);
        return Some(true);
    }
    Some(false)
}

/// Takes the download `id` out of the queue; whether it was waiting there.
fn leave_queue(id: &str) -> bool {
    DOWNLOAD_QUEUE
        .lock()
        .map(|mut q| {
            let before = q.len();
            q.retain(|x| x != id);
            q.len() != before
        })
        .unwrap_or(false)
}

pub(super) static DOWNLOAD_PID: Mutex<Option<u32>> = Mutex::new(None);

pub(super) static DOWNLOAD_RUNNING: AtomicBool = AtomicBool::new(false);

pub(super) static DOWNLOAD_CANCELLED: AtomicBool = AtomicBool::new(false);

pub(super) struct DownloadRunningGuard;

impl Drop for DownloadRunningGuard {
    fn drop(&mut self) {
        DOWNLOAD_RUNNING.store(false, Ordering::SeqCst);
        if let Ok(mut g) = DOWNLOAD_PID.lock() {
            *g = None;
        }
    }
}

/// File name for a download: the cleaned title when we have one (yt-dlp's raw title
/// can carry counters, see `details::clean_title`), else yt-dlp's own. Escaped for
/// yt-dlp's output template and stripped of characters Windows forbids.
pub fn download_name_template(title: Option<&str>) -> String {
    match title.and_then(plain_file_name) {
        Some(name) => format!("{} [%(id)s].%(ext)s", name.replace('%', "%%")),
        None => "%(title).120B [%(id)s].%(ext)s".into(),
    }
}

/// The largest finished media file in a download's own temp folder.
pub(super) fn finished_file_in(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && !crate::platform::is_temp_file(p))
        .filter(|p| {
            // yt-dlp's unmerged parts look like `name.f137.mp4`.
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            !stem.rsplit('.').next().is_some_and(|x| {
                x.starts_with('f') && x[1..].chars().all(|c| c.is_ascii_digit()) && x.len() > 1
            })
        })
        .max_by_key(|p| p.metadata().map(|m| m.len()).unwrap_or(0))
}

/// Deletes what downloads interrupted by closing the app left in `dir`; only
/// those from before `before`, when it is given.
pub fn remove_interrupted_downloads(dir: &Path, before: Option<std::time::SystemTime>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        if e.file_name()
            .to_string_lossy()
            .starts_with(".annntube-tmp-dl-")
            && path.is_dir()
            && before.is_none_or(|t| crate::cleanup::older_than(&path, t))
        {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

pub(super) fn remove_dir_with_retry(dir: &Path) {
    // Killed processes can hold their files for a moment on Windows.
    for _ in 0..10 {
        if std::fs::remove_dir_all(dir).is_ok() || !dir.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

pub fn default_ytdlp_download(
    ctx: &PluginContext<'_>,
    url: &str,
    dest_dir: &Path,
    title: Option<&str>,
) -> Result<String, String> {
    let job = DownloadJob::start(ctx.app, dest_dir, title.unwrap_or(url))?;
    let output_tpl = job
        .work_dir
        .join(download_name_template(title))
        .to_string_lossy()
        .to_string();
    let mut cookies_failed = false;
    let mut result = run_ytdlp(ctx, &job, dest_dir, url, &output_tpl, &mut cookies_failed);
    if cookies_failed && !DOWNLOAD_CANCELLED.load(Ordering::SeqCst) {
        // A public video downloads without them.
        result = run_ytdlp(ctx, &job, dest_dir, url, &output_tpl, &mut cookies_failed);
    }
    if ctx.cookies.any()
        && !DOWNLOAD_CANCELLED.load(Ordering::SeqCst)
        && result.as_ref().is_err_and(|e| super::found_no_format(e))
    {
        let mut apart = ctx.clone();
        apart.cookies = super::Cookies::None;
        result = run_ytdlp(
            &apart,
            &job,
            dest_dir,
            url,
            &output_tpl,
            &mut cookies_failed,
        )
        .or(result);
    }
    job.finish(dest_dir, result)
}

/// One run of yt-dlp for `job`: the finished file, still in the work folder.
/// `cookies_failed` tells that the browser's cookies could not be read.
fn run_ytdlp(
    ctx: &PluginContext<'_>,
    job: &DownloadJob<'_>,
    dest_dir: &Path,
    url: &str,
    output_tpl: &str,
    cookies_failed: &mut bool,
) -> Result<PathBuf, String> {
    let emit =
        |status: &str, progress: f64, extra: serde_json::Value| job.emit(status, progress, extra);

    let (mut cmd, _temp) = engine_cmd(&ctx.ytdlp_bin);
    cmd.args([
        "-f",
        "bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4]/bv*+ba/b",
        "--merge-output-format",
        "mp4",
        "--newline",
        // `--print` below makes yt-dlp quiet, which also hides progress lines;
        // this brings them back so the download bar moves.
        "--progress",
        "--no-playlist",
        "--no-warnings",
        // Stops at a piece that never comes, rather than fetch all the others
        // for a video that is not kept anyway.
        "--abort-on-unavailable-fragments",
        // Keep the download time as the file date, so it shows up as recently added.
        "--no-mtime",
        "-o",
        output_tpl,
        "--print",
        "after_move:filepath",
        // How big each file is going to be, before any is written.
        "--print",
        dlsize::PRINT_SIZES[0],
        "--print",
        dlsize::PRINT_SIZES[1],
    ]);
    let _cookies = ctx.cookies.apply(ctx.app, &mut cmd);
    apply_extra_args(&mut cmd, ctx);
    let ff = ffmpeg_path();
    if let Some(dir) = ff.parent().filter(|p| !p.as_os_str().is_empty()) {
        cmd.args(["--ffmpeg-location"]).arg(dir);
    }
    // Last, after "--": a link can never be read as an option.
    cmd.args(["--", url]);

    let spawned = own_group(&mut cmd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => return Err(err!("ytdlp.start", e = e)),
    };
    set_running(&child);
    let err_lines = collect_stderr(&mut child);

    let mut final_path: Option<PathBuf> = None;
    let mut size_line: Option<String> = None;
    let mut tracker = dlsize::Tracker::new(None);
    let mut room = RoomCheck::new(dest_dir);
    if let Some(stdout) = child.stdout.take() {
        for line in lines_of(stdout) {
            let t = line.trim();
            if let Some(size) = t.strip_prefix(dlsize::SIZE_LINE) {
                size_line = Some(size.to_string());
            } else if let Some(parts) = t.strip_prefix(dlsize::PARTS_LINE) {
                // Both sizes are printed before anything is downloaded.
                let plan = size_line
                    .as_deref()
                    .and_then(|s| dlsize::plan_from(s, Some(parts)));
                if let Some(p) = &plan {
                    room.check(0, p.needed(), true);
                }
                tracker = dlsize::Tracker::new(plan);
            } else if let Some(p) = dlsize::parse_progress(t) {
                let snap = tracker.update(&p);
                emit("running", snap.percent, snap.json());
                let needed = match &tracker.plan {
                    Some(plan) => Some(plan.needed()),
                    None => snap.total.map(|t| dlsize::needed(t, tracker.merged())),
                };
                if let Some(needed) = needed {
                    room.check(snap.written, needed, false);
                }
            } else if !t.is_empty() && Path::new(t).is_file() {
                final_path = Some(PathBuf::from(t));
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string());
    if let Ok(mut g) = DOWNLOAD_PID.lock() {
        *g = None;
    }
    let ok = matches!(status, Ok(s) if s.success());
    match (ok, final_path) {
        (true, Some(tmp)) => Ok(tmp),
        (true, None) => finished_file_in(&job.work_dir).ok_or_else(|| err!("download.noOutput")),
        (false, _) => {
            let printed = err_lines.lock().map(|l| l.join("\n")).unwrap_or_default();
            *cookies_failed = ctx.cookies.failed_to_read(&printed);
            Err(failure_message(&err_lines, |l| l.contains("ERROR")))
        }
    }
}

/// The common part of every download: one at a time, a hidden work folder the
/// library scanner ignores (so a cancelled or failed download leaves nothing
/// behind), and progress events for the download dock.
pub(super) struct DownloadJob<'a> {
    app: &'a AppHandle,
    id: String,
    label: String,
    work_dir: PathBuf,
    _guard: DownloadRunningGuard,
}

impl<'a> DownloadJob<'a> {
    fn start(app: &'a AppHandle, dest_dir: &Path, label: &str) -> Result<Self, String> {
        // Cancelled while the source was still finding the video.
        if DOWNLOAD_CANCELLED.load(Ordering::SeqCst) {
            return Err(err!("download.cancelled"));
        }
        if DOWNLOAD_RUNNING.swap(true, Ordering::SeqCst) {
            return Err(err!("download.busy"));
        }
        let guard = DownloadRunningGuard;
        let free = crate::platform::free_space(dest_dir);
        if !has_room(free) {
            return Err(disk_full(free));
        }
        // Only one download runs at a time, so any other is a leftover.
        remove_interrupted_downloads(dest_dir, None);
        let id = DOWNLOAD_CURRENT
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .unwrap_or_else(|| format!("dl-{}", now_ms()));
        let work_dir = dest_dir.join(format!(".annntube-tmp-{id}"));
        std::fs::create_dir_all(&work_dir).map_err(|e| err!("download.tempDir", e = e))?;
        if let Ok(mut g) = STOPPED_FOR.lock() {
            *g = None;
        }
        watch_disk(id.clone(), dest_dir.to_path_buf());
        let job = DownloadJob {
            app,
            id,
            label: label.to_string(),
            work_dir,
            _guard: guard,
        };
        job.emit("running", 0.0, serde_json::json!({}));
        Ok(job)
    }

    fn emit(&self, status: &str, progress: f64, extra: serde_json::Value) {
        let mut payload = serde_json::json!({ "id": self.id, "title": self.label, "status": status, "progress": progress });
        if let (Some(p), Some(e)) = (payload.as_object_mut(), extra.as_object()) {
            p.extend(e.clone());
        }
        let _ = self.app.emit("download://update", payload);
    }

    /// Moves the finished file from the work folder into the library.
    fn finish(self, dest_dir: &Path, result: Result<PathBuf, String>) -> Result<String, String> {
        if let Ok(mut g) = DOWNLOAD_PID.lock() {
            *g = None;
        }
        if DOWNLOAD_CANCELLED.load(Ordering::SeqCst) {
            remove_dir_with_retry(&self.work_dir);
            if let Some(e) = STOPPED_FOR.lock().ok().and_then(|mut g| g.take()) {
                self.emit("error", 0.0, serde_json::json!({ "error": e }));
                return Err(e);
            }
            self.emit("cancelled", 0.0, serde_json::json!({}));
            return Err(err!("download.cancelled"));
        }
        let moved = result.and_then(|tmp| {
            let name = tmp
                .file_name()
                .map(|n| n.to_os_string())
                .unwrap_or_default();
            let dest = crate::scanner::unique_dest(dest_dir, &name);
            std::fs::rename(&tmp, &dest)
                .map(|_| dest)
                .map_err(|e| err!("download.move", e = e))
        });
        remove_dir_with_retry(&self.work_dir);
        match moved {
            Ok(dest) => {
                let path = dest.to_string_lossy().to_string();
                self.emit("done", 100.0, serde_json::json!({ "path": path }));
                Ok(path)
            }
            Err(e) => {
                self.emit("error", 0.0, serde_json::json!({ "error": e }));
                Err(e)
            }
        }
    }
}

/// The error of a failed download, with the most telling line the tool printed.
pub(super) fn failure_message(
    lines: &Mutex<Vec<String>>,
    telling: impl Fn(&str) -> bool,
) -> String {
    let tail = lines
        .lock()
        .ok()
        .and_then(|v| {
            v.iter()
                .rev()
                .find(|l| telling(l))
                .or_else(|| v.last())
                .cloned()
        })
        .unwrap_or_default();
    let tail: String = tail.trim().chars().take(240).collect();
    if tail.is_empty() {
        err!("download.failed")
    } else {
        err!("download.failedWith", detail = tail)
    }
}

/// Keeps the last 50 lines a child writes to stderr.
pub(super) fn collect_stderr(
    child: &mut std::process::Child,
) -> std::sync::Arc<Mutex<Vec<String>>> {
    let lines: std::sync::Arc<Mutex<Vec<String>>> = Default::default();
    if let Some(stderr) = child.stderr.take() {
        let buf = lines.clone();
        std::thread::spawn(move || {
            for line in lines_of(stderr) {
                if let Ok(mut v) = buf.lock() {
                    v.push(line);
                    if v.len() > 50 {
                        v.remove(0);
                    }
                }
            }
        });
    }
    lines
}

/// Whether ffmpeg says that some of what it read never came. It makes a file
/// of the rest all the same, and calls that a success.
fn tells_of_a_loss(line: &str) -> bool {
    [
        "Error during demuxing",
        "ends prematurely",
        "Failed to open segment",
        "failed too many times",
    ]
    .iter()
    .any(|t| line.contains(t))
}

/// Downloads what an extension's own `resolve()` found, for sources yt-dlp
/// cannot read. ffmpeg reads the streams through the app's proxy, which adds
/// the headers the source needs and handles HLS and picky CDNs the same way as
/// playback, then copies video and audio (no re-encoding) into one file.
pub fn download_resolved(
    ctx: &PluginContext<'_>,
    info: &RemoteStreamInfo,
    dest_dir: &Path,
    title: Option<&str>,
) -> Result<String, String> {
    let name = title
        .filter(|t| !t.trim().is_empty())
        .unwrap_or(&info.title);
    let job = DownloadJob::start(
        ctx.app,
        dest_dir,
        if name.is_empty() {
            &info.webpage_url
        } else {
            name
        },
    )?;
    let proxy = |u: &str| {
        crate::server::remote_proxy_url(
            u.to_string(),
            info.referer.clone(),
            info.user_agent.clone(),
            info.stream_session.clone(),
        )
    };
    let mut video = proxy(&info.stream_url);
    let mut audio = info.audio_url.as_deref().map(proxy);
    if let Some((picture, sound)) = crate::server::best_hls_streams(&video) {
        video = picture;
        audio = audio.or(sound);
    }
    let file_stem = plain_file_name(name).unwrap_or_else(|| "video".into());
    let lost = AtomicBool::new(false);
    let run = |ext: &str| -> Result<PathBuf, String> {
        let out = job.work_dir.join(format!("{file_stem}.{ext}"));
        let mut cmd = silent_cmd(ffmpeg_path());
        cmd.args([
            "-hide_banner",
            "-nostdin",
            "-nostats",
            "-loglevel",
            // Pieces that are passed over are only worth a warning to it.
            "level+warning",
            "-y",
        ]);
        cmd.args(["-progress", "pipe:1"]);
        cmd.arg("-i").arg(&video);
        if let Some(a) = &audio {
            cmd.arg("-i").arg(a);
            cmd.args(["-map", "0:v:0", "-map", "1:a:0"]);
        }
        cmd.args(["-c", "copy"]);
        if ext == "mp4" {
            cmd.args(["-movflags", "+faststart"]);
        }
        cmd.arg(&out);
        let mut child = own_group(&mut cmd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| err!("ffmpeg.start", e = e))?;
        set_running(&child);
        let errors = child.stderr.take().map(|stderr| {
            std::thread::spawn(move || {
                let (mut lines, mut loss) = (Vec::new(), false);
                for line in lines_of(stderr) {
                    if !loss && tells_of_a_loss(&line) {
                        eprintln!("[download] part of it is missing: {line}");
                        loss = true;
                    }
                    if line.contains("[error]") || line.contains("[fatal]") {
                        lines = vec![line.replace("[error] ", "").replace("[fatal] ", "")];
                    }
                }
                (lines, loss)
            })
        });
        if let Some(stdout) = child.stdout.take() {
            let mut last = -1.0;
            let mut written = 0u64;
            let started = std::time::Instant::now();
            let mut room = RoomCheck::new(dest_dir);
            for line in lines_of(stdout) {
                if let Some(n) = line
                    .strip_prefix("total_size=")
                    .and_then(|n| n.trim().parse().ok())
                {
                    written = n;
                } else if let Some(pct) = ffmpeg_progress(&line, info.duration) {
                    // The whole file, from what is written for the part of
                    // the video copied so far.
                    let (total, upper) = dlsize::ffmpeg_estimate(written, pct);
                    if let Some(upper) = upper {
                        room.check(written, dlsize::needed(upper, false), false);
                    }
                    if pct - last >= 0.5 {
                        last = pct;
                        let secs = started.elapsed().as_secs_f64();
                        let speed = (secs >= 1.0).then_some((written as f64 / secs) as u64);
                        let snap = dlsize::Snapshot {
                            percent: pct,
                            written,
                            total,
                            speed,
                            eta: match (total, speed) {
                                (Some(t), Some(s)) if s > 0 => Some(t.saturating_sub(written) / s),
                                _ => None,
                            },
                        };
                        job.emit("running", pct, snap.json());
                    }
                }
            }
        }
        let ok = matches!(child.wait(), Ok(s) if s.success());
        let (lines, loss) = errors
            .and_then(|reader| reader.join().ok())
            .unwrap_or_default();
        if ok && !loss && out.is_file() {
            return Ok(out);
        }
        lost.store(loss, Ordering::SeqCst);
        let _ = std::fs::remove_file(&out);
        Err(if loss {
            err!("download.cutShort")
        } else {
            failure_message(&Mutex::new(lines), |_| true)
        })
    };
    // MP4 plays everywhere; streams whose codecs MP4 cannot hold go into MKV.
    // What did not come does not fit better into another file.
    let hopeless = || DOWNLOAD_CANCELLED.load(Ordering::SeqCst) || lost.load(Ordering::SeqCst);
    let result = match run("mp4") {
        Err(_) if !hopeless() => run("mkv"),
        r => r,
    };
    job.finish(dest_dir, result)
}

/// Percent done from one line of ffmpeg's `-progress` output.
pub(super) fn ffmpeg_progress(line: &str, duration: f64) -> Option<f64> {
    let us: f64 = line
        .strip_prefix("out_time_us=")
        .or_else(|| line.strip_prefix("out_time_ms="))?
        .trim()
        .parse()
        .ok()?;
    if duration <= 0.0 || us < 0.0 {
        return None;
    }
    Some((us / 1_000_000.0 / duration * 100.0).clamp(0.0, 99.0))
}

/// Longest file name made from a title, before the id and the extension are
/// added. Linux and macOS allow 255 bytes for the whole name, and a letter may
/// take three of them.
const MAX_NAME_CHARS: usize = 100;
const MAX_NAME_BYTES: usize = 200;

/// Names Windows keeps for devices, whatever the extension.
fn is_reserved_name(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or_default().trim_end();
    let base = base.to_ascii_uppercase();
    matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.ends_with(|c: char| c.is_ascii_digit()))
}

/// A title made safe as a file name on every system, or None if nothing is left.
pub(super) fn plain_file_name(title: &str) -> Option<String> {
    let clean: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let clean = clean.trim_matches(|c| c == '.' || c == ' ');
    let mut short = String::new();
    for c in clean.chars().take(MAX_NAME_CHARS) {
        if short.len() + c.len_utf8() > MAX_NAME_BYTES {
            break;
        }
        short.push(c);
    }
    let mut short = short.trim_end().to_string();
    if is_reserved_name(&short) {
        short.insert(0, '_');
    }
    (!short.is_empty()).then_some(short)
}

#[tauri::command]
pub fn cancel_download(id: Option<String>) -> Result<(), String> {
    match &id {
        // A download still waiting just leaves the queue.
        Some(id) if leave_queue(id) => return Ok(()),
        // Another than the one running: nothing to stop.
        Some(id)
            if DOWNLOAD_CURRENT
                .lock()
                .map(|g| g.as_deref() != Some(id.as_str()))
                .unwrap_or(true) =>
        {
            return Ok(());
        }
        Some(_) => {}
        // All of them (the app is closing).
        None => {
            if let Ok(mut q) = DOWNLOAD_QUEUE.lock() {
                q.clear();
            }
        }
    }
    stop_running();
    Ok(())
}

#[tauri::command]
pub async fn plugin_download(
    app: AppHandle,
    db: State<'_, DbState>,
    url: String,
    dest_dir: String,
    title: Option<String>,
) -> Result<String, String> {
    let adapter = find_enabled_adapter(&app, &db, &url).ok_or_else(|| err!("link.noSource"))?;
    let info = adapter.info();
    let (log_as, log_url) = (info.id.clone(), url.clone());
    let cookies = get_plugin_cookies(&db, &info);
    // A source with its own resolve() downloads with ffmpeg, without yt-dlp.
    if info.needs_engine {
        ensure_engine(&app).await?;
    }

    // Waits its turn, shown in the corner meanwhile.
    let id = format!(
        "dl-{}-{}",
        now_ms(),
        NEXT_DOWNLOAD.fetch_add(1, Ordering::SeqCst)
    );
    let label = title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| url.clone());
    let emitter = app.clone();
    let say = |status: &str| {
        let _ = emitter.emit(
            "download://update",
            serde_json::json!({ "id": id, "title": label, "status": status, "progress": 0.0 }),
        );
    };
    join_queue(&id);
    say("queued");
    let app_handle = app.clone();
    let turn_id = id.clone();
    let turn_label = label.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        loop {
            match take_turn(&turn_id) {
                Some(true) => break,
                Some(false) => std::thread::sleep(std::time::Duration::from_millis(250)),
                None => return Err(err!("download.cancelled")),
            }
        }
        let _turn = TurnGuard;
        // Its turn: the source may take a while to say where the video is
        // (an extension's resolve()) before the download itself starts.
        let _ = app.emit(
            "download://update",
            serde_json::json!({ "id": turn_id, "title": turn_label, "status": "preparing", "progress": 0.0 }),
        );
        let ctx = PluginContext::new(&app, ytdlp_path(&app), cookies);
        adapter.download(&ctx, &url, Path::new(&dest_dir), title.as_deref())
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    match res {
        Ok(path) => {
            crate::db::record_managed_file(&app_handle, &path);
            Ok(path)
        }
        Err(e) => {
            // Its note leaves the corner (a job that started said so already).
            leave_queue(&id);
            let cancelled = e == err!("download.cancelled");
            if !cancelled {
                super::logs::error(&log_as, &format!("download {log_url}: {e}"));
            }
            say(if cancelled { "cancelled" } else { "error" });
            Err(e)
        }
    }
}

static NEXT_DOWNLOAD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_download_needs_room_left_on_the_disk() {
        assert!(has_room(Some(5 << 30)));
        assert!(!has_room(Some(DISK_RESERVE)));
        assert!(!has_room(Some(200 << 20)));
        assert!(has_room(None), "a disk the system cannot measure");
        assert_eq!(gigabytes(Some(3 << 29)), "1.5 GB");
    }

    #[test]
    fn downloads_take_turns_in_order_and_may_leave_while_waiting() {
        // Test ids of their own; other tests do not touch the queue.
        let (a, b, c) = ("q-test-a", "q-test-b", "q-test-c");
        join_queue(a);
        join_queue(b);
        join_queue(c);
        assert_eq!(take_turn(b), Some(false), "not first in line");
        DOWNLOAD_CANCELLED.store(true, Ordering::SeqCst);
        assert_eq!(take_turn(a), Some(true));
        assert_eq!(DOWNLOAD_CURRENT.lock().unwrap().as_deref(), Some(a));
        assert!(
            !DOWNLOAD_CANCELLED.load(Ordering::SeqCst),
            "an earlier cancel is not a's"
        );
        assert_eq!(take_turn(b), Some(false), "a still has the turn");
        assert!(leave_queue(b), "b leaves while waiting");
        assert_eq!(take_turn(b), None);
        assert!(!leave_queue(b));
        drop(TurnGuard);
        assert_eq!(take_turn(c), Some(true), "c is next once a is done");
        drop(TurnGuard);
    }

    #[test]
    fn finished_download_skips_parts_and_fragments() {
        let dir = std::env::temp_dir().join(format!("annntube-dl-test-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Sơn Tùng [id].f137.mp4"), vec![0u8; 900]).unwrap();
        std::fs::write(dir.join("Sơn Tùng [id].mp4.part"), vec![0u8; 800]).unwrap();
        assert_eq!(finished_file_in(&dir), None);
        std::fs::write(dir.join("Sơn Tùng [id].mp4"), vec![0u8; 500]).unwrap();
        assert_eq!(finished_file_in(&dir), Some(dir.join("Sơn Tùng [id].mp4")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_names_are_safe_templates() {
        assert_eq!(
            download_name_template(Some("P1: Tổ đội | kì quặc?")),
            "P1 Tổ đội kì quặc [%(id)s].%(ext)s"
        );
        assert_eq!(
            download_name_template(Some("100% vui")),
            "100%% vui [%(id)s].%(ext)s"
        );
        assert_eq!(
            download_name_template(Some(" ... ")),
            "%(title).120B [%(id)s].%(ext)s"
        );
        assert_eq!(
            download_name_template(None),
            "%(title).120B [%(id)s].%(ext)s"
        );
        let long = "a".repeat(300);
        assert!(download_name_template(Some(&long)).starts_with(&"a".repeat(100)));
    }

    #[test]
    fn a_file_with_a_part_missing_is_told_from_a_whole_one() {
        // As ffmpeg 9.1 puts it.
        for loss in [
            "[http @ 0000023b05858340] [error] Stream ends prematurely at 330880, should be 661760",
            "[in#0/mov,mp4 @ 000002c0] [error] Error during demuxing: I/O error",
            "[in#0/hls @ 0000023b] [warning] Failed to open segment 2 of playlist 0",
        ] {
            assert!(tells_of_a_loss(loss), "{loss}");
        }
        for fine in [
            "[http @ 00000203c279afc0] [warning] HTTP error 502 Bad Gateway",
            "[mp4 @ 0000] [warning] Non-monotonic DTS; previous: 5, current: 4; changing to 6.",
        ] {
            assert!(!tells_of_a_loss(fine), "{fine}");
        }
    }

    #[test]
    fn ffmpeg_progress_and_file_names() {
        assert_eq!(ffmpeg_progress("out_time_us=5000000", 10.0), Some(50.0));
        assert_eq!(ffmpeg_progress("out_time_ms=20000000", 10.0), Some(99.0));
        assert_eq!(ffmpeg_progress("out_time_us=5000000", 0.0), None);
        assert_eq!(ffmpeg_progress("out_time_us=N/A", 10.0), None);
        assert_eq!(ffmpeg_progress("total_size=100", 10.0), None);
        assert_eq!(plain_file_name("  a/b: c?  ").as_deref(), Some("a b c"));
        assert_eq!(plain_file_name(" ... "), None);
        assert_eq!(plain_file_name("con").as_deref(), Some("_con"));
        assert_eq!(plain_file_name("LPT1.txt").as_deref(), Some("_LPT1.txt"));
        assert_eq!(plain_file_name("Console").as_deref(), Some("Console"));
        let japanese = plain_file_name(&"あ".repeat(100)).unwrap();
        assert_eq!(japanese, "あ".repeat(66), "whole letters, within the bytes");
    }
}
