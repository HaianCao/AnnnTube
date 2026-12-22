import { useEffect, useState } from "react";
import { useEscape } from "../a11y";
import { listen } from "@tauri-apps/api/event";
import { installAppUpdate, type DownloadProgress, type UpdateInfo } from "../api";
import { useI18n } from "../i18n";
import { fmtUploadDate } from "../mediaFormat";
import { formatBytes, pickNotes, progressPercent } from "../updates";
import { CloseIcon } from "./Icons";

interface Props {
  info: UpdateInfo;
  /** Absent for a required update: it cannot be put off. */
  onClose?: () => void;
}

/** Details of a new release and the button that installs it. */
export function UpdateModal({ info, onClose }: Props) {
  const { t, lang } = useI18n();
  const [busy, setBusy] = useState(false);
  const [launching, setLaunching] = useState(false);
  const [percent, setPercent] = useState<number | null>(null);
  const [err, setErr] = useState("");
  const notes = pickNotes(info.notes, lang);
  const closable = !info.required && !!onClose && !busy;

  useEscape(closable ? onClose : undefined);

  useEffect(() => {
    const un = listen<DownloadProgress>("update-download", (ev) => {
      if (ev.payload.phase === "progress") setPercent(progressPercent(ev.payload.received, ev.payload.total));
    });
    return () => void un.then((f) => f());
  }, []);

  const install = async () => {
    setBusy(true);
    setErr("");
    setPercent(null);
    try {
      await installAppUpdate();
      // The app closes itself shortly after this returns.
      setLaunching(true);
    } catch (e) {
      setErr(String(e));
      setBusy(false);
    }
  };

  const meta = [
    info.date ? t("update.released", { date: fmtUploadDate(info.date, lang) ?? info.date }) : "",
    info.size ? t("update.size", { size: formatBytes(info.size) }) : "",
  ].filter(Boolean);

  return (
    <div className={`modal-backdrop${info.required ? " update-required" : ""}`} onClick={closable ? onClose : undefined}>
      <div className="modal-card update-card" role="dialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h3>{info.required ? t("update.requiredTitle") : t("update.title", { version: info.version })}</h3>
          {closable && (
            <button className="ghost-btn icon-only" onClick={onClose} title={t("update.close")}>
              <CloseIcon size={16} />
            </button>
          )}
        </div>
        <div className="modal-body">
          {info.required && (
            <div className="update-required-note">
              {t("update.requiredDesc", { current: info.current, version: info.version })}
            </div>
          )}
          <div className="update-versions">{t("update.versions", { current: info.current, version: info.version })}</div>
          {meta.length > 0 && <div className="update-meta">{meta.join(" · ")}</div>}
          <div className="update-notes">
            <div className="update-notes-title">{t("update.notes")}</div>
            {notes.length ? (
              <ul>
                {notes.map((n, i) => (
                  <li key={i}>{n}</li>
                ))}
              </ul>
            ) : (
              <div className="update-meta">{t("update.noNotes")}</div>
            )}
          </div>
          <div className="update-meta">{t("update.hint")}</div>
          {err && <div className="empty error" style={{ padding: "8px 10px" }}>{err}</div>}
        </div>
        <div className="modal-foot">
          {!info.required && onClose && (
            <button className="btn" onClick={onClose} disabled={busy}>
              {t("update.later")}
            </button>
          )}
          <button className="btn accent" onClick={() => void install()} disabled={busy}>
            {launching
              ? t("update.launching")
              : busy
                ? t("update.downloading", { percent: percent == null ? "..." : `${percent}%` })
                : t("update.install")}
          </button>
        </div>
      </div>
    </div>
  );
}
