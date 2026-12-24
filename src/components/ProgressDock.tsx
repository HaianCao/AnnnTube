import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { cancelDownload, type DownloadProgress } from "../api";
import { errorText, useI18n, type I18nKey } from "../i18n";
import type { DownloadEvent } from "../types";
import { downloadAmount, formatBytes, progressPercent } from "../updates";
import { CheckIcon, CloseIcon, DownloadIcon } from "./Icons";

/** Downloads reported as bytes by the backend (`DownloadProgress`). */
type ByteKind = "engine" | "update" | "extension" | "extensionUpdate" | "engineUpdate";

interface Texts {
  run: I18nKey;
  sub?: I18nKey;
  done: I18nKey;
  error: I18nKey;
  /** Keep a failure in the corner until closed; otherwise it goes like a finished one. */
  keepError: boolean;
}

const BYTE_EVENTS: Record<ByteKind, { event: string; texts: Texts }> = {
  engine: {
    event: "engine-download",
    texts: { run: "progress.engine", sub: "progress.engineSub", done: "progress.engineDone", error: "progress.engineError", keepError: true },
  },
  update: {
    event: "update-download",
    texts: { run: "progress.update", sub: "progress.updateSub", done: "progress.updateDone", error: "progress.updateError", keepError: true },
  },
  extension: {
    event: "extension-download",
    texts: { run: "progress.extension", done: "progress.extensionDone", error: "progress.extensionError", keepError: false },
  },
  extensionUpdate: {
    event: "extension-update",
    texts: { run: "progress.extensionUpdate", done: "progress.extensionUpdateDone", error: "progress.extensionUpdateError", keepError: false },
  },
  engineUpdate: {
    event: "engine-update",
    texts: { run: "progress.engineUpdate", sub: "progress.engineUpdateSub", done: "progress.engineUpdateDone", error: "progress.engineUpdateError", keepError: false },
  },
};

type Translate = ReturnType<typeof useI18n>["t"];

/** One line in the corner, whatever is being downloaded. */
interface Note {
  key: string;
  /** "cancelled": stopped by the user, shown like a finished note without the check mark. */
  phase: "progress" | "done" | "error" | "cancelled";
  /** Put together when shown: installing a language changes it meanwhile. */
  title: (t: Translate) => string;
  sub?: (t: Translate) => string;
  /** null: the size is unknown, so the bar only shows activity. */
  percent: number | null;
  amount?: string;
  onCancel?: () => void;
}

/**
 * How long a finished (or failed, not kept) note stays on screen, so the user
 * notices it; the countdown waits while the pointer is over the dock. Kept
 * errors stay until closed.
 */
export const DONE_LINGER_MS = 6000;

/** Finished notes shown at a time. */
const MAX_DONE = 3;

/**
 * The bottom-right corner lists every download in progress: videos, the yt-dlp
 * engine (first install and updates), extensions and app updates.
 */
