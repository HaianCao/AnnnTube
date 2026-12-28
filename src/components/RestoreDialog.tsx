import { useEffect, useRef, useState } from "react";
import {
  getEngineStatus,
  installMarketplaceExtension,
  installYtdlpEngine,
  listPlugins,
  restoreBackup,
  type BackupInfo,
} from "../api";
import { useCapabilities } from "../capabilities";
import { useI18n } from "../i18n";
import { fmtDate } from "../mediaFormat";
import { takeRestoredPrefs } from "../prefs";
import { Dialog } from "./Dialog";

type Step = { at: "asking" | "working" } | { at: "done"; text: string; failed: string[] };

interface Props {
  /** The file, or null for what another computer sent. */
  path: string | null;
  info: BackupInfo;
  title: string;
  /** Whether the settings there are used, until the user says otherwise. */
  usePrefs: boolean;
  /** Adds it at once when there is nothing to choose: it was agreed to. */
  atOnce?: boolean;
  onClose: () => void;
}

/** Says what a backup holds and adds it, with the extensions wanted. */
export function RestoreDialog({ path, info, title, usePrefs, atOnce = false, onClose }: Props) {
  const { t, lang } = useI18n();
  const caps = useCapabilities();
  const missing = info.extensions.filter((e) => !e.installed);
  const [prefs, setPrefs] = useState(usePrefs);
  const [wanted, setWanted] = useState(() => new Set(missing.map((e) => e.id)));
  const [step, setStep] = useState<Step>({ at: "asking" });
  const [error, setError] = useState("");
  const signIn = info.extensions.filter((e) => e.sign_in).map((e) => e.name);

  const restore = async () => {
    setStep({ at: "working" });
    setError("");
    const failed: string[] = [];
    // First, as their settings and the forms of their links are needed below.
    for (const e of missing.filter((m) => wanted.has(m.id))) {
      try {
        await installMarketplaceExtension(e.id);
      } catch (why) {
        failed.push(`${e.name}: ${String(why)}`);
      }
    }
    try {
      if (wanted.size > 0 && caps.external_engine && (await listPlugins()).some((p) => p.needs_engine)) {
        if (!(await getEngineStatus()).installed) await installYtdlpEngine();
      }
    } catch (why) {
      failed.push(String(why));
    }
    try {
      const got = await restoreBackup(path, prefs);
      takeRestoredPrefs(got.settings);
      const text = t("backup.done", { follows: got.follows, playlists: got.playlists, watched: got.watched });
      setStep({ at: "done", text, failed });
    } catch (why) {
      setError([String(why), ...failed].join("\n"));
      setStep({ at: "asking" });
    }
  };
  const started = useRef(false);
  useEffect(() => {
    if (!atOnce || missing.length > 0 || started.current) return;
    started.current = true;
    void restore();
  });
  // The whole page reads the data again, in the restored language and theme.
  const close = () => {
    if (step.at === "done") window.location.reload();
    else if (step.at === "asking") onClose();
  };
  const toggle = (id: string) =>
    setWanted((was) => {
      const next = new Set(was);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  return (
    <Dialog title={title} onClose={close}>
      <div className="modal-body">
        {step.at === "done" ? (
          <>
            <div role="status">{step.text}</div>
            {step.failed.length > 0 && (
              <div className="setting-desc">
                {t("backup.notInstalled")}
                {step.failed.map((f) => <div key={f}>{f}</div>)}
              </div>
            )}
            {(path !== null || signIn.length > 0) && (
              <div className="setting-desc">
                {path !== null ? t("backup.signInAgain") : t("pair.signIn", { names: signIn.join(", ") })}
              </div>
            )}
          </>
        ) : (
          <>
            <div>
              {t("backup.holds", {
                date: fmtDate(info.made_at, lang),
                follows: info.follows,
                playlists: info.playlists,
                watched: info.watched,
              })}
            </div>
            <div className="setting-desc">{t("backup.merges")}</div>
            <div className="playlist-choices">
              <label className="playlist-choice">
                <input type="checkbox" checked={prefs} onChange={(e) => setPrefs(e.target.checked)} />
                <span>{path === null ? t("pair.withPrefs") : t("backup.withPrefs")}</span>
              </label>
              {missing.length > 0 && <div className="setting-desc backup-missing">{t("backup.install")}</div>}
              {missing.map((e) => (
                <label key={e.id} className="playlist-choice">
                  <input type="checkbox" checked={wanted.has(e.id)} onChange={() => toggle(e.id)} />
                  <span className="playlist-choice-name">{e.name}</span>
                </label>
              ))}
            </div>
            {error && <div className="setting-desc ctx-danger backup-error" role="alert">{error}</div>}
          </>
        )}
      </div>
      <div className="modal-foot">
        {step.at === "done" ? (
          <button className="primary-btn" onClick={close}>{t("backup.reload")}</button>
        ) : (
          <>
            <button className="ghost-btn" disabled={step.at === "working"} onClick={close}>{t("progress.cancel")}</button>
            <button className="primary-btn" disabled={step.at === "working"} onClick={() => void restore()}>
              {step.at === "working" ? t("backup.working") : path === null ? t("pair.add") : t("backup.restore")}
            </button>
          </>
        )}
      </div>
    </Dialog>
  );
}
