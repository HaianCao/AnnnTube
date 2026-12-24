import { useState } from "react";
import { useEscape } from "../a11y";
import { open } from "@tauri-apps/plugin-dialog";
import { importSubtitle, importVideos, upsertMediaMeta } from "../api";
import { errorText, useI18n } from "../i18n";
import { useCapabilities } from "../capabilities";
import type { VideoItem } from "../types";
import { isInsideLibrary } from "../paths";
import { NO_SUBTITLE } from "../subtitles";
import { CloseIcon, FolderIcon, PlusIcon } from "./Icons";

interface Props {
  defaultRoot: string;
  initialPaths?: string[];
  editItem?: VideoItem | null;
  onClose: () => void;
  /** `imported` lists the library paths of newly imported videos (empty when
   * editing); `withFailures`: `msg` also says what went wrong. */
  onCompleted: (msg: string, imported: string[], withFailures?: boolean) => void;
}

/** A file's name without its folder and extension. */
const baseName = (path: string) => path.split(/[/\\]/).pop()?.replace(/\.[^.]+$/, "") ?? "";

const MEDIA_EXTS = [
  "mp4", "mkv", "webm", "avi", "mov", "m4v", "mpg", "mpeg", "ts", "wmv", "flv", "3gp",
  "mp3", "m4a", "opus", "ogg", "flac", "wav",
];