export function ProgressDock() {
  const { t } = useI18n();
  const [notes, setNotes] = useState<Note[]>([]);
  const timers = useRef(new Map<string, number>());
  // Notes waiting to go; their countdown restarts when the pointer leaves.
  const lingering = useRef(new Set<string>());
  const hovered = useRef(false);
  const removeRef = useRef<(key: string) => void>(() => undefined);
  // Read through a ref so the listeners, set up once, use the current language.
  const tRef = useRef(t);
  tRef.current = t;

  useEffect(() => {
    const timerMap = timers.current;
    const remove = (key: string) => {
      lingering.current.delete(key);
      setNotes((prev) => prev.filter((n) => n.key !== key));
    };
    removeRef.current = remove;
    const put = (note: Note | null, key: string, linger: boolean) => {
      const old = timerMap.get(key);
      if (old != null) window.clearTimeout(old);
      timerMap.delete(key);
      if (!note) {
        remove(key);
        return;
      }
      setNotes((prev) => {
        const i = prev.findIndex((n) => n.key === key);
        if (i < 0) return [...prev, note];
        const next = prev.slice();
        next[i] = note;
        return next;
      });
      lingering.current.delete(key);
      if (linger) {
        lingering.current.add(key);
        if (!hovered.current) timerMap.set(key, window.setTimeout(() => remove(key), DONE_LINGER_MS));
      }
    };

    const byteListeners = (Object.keys(BYTE_EVENTS) as ByteKind[]).map((kind) => {
      const { event, texts } = BYTE_EVENTS[kind];
      return listen<DownloadProgress>(event, (ev) => {
        const p = ev.payload;
        const key = p.label ? `${kind}:${p.label}` : kind;
        const vars = { name: p.label ?? "", err: p.error ? errorText(p.error) : "" };
        const amount = p.total
          ? `${formatBytes(p.received) || "0 KB"} / ${formatBytes(p.total)}`
          : formatBytes(p.received) || undefined;
        put(
          {
            key,
            phase: p.phase,
            title: (tr) => tr(p.phase === "error" ? texts.error : p.phase === "done" ? texts.done : texts.run, vars),
            sub: p.phase === "progress" && texts.sub ? (tr) => tr(texts.sub!, vars) : undefined,
            percent: p.phase === "done" ? 100 : progressPercent(p.received, p.total),
            amount: p.phase === "error" ? undefined : amount,
          },
          key,
          p.phase === "done" || (p.phase === "error" && !texts.keepError),
        );
      });
    });

    // Video downloads report a percentage. Failures are shown by the screen
    // that started them, with the reason.
    const videoListener = listen<DownloadEvent>("download://update", (ev) => {
      const d = ev.payload;
      const tr = tRef.current;
      const key = `video:${d.id}`;
      if (d.status === "error") {
        put(null, key, false);
        return;
      }
      const active = d.status === "running" || d.status === "queued" || d.status === "preparing";
      const phase = active ? "progress" : d.status === "cancelled" ? "cancelled" : "done";
      put(
        {
          key,
          phase,
          title: (tr) => tr(
            d.status === "queued"
              ? "progress.videoQueued"
              : d.status === "preparing"
                ? "progress.videoPreparing"
                : d.status === "running"
                  ? "progress.video"
                  : d.status === "done"
                    ? "progress.videoDone"
                    : "progress.videoCancelled",
          ),
          sub: () => d.title,
          percent: d.status === "cancelled" ? null : d.status === "done" ? 100 : Math.max(0, Math.min(100, d.progress)),
          amount: d.status === "running" ? downloadAmount(d, (eta) => tr("progress.eta", { eta })) || undefined : undefined,
          onCancel: active ? () => void cancelDownload(d.id).catch(() => undefined) : undefined,
        },
        key,
        !active,
      );
    });

    return () => {
      for (const u of [...byteListeners, videoListener]) void u.then((f) => f());
      for (const id of timerMap.values()) window.clearTimeout(id);
      timerMap.clear();
    };
  }, []);

  // Pointer over the dock: hold the notes that are about to go.
  const pause = () => {
    hovered.current = true;
    for (const key of lingering.current) {
      const id = timers.current.get(key);
      if (id != null) window.clearTimeout(id);
      timers.current.delete(key);
    }
  };
  const resume = () => {
    hovered.current = false;
    for (const key of lingering.current) {
      timers.current.set(key, window.setTimeout(() => removeRef.current(key), DONE_LINGER_MS));
    }
  };

  // The dock leaves the page with its last note, and then no mouseleave comes:
  // without this, later notes would wait for a pointer that is gone.
  useEffect(() => {
    if (notes.length === 0) hovered.current = false;
  }, [notes.length]);

  if (!notes.length) return null;

  // Every extension may be updated at once: the last few finished ones are
  // enough, and the page under them stays usable. Failures all stay.
  const done = notes.filter((n) => n.phase === "done" || n.phase === "cancelled");
  const past = new Set(done.slice(0, -MAX_DONE));
  const shown = notes.filter((n) => !past.has(n));

  return (
    <div className="progress-dock" role="status" aria-live="polite" onMouseEnter={pause} onMouseLeave={resume}>
      {shown.map((n) => (
        <div key={n.key} className={`progress-note ${n.phase}`}>
          <div className="progress-note-head">
            {n.phase === "done" ? (
              <span className="progress-note-check">
                <CheckIcon size={12} />
              </span>
            ) : n.phase === "error" ? (
              <CloseIcon size={15} />
            ) : (
              <DownloadIcon size={15} />
            )}
            <div className="progress-note-text">
              {n.phase === "done" && <div className="progress-note-status">{t("progress.done")}</div>}
              {n.phase === "error" && <div className="progress-note-status">{t("progress.failed")}</div>}
              <div className="progress-note-title">{n.title(t)}</div>
              {n.sub && <div className="progress-note-sub">{n.sub(t)}</div>}
            </div>
            {n.onCancel && (
              <button className="progress-note-btn" onClick={n.onCancel}>
                {t("progress.cancel")}
              </button>
            )}
            {n.phase !== "progress" && (
              <button
                className="ghost-btn icon-only progress-note-close"
                title={t("update.close")}
                onClick={() => removeRef.current(n.key)}
              >
                <CloseIcon size={14} />
              </button>
            )}
          </div>
          {n.phase !== "error" && (
            <>
              <div className={`progress-bar${n.percent == null && n.phase === "progress" ? " indeterminate" : ""}`}>
                <div style={{ width: `${n.percent ?? 0}%` }} />
              </div>
              {(n.amount || n.percent != null) && (
                <div className="progress-note-meta">
                  <span>{n.amount ?? ""}</span>
                  {n.percent != null && <span>{n.percent.toFixed(n.percent % 1 && n.percent < 100 ? 1 : 0)}%</span>}
                </div>
              )}
            </>
          )}
        </div>
      ))}
    </div>
  );
}
