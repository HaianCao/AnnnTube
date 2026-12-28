import { useEffect, useState } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  backupSchedule,
  exportBackup,
  readBackup,
  setBackupSchedule,
  type BackupInfo,
  type BackupSchedule,
} from "../api";
import { errorText, useI18n } from "../i18n";
import { fmtDate } from "../mediaFormat";
import { DownloadIcon, FolderIcon, HardDriveIcon, RefreshIcon } from "./Icons";
import { ReadCodeDialog, ShowCodeDialog } from "./PairDialogs";
import { RestoreDialog } from "./RestoreDialog";

const FILES = [{ name: "AnnnTube", extensions: ["json"] }];

/** Settings: a copy of the user's data in a file, now or by itself, and back. */
export function BackupCard({ onError }: { onError: (msg: string) => void }) {
  const { t, lang } = useI18n();
  const [schedule, setSchedule] = useState<BackupSchedule>({ dir: "", every: "", last_at: null, error: null });
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const [found, setFound] = useState<{ path: string; info: BackupInfo } | null>(null);
  const [pairing, setPairing] = useState<"show" | "read" | null>(null);

  useEffect(() => {
    void backupSchedule().then(setSchedule).catch(() => undefined);
  }, []);

  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    try {
      await work();
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
    }
  };
  const exportNow = () =>
    run(async () => {
      const day = new Date().toLocaleDateString("sv");
      const path = await save({ defaultPath: `annntube-backup-${day}.json`, filters: FILES });
      if (!path) return;
      setSaved(false);
      await exportBackup(path);
      setSaved(true);
    });
  const pickFile = () =>
    run(async () => {
      const path = await open({ multiple: false, filters: FILES });
      if (typeof path === "string") setFound({ path, info: await readBackup(path) });
    });
  const change = (every: BackupSchedule["every"], otherFolder = false) =>
    run(async () => {
      let dir = schedule.dir;
      if (every && (!dir || otherFolder)) {
        const picked = await open({ directory: true, multiple: false, defaultPath: dir || undefined });
        if (typeof picked !== "string") return;
        dir = picked;
      }
      setSchedule(await setBackupSchedule(dir, every));
    });

  return (
    <section className="settings-card">
      <div className="settings-card-title">
        <HardDriveIcon size={18} />
        <span>{t("backup.title")}</span>
      </div>
      <div className="setting-row">
        <div style={{ flex: 1, minWidth: 200 }}>
          <div className="setting-label">{t("backup.file")}</div>
          <div className="setting-desc">{t("backup.fileDesc")}</div>
        </div>
        <div className="setting-actions">
          <button className="ghost-btn" disabled={busy} onClick={() => void exportNow()}>
            <DownloadIcon size={14} />
            <span>{saved ? t("backup.saved") : t("backup.export")}</span>
          </button>
          <button className="ghost-btn" disabled={busy} onClick={() => void pickFile()}>
            <RefreshIcon size={14} />
            <span>{t("backup.restore")}</span>
          </button>
        </div>
      </div>
      <div className="setting-row">
        <div style={{ flex: 1, minWidth: 200 }}>
          <div className="setting-label">{t("backup.auto")}</div>
          <div className="setting-desc">{t("backup.autoDesc")}</div>
        </div>
        <select
          className="setting-select"
          aria-label={t("backup.auto")}
          value={schedule.every}
          disabled={busy}
          onChange={(e) => void change(e.target.value as BackupSchedule["every"])}
        >
          <option value="">{t("backup.never")}</option>
          <option value="day">{t("backup.daily")}</option>
          <option value="week">{t("backup.weekly")}</option>
        </select>
      </div>
      {schedule.every && (
        <div className="setting-row">
          <div style={{ flex: 1, minWidth: 200 }}>
            <div className="setting-desc mono">{schedule.dir}</div>
            {schedule.last_at != null && (
              <div className="setting-desc">{t("backup.last", { date: fmtDate(schedule.last_at, lang) })}</div>
            )}
            {schedule.error && (
              <div className="setting-desc ctx-danger" role="alert">{errorText(schedule.error)}</div>
            )}
          </div>
          <button className="ghost-btn" disabled={busy} onClick={() => void change(schedule.every, true)}>
            <FolderIcon size={14} />
            <span>{t("settings.changeFolder")}</span>
          </button>
        </div>
      )}
      <div className="setting-row">
        <div style={{ flex: 1, minWidth: 200 }}>
          <div className="setting-label">{t("pair.title")}</div>
          <div className="setting-desc">{t("pair.desc")}</div>
        </div>
        <div className="setting-actions">
          <button className="ghost-btn" onClick={() => setPairing("show")}>{t("pair.show")}</button>
          <button className="ghost-btn" onClick={() => setPairing("read")}>{t("pair.read")}</button>
        </div>
      </div>
      {found && (
        <RestoreDialog {...found} title={t("backup.restoreTitle")} usePrefs onClose={() => setFound(null)} />
      )}
      {pairing === "show" && <ShowCodeDialog onClose={() => setPairing(null)} />}
      {pairing === "read" && <ReadCodeDialog onClose={() => setPairing(null)} />}
    </section>
  );
}