export function ImportModal({
  defaultRoot,
  initialPaths,
  editItem,
  onClose,
  onCompleted,
}: Props) {
  const { t } = useI18n();
  const caps = useCapabilities();
  const isEdit = !!editItem;
  const initVideos = (initialPaths ?? []).filter((p) => !/\.(srt|vtt)$/i.test(p));
  const initSub = (initialPaths ?? []).find((p) => /\.(srt|vtt)$/i.test(p)) ?? "";
  const [paths, setPaths] = useState<string[]>(initVideos);
  const [destDir, setDestDir] = useState(defaultRoot);
  const [title, setTitle] = useState(() => {
    if (editItem?.name) return editItem.name;
    if (initVideos.length === 1) {
      return baseName(initVideos[0]);
    }
    return "";
  });
  const [description, setDescription] = useState(editItem?.description ?? "");
  const [tags, setTags] = useState(editItem?.tagsText ?? "");
  const [subPath, setSubPath] = useState(editItem?.subtitlePath ?? initSub);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  // Copying goes on until it ends; leaving meanwhile would hide how it went.
  const close = busy ? undefined : onClose;
  useEscape(close);

  const pickVideoFiles = async () => {
    const picked = await open({
      multiple: true,
      filters: [{ name: t("import.fileKind"), extensions: MEDIA_EXTS }],
    });
    if (Array.isArray(picked) && picked.length > 0) {
      setPaths(picked);
      if (picked.length === 1 && !title) {
        setTitle(baseName(picked[0]));
      }
    }
  };

  const pickFolders = async () => {
    const picked = await open({ directory: true, multiple: true });
    const dirs = Array.isArray(picked) ? picked : typeof picked === "string" ? [picked] : [];
    if (dirs.length > 0) {
      setPaths((prev) => [...prev.filter((p) => !dirs.includes(p)), ...dirs]);
    }
  };

  const pickDestDir = async () => {
    const picked = await open({ directory: true, defaultPath: destDir || undefined });
    if (typeof picked === "string" && picked) {
      setDestDir(picked);
    }
  };

  const pickSubtitle = async () => {
    const picked = await open({
      multiple: false,
      filters: [{ name: t("import.subtitleFilter"), extensions: ["srt", "vtt"] }],
    });
    if (typeof picked === "string" && picked) {
      setSubPath(picked);
    }
  };

  const submit = async () => {
    setBusy(true);
    setErr("");
    try {
      if (isEdit && editItem) {
        const isLocal = !editItem.sourceId || editItem.sourceId === "local";
        let savedSub = subPath.trim() || null;
        if (isLocal && savedSub && savedSub !== editItem.subtitlePath) {
          savedSub = await importSubtitle(savedSub, editItem.path);
        }
        if (isLocal && !savedSub && editItem.subtitle_path) savedSub = NO_SUBTITLE;
        await upsertMediaMeta(
          editItem.mediaKey ?? editItem.path,
          editItem.sourceId ?? "local",
          title.trim() || editItem.name,
          editItem.thumbnail,
          editItem.duration,
          description.trim(),
          tags.trim(),
          savedSub ?? "",
        );
        onCompleted(t("import.updatedMsg", { name: title.trim() || editItem.name }), []);
        return;
      }

      if (paths.length === 0) {
        setErr(t("import.errNoFile"));
        setBusy(false);
        return;
      }
      if (!destDir.trim()) {
        setErr(t("import.errNoDir"));
        setBusy(false);
        return;
      }

      if (!isInsideLibrary(destDir, defaultRoot)) {
        setErr(t("import.errOutsideLibrary", { root: defaultRoot }));
        setBusy(false);
        return;
      }

      const report = await importVideos(paths, destDir.trim());
      const copied = report.imported;
      const failed =
        report.failed.length > 0
          ? t("import.failedMsg", { n: report.failed.length, err: errorText(report.failed[0]) })
          : "";
      if (copied.length === 0) {
        setErr(
          failed ||
            (report.skipped.length > 0
              ? `${t("import.errNothingImported")} (${report.skipped.slice(0, 5).join(", ")})`
              : t("import.errNothingImported")),
        );
        setBusy(false);
        return;
      }
      // The videos are in the library by now: what goes wrong from here on is
      // told, but must not have them imported a second time.
      let subFailed = "";
      let metaFailed = "";
      for (const destVideo of copied) {
        const fallbackName = baseName(destVideo) || "Video";
        const itemTitle = copied.length === 1 && title.trim() ? title.trim() : fallbackName;
        let savedSub: string | null = null;
        if (copied.length === 1 && subPath.trim()) {
          try {
            savedSub = await importSubtitle(subPath.trim(), destVideo);
          } catch (e) {
            subFailed = t("import.subFailedMsg", { err: String(e) });
          }
        }
        if (itemTitle !== fallbackName || description.trim() || tags.trim() || savedSub) {
          try {
            await upsertMediaMeta(
              destVideo,
              "local",
              itemTitle,
              null,
              0,
              description.trim() || null,
              tags.trim() || null,
              savedSub,
            );
          } catch (e) {
            metaFailed = t("import.metaFailedMsg", { err: String(e) });
          }
        }
      }
      const parts = [t("import.importedMsg", { n: copied.length })];
      if (report.skipped.length > 0) parts.push(t("import.skippedMsg", { n: report.skipped.length }));
      if (failed) parts.push(failed);
      if (subFailed) parts.push(subFailed);
      if (metaFailed) parts.push(metaFailed);
      onCompleted(parts.join(" · "), copied, !!(failed || subFailed || metaFailed));
    } catch (e) {
      setErr(String(e));
      setBusy(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={close}>
      <div className="modal-card" role="dialog" aria-modal="true" aria-label={isEdit ? t("import.editTitle") : t("import.addTitle")} onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h3>{isEdit ? t("import.editTitle") : t("import.addTitle")}</h3>
          <button className="ghost-btn icon-only" onClick={close} disabled={busy} title={t("import.cancel")}>
            <CloseIcon size={16} />
          </button>
        </div>

        <div className="modal-body">
          {!isEdit && (
            <>
              <div className="field-group">
                <label>{t("import.sourceFiles", { n: paths.length })}</label>
                <div className="field-row">
                  <div className="field-path" title={paths.join(", ")}>
                    {paths.length === 0
                      ? t("import.noFile")
                      : paths.length === 1
                        ? paths[0]
                        : t("import.filesCount", { n: paths.length })}
                  </div>
                  <button className="btn" onClick={() => void pickVideoFiles()}>
                    <PlusIcon size={14} />
                    <span>{t("import.pickVideo")}</span>
                  </button>
                  {caps.folder_picker && (
                    <button className="btn" onClick={() => void pickFolders()}>
                      <FolderIcon size={14} />
                      <span>{t("import.pickFolder")}</span>
                    </button>
                  )}
                </div>
              </div>

              <div className="field-group">
                <label>{t("import.destDir")}</label>
                <div className="field-row">
                  <div className="field-path" title={destDir}>{destDir || t("import.notChosen")}</div>
                  {caps.folder_picker && (
                    <button className="btn" onClick={() => void pickDestDir()}>
                      <FolderIcon size={14} />
                      <span>{t("settings.changeFolder")}</span>
                    </button>
                  )}
                </div>
              </div>
            </>
          )}

          {(isEdit || paths.length <= 1) && (
            <div className="field-group">
              <label htmlFor="import-title">{t("import.titleLabel")}</label>
              <input
                id="import-title"
                className="field-input"
                value={title}
                onChange={(e) => setTitle(e.target.value)}
                placeholder={t("import.titlePlaceholder")}
              />
            </div>
          )}

          <div className="field-group">
            <label htmlFor="import-desc">{t("import.descLabel")}</label>
            <textarea
              id="import-desc"
              className="field-input"
              rows={2}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder={t("import.descPlaceholder")}
            />
          </div>

          <div className="field-group">
            <label htmlFor="import-tags">{t("import.tagsLabel")}</label>
            <input
              id="import-tags"
              className="field-input"
              value={tags}
              onChange={(e) => setTags(e.target.value)}
              placeholder={t("import.tagsPlaceholder")}
            />
          </div>

          {(isEdit || paths.length <= 1) && (
            <div className="field-group">
              <label>{t("import.subLabel")}</label>
              <div className="field-row">
                <div className="field-path" title={subPath}>
                  {subPath || t("import.noSub")}
                </div>
                <button className="btn" onClick={() => void pickSubtitle()}>
                  <span>{t("import.pickSub")}</span>
                </button>
                {subPath && (
                  <button className="btn" onClick={() => setSubPath("")}>
                    {t("import.removeSub")}
                  </button>
                )}
              </div>
            </div>
          )}

          {err && <div className="empty error" style={{ padding: "8px 10px" }}>{err}</div>}
        </div>

        <div className="modal-foot">
          <button className="btn" onClick={onClose} disabled={busy}>
            {t("import.cancel")}
          </button>
          <button className="btn accent" onClick={() => void submit()} disabled={busy}>
            {busy ? t("import.processing") : isEdit ? t("import.save") : t("import.submit")}
          </button>
        </div>
      </div>
    </div>
  );
}
