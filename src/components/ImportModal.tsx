import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { importSubtitle, importVideos, upsertMediaMeta } from "../api";
import { useI18n } from "../i18n";
import type { VideoItem } from "../types";
import { CloseIcon, FolderIcon, PlusIcon } from "./Icons";

interface Props {
  defaultRoot: string;
  initialPaths?: string[];
  editItem?: VideoItem | null;
  onClose: () => void;
  onCompleted: (msg: string) => void;
}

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
  const isEdit = !!editItem;
  const initVideos = (initialPaths ?? []).filter((p) => !/\.(srt|vtt)$/i.test(p));
  const initSub = (initialPaths ?? []).find((p) => /\.(srt|vtt)$/i.test(p)) ?? "";
  const [paths, setPaths] = useState<string[]>(initVideos);
  const [destDir, setDestDir] = useState(defaultRoot);
  const [title, setTitle] = useState(() => {
    if (editItem?.name) return editItem.name;
    if (initVideos.length === 1) {
      return initVideos[0].split(/[/\\]/).pop()?.replace(/\.[^.]+$/, "") ?? "";
    }
    return "";
  });
  const [description, setDescription] = useState(editItem?.description ?? "");
  const [tags, setTags] = useState(editItem?.tagsText ?? "");
  const [subPath, setSubPath] = useState(editItem?.subtitlePath ?? initSub);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");

  const pickVideoFiles = async () => {
    const picked = await open({
      multiple: true,
      filters: [{ name: "Media", extensions: MEDIA_EXTS }],
    });
    if (Array.isArray(picked) && picked.length > 0) {
      setPaths(picked);
      if (picked.length === 1 && !title) {
        const name = picked[0].split(/[/\\]/).pop()?.replace(/\.[^.]+$/, "") ?? "";
        setTitle(name);
      }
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
      filters: [{ name: "Phụ đề", extensions: ["srt", "vtt"] }],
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
        onCompleted(t("import.updatedMsg", { name: title.trim() || editItem.name }));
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

      const copied = await importVideos(paths, destDir.trim());
      for (let i = 0; i < copied.length; i++) {
        const destVideo = copied[i];
        const fallbackName = destVideo.split(/[/\\]/).pop()?.replace(/\.[^.]+$/, "") ?? "Video";
        const itemTitle = copied.length === 1 && title.trim() ? title.trim() : fallbackName;
        let savedSub: string | null = null;
        if (copied.length === 1 && subPath.trim()) {
          savedSub = await importSubtitle(subPath.trim(), destVideo);
        }
        if (itemTitle !== fallbackName || description.trim() || tags.trim() || savedSub) {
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
        }
      }
      onCompleted(t("import.importedMsg", { n: copied.length }));
    } catch (e) {
      setErr(String(e));
      setBusy(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h3>{isEdit ? t("import.editTitle") : t("import.addTitle")}</h3>
          <button className="ghost-btn icon-only" onClick={onClose} title={t("import.cancel")}>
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
                </div>
              </div>

              <div className="field-group">
                <label>{t("import.destDir")}</label>
                <div className="field-row">
                  <div className="field-path" title={destDir}>{destDir || t("import.notChosen")}</div>
                  <button className="btn" onClick={() => void pickDestDir()}>
                    <FolderIcon size={14} />
                    <span>{t("settings.changeFolder")}</span>
                  </button>
                </div>
              </div>
            </>
          )}

          {(isEdit || paths.length <= 1) && (
            <div className="field-group">
              <label>{t("import.titleLabel")}</label>
              <input
                className="field-input"
                value={title}
                onChange={(e) => setTitle(e.target.value)}
                placeholder={t("import.titlePlaceholder")}
              />
            </div>
          )}

          <div className="field-group">
            <label>{t("import.descLabel")}</label>
            <textarea
              className="field-input"
              rows={2}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder={t("import.descPlaceholder")}
            />
          </div>

          <div className="field-group">
            <label>{t("import.tagsLabel")}</label>
            <input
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
