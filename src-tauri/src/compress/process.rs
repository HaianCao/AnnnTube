//! Running, watching, pausing and killing the ffmpeg processes of a job.

use crate::utils::{ffmpeg_path, lines_of, silent_cmd};
use std::process::Stdio;
use std::time::Duration;

pub(super) enum PumpOutcome {
    Finished,
    Cancelled,
    Stalled,
}

/// Feeds each stdout line of `child` to `on_line` until the process closes its
/// output, the job is cancelled, or nothing arrives for `stall` (time spent paused
/// does not count). A stalled process is killed.
pub(super) fn pump_progress(
    child: &mut std::process::Child,
    stall: Duration,
    cancelled: &dyn Fn() -> bool,
    paused: &dyn Fn() -> bool,
    mut on_line: impl FnMut(&str),
) -> PumpOutcome {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    let Some(stdout) = child.stdout.take() else {
        return PumpOutcome::Finished;
    };
    let (tx, rx) = channel::<String>();
    std::thread::spawn(move || {
        for line in lines_of(stdout) {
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

pub(super) enum WaitOutcome {
    /// By itself, and whether it went well.
    Finished(bool),
    Cancelled,
    TooLong,
}

/// Runs `cmd` to its end, or ends it when the job is cancelled or `limit` is
/// over. Time the computer sleeps does not count.
pub(super) fn wait_for(
    cmd: &mut std::process::Command,
    limit: Duration,
    cancelled: &dyn Fn() -> bool,
) -> WaitOutcome {
    const LOOK: Duration = Duration::from_millis(100);
    let Ok(mut child) = cmd.spawn() else {
        return WaitOutcome::Finished(false);
    };
    let mut waited = Duration::ZERO;
    let outcome = loop {
        match child.try_wait() {
            Ok(Some(status)) => return WaitOutcome::Finished(status.success()),
            Ok(None) => {}
            Err(_) => break WaitOutcome::Finished(false),
        }
        if cancelled() {
            break WaitOutcome::Cancelled;
        }
        if waited >= limit {
            break WaitOutcome::TooLong;
        }
        std::thread::sleep(LOOK);
        waited += LOOK;
    };
    let _ = child.kill();
    let _ = child.wait();
    outcome
}

pub(super) fn parse_time_to_secs(t: &str) -> Option<f64> {
    let mut parts = t.split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next()?.parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

pub(super) fn suspend_proc(suspend: bool, pid: u32) -> bool {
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

pub(super) fn kill_pid(pid: u32) {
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

/// Whether `pid` still is the ffmpeg this app ships. A process id left in the
/// database by a crash may by now belong to another program, or to an ffmpeg
/// the user runs themselves; neither may be touched.
pub(super) fn is_our_ffmpeg(pid: u32) -> bool {
    let ours = ffmpeg_path();
    #[cfg(windows)]
    let out = silent_cmd("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("(Get-Process -Id {pid} -ErrorAction SilentlyContinue).Path"),
        ])
        .output();
    #[cfg(unix)]
    let out = silent_cmd("ps")
        .args(["-p", &pid.to_string(), "-o", "args="])
        .output();
    let Ok(out) = out else { return false };
    is_command_of(&String::from_utf8_lossy(&out.stdout), &ours)
}

/// Whether the program path or command line `running` starts `program`.
fn is_command_of(running: &str, program: &std::path::Path) -> bool {
    let running = running.trim().to_lowercase();
    let program = program.to_string_lossy().to_lowercase();
    program.contains(['/', '\\']) && running.starts_with(&program)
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
    fn a_process_is_waited_for_until_its_end_or_ended() {
        let run = |script: &str, limit: u64, cancelled: bool| {
            let t = std::time::Instant::now();
            let mut cmd = silent_cmd("powershell.exe");
            cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
            let out = wait_for(&mut cmd, Duration::from_secs(limit), &|| cancelled);
            assert!(t.elapsed() < Duration::from_secs(50));
            out
        };
        assert!(matches!(
            run("exit 0", 40, false),
            WaitOutcome::Finished(true)
        ));
        assert!(matches!(
            run("exit 3", 40, false),
            WaitOutcome::Finished(false)
        ));
        let long = "Start-Sleep -Seconds 60";
        assert!(matches!(run(long, 1, false), WaitOutcome::TooLong));
        assert!(matches!(run(long, 40, true), WaitOutcome::Cancelled));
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
    fn only_the_shipped_ffmpeg_counts_as_ours() {
        let ours = std::path::Path::new("C:/App/ffmpeg.exe");
        assert!(is_command_of("c:/app/ffmpeg.exe\r\n", ours));
        assert!(is_command_of("C:/App/ffmpeg.exe -y -i a.mkv", ours));
        assert!(!is_command_of("C:/Other/ffmpeg.exe", ours));
        assert!(!is_command_of("", ours));
        // Not knowing the full path, no process can be told apart.
        assert!(!is_command_of("ffmpeg", std::path::Path::new("ffmpeg")));
    }
}
