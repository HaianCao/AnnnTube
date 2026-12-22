import { useEffect, useRef } from "react";
import { moveMenuFocus } from "../a11y";
import { clearProgress, markWatched, revealInFolder } from "../api";
import { useI18n } from "../i18n";
import type { VideoItem } from "../types";
import { CheckIcon, DownloadIcon, FolderIcon, PlusIcon, RotateCcwIcon, TrashIcon } from "./Icons";

/** The menu of a library or history video, opened by a right click at x, y. */
export function VideoContextMenu({
  menu,
  onClose,
  onChanged,
  onError,
  onDownload,
  onEdit,
  onDelete,
  canReveal,
  canTrash,
}: {
  menu: { x: number; y: number; item: VideoItem };
  onClose: () => void;
  /** After the video's progress changed. */
  onChanged: () => void;
  onError: (message: string) => void;
  onDownload: (item: VideoItem) => void;
  onEdit: (item: VideoItem) => void;
  onDelete: (item: VideoItem) => void;
  canReveal: boolean;
  canTrash: boolean;
}) {
  const { t } = useI18n();
  const ref = useRef<HTMLDivElement>(null);
  // Opened from the keyboard or not, the first entry takes the focus, so the
  // arrows can go through the menu at once.
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>("[role='menuitem']")?.focus();
  }, [menu]);
  const act = async (change: () => Promise<unknown>) => {
    try {
      await change();
      onChanged();
    } catch (e) {
      onError(String(e));
    }
  };
  return (
    <div
      ref={ref}
      className="ctx-menu"
      role="menu"
      onKeyDown={moveMenuFocus}
      style={{
        left: Math.min(menu.x, window.innerWidth - 220),
        top: Math.min(menu.y, window.innerHeight - 160),
      }}
      onClick={(e) => e.stopPropagation()}
    >
      <button
        role="menuitem"
        onClick={async () => {
          const item = menu.item;
          const key = item.mediaKey ?? item.path;
          onClose();
          await act(() => (item.watched ? clearProgress(key) : markWatched(key, item.duration)));
        }}
      >
        {menu.item.watched ? <RotateCcwIcon size={15} /> : <CheckIcon size={15} />}
        <span>{menu.item.watched ? t("ctx.markUnwatched") : t("ctx.markWatched")}</span>
      </button>
      {menu.item.progress > 0 && !menu.item.watched && (
        <button
          role="menuitem"
          onClick={async () => {
            const item = menu.item;
            const key = item.mediaKey ?? item.path;
            onClose();
            await act(() => clearProgress(key));
          }}
        >
          <TrashIcon size={15} />
          <span>{t("ctx.clearProgress")}</span>
        </button>
      )}
      {menu.item.sourceId && menu.item.sourceId !== "local" ? (
        <button
          role="menuitem"
          onClick={() => {
            const item = menu.item;
            onClose();
            onDownload(item);
          }}
        >
          <DownloadIcon size={15} />
          <span>{t("ctx.download")}</span>
        </button>
      ) : (
        <>
          <button
            role="menuitem"
            onClick={() => {
              const item = menu.item;
              onClose();
              onEdit(item);
            }}
          >
            <PlusIcon size={15} />
            <span>{t("ctx.editMeta")}</span>
          </button>
          {canReveal && (
          <button
            role="menuitem"
            onClick={() => {
              const path = menu.item.path;
              onClose();
              void revealInFolder(path).catch((e) => onError(String(e)));
            }}
          >
            <FolderIcon size={15} />
            <span>{t("ctx.reveal")}</span>
          </button>
          )}
          {canTrash && (
          <button
            role="menuitem"
            className="ctx-danger"
            onClick={() => {
              const item = menu.item;
              onClose();
              onDelete(item);
            }}
          >
            <TrashIcon size={15} />
            <span>{t("ctx.delete")}</span>
          </button>
          )}
        </>
      )}
    </div>
  );
}

