import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { errorText, useI18n } from "../i18n";
import {
  cancelCompress,
  fmtSize,
  listJobs,
  pauseCompress,
  resumeCompress,
  startCompress,
} from "../api";
import { COMPRESS_PRESET_KEY, setPref } from "../prefs";
import type { CompressPreset, JobItem, VideoItem } from "../types";
import { CheckIcon, CloseIcon, PauseSolidIcon, PlaySolidIcon, RefreshIcon } from "./Icons";

export default function QueuePanel({
  videos,
  onChanged,
  onError,
}: {
  videos: VideoItem[];
  onChanged: () => void;
  /** Shows a failure in the app's own message line. */
  onError: (msg: string) => void;
}) {
  const { t } = useI18n();
  const statusText: Record<string, string> = {
    queued: t("queue.statusQueued"),
    running: t("queue.statusRunning"),
    paused: t("queue.statusPaused"),
    done: t("queue.statusDone"),
    error: t("queue.statusError"),
    cancelled: t("queue.statusCancelled"),
  };
  const [jobs, setJobs] = useState<JobItem[]>([]);
  const [preset, setPreset] = useState<CompressPreset>(() => {
    try {
      const p = localStorage.getItem(COMPRESS_PRESET_KEY) as CompressPreset | null;
      if (p === "light" || p === "balanced" || p === "quality") return p;
    } catch { /* ignore */ }
    return "balanced";
  });
  const [busy, setBusy] = useState<string>("");

  const refresh = async () => {
    try {
      setJobs(await listJobs());
    } catch {
      /* ignore */
    }
  };

  useEffect(() => {
    void refresh();
    let disposed = false;
    let un: (() => void) | undefined;
    void listen<{ status?: string }>("job://update", (ev) => {
      if (disposed) return;
      void refresh();
      if (ev.payload?.status === "done" || ev.payload?.status === "wiped") {
        onChanged();
      }
    }).then((u) => {
      if (disposed) {
        u();
      } else {
        un = u;
      }
    });
    return () => {
      disposed = true;
      un?.();
    };
  }, [onChanged]);

  const audioExts = new Set(["mp3", "m4a", "opus", "ogg", "flac", "wav"]);
  const jobByPath = new Map(jobs.map((j) => [j.path, j]));
  const pending = videos.filter((v) => {
    // never offer to compress audio-only files or already-compressed outputs
    if (audioExts.has(v.ext.toLowerCase())) return false;
    const lower = v.path.toLowerCase();
    if (lower.endsWith(".annntube.mp4")) return false;
    if (lower.endsWith(".ai720.mp4") || lower.endsWith(".ai1080.mp4")) return false;
    const st = jobByPath.get(v.path)?.status;
    return st !== "done";
  });
  const anyRunning = jobs.some((j) => j.status === "running");

  const doCompress = async (path: string) => {
    setBusy(path);
    try {
      await startCompress(path, preset);
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy("");
      void refresh();
    }
  };

  const doCancel = async (path: string) => {
    await cancelCompress(path).catch(() => undefined);
    void refresh();
  };

  const doPause = async (path: string) => {
    try {
      await pauseCompress(path);
    } catch (e) {
      onError(String(e));
    }
    void refresh();
  };

  const doResume = async (path: string) => {
    try {
      await resumeCompress(path);
    } catch (e) {
      onError(String(e));
    }
    void refresh();
  };

  return (
    <div className="queue-panel">
      <div className="queue-head">
        <h3>{t("queue.title")}</h3>
        <label className="preset-label">
          {t("queue.preset")}
          <select
            value={preset}
            onChange={(e) => {
              const p = e.target.value as CompressPreset;
              setPreset(p);
              setPref(COMPRESS_PRESET_KEY, p);
            }}
          >
            <option value="light">{t("queue.presetLight")}</option>
            <option value="balanced">{t("queue.presetBalanced")}</option>
            <option value="quality">{t("queue.presetQuality")}</option>
          </select>
        </label>
      </div>
      <p className="queue-hint">{t("queue.hint1")}</p>
      <p className="queue-hint">{t("queue.hint2")}</p>

      {pending.length === 0 && (
        <div className="empty slim">{t("queue.empty")}</div>
      )}

      <div className="job-list">
        {pending.map((v) => {
          const job = jobByPath.get(v.path);
          const running = job?.status === "running";
          const paused = job?.status === "paused";
          const partial = !!job && job.progress > 0 && !running && !paused && job.status !== "done";
          const btnLabel =
            busy === v.path
              ? t("queue.sending")
              : partial
                ? t("queue.resumeFrom", { p: Math.round(job.progress) })
                : t("queue.compress");
          return (
            <div className="job-row" key={v.path}>
              <div className="job-info">
                <div className="job-name">{v.name}</div>
                <div className="job-sub">
                  {v.ext.toUpperCase()} · {fmtSize(v.size)}
                  {job ? ` · ${statusText[job.status] ?? job.status}` : ` · ${t("queue.uncompressed")}`}
                  {(job?.status === "running" || job?.status === "paused") && ` · ${Math.round(job.progress)}%`}
                  {job?.error ? ` — ${errorText(job.error)}` : ""}
                </div>
                {(running || paused) && (
                  <div className="job-bar">
                    <div className="job-bar-fill" style={{ width: `${job?.progress.toFixed(0)}%` }} />
                  </div>
                )}
              </div>
              <div className="job-actions">
                {running ? (
                  <>
                    <button className="ghost-btn" onClick={() => void doPause(v.path)}>
                      <PauseSolidIcon size={14} />
                      <span>{t("queue.pause")}</span>
                    </button>
                    <button className="danger-btn" onClick={() => void doCancel(v.path)}>
                      <CloseIcon size={14} />
                      <span>{t("queue.cancel")}</span>
                    </button>
                  </>
                ) : paused ? (
                  <>
                    <button className="primary-btn" onClick={() => void doResume(v.path)}>
                      <PlaySolidIcon size={14} />
                      <span>{t("queue.resume")}</span>
                    </button>
                    <button className="danger-btn" onClick={() => void doCancel(v.path)}>
                      <CloseIcon size={14} />
                      <span>{t("queue.cancel")}</span>
                    </button>
                  </>
                ) : (
                  <button
                    className="primary-btn"
                    disabled={anyRunning || busy === v.path}
                    onClick={() => void doCompress(v.path)}
                  >
                    {btnLabel}
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>

      {jobs.filter((j) => j.status === "done").length > 0 && (
        <>
          <h4 className="done-title">{t("queue.doneTitle")}</h4>
          <div className="job-list">
            {jobs
              .filter((j) => j.status === "done")
              .map((j) => (
                <div className="job-row done" key={j.path}>
                  <div className="job-info">
                    <div className="job-name">{j.name}</div>
                    <div className="job-sub">{j.error ? errorText(j.error) : t("queue.doneSub")}</div>
                  </div>
                  <span className="done-badge">
                    <CheckIcon size={14} /> {t("queue.doneBadge")}
                  </span>
                </div>
              ))}
          </div>
        </>
      )}

      <button className="ghost-btn rescan" onClick={onChanged}>
        <RefreshIcon size={15} />
        <span>{t("queue.refresh")}</span>
      </button>
    </div>
  );
}
