import { clearProgress, markWatched, revealInFolder } from "../api";
import { useI18n } from "../i18n";
import { isOnline } from "../media/adapter";
import { isLive } from "../mediaFormat";
import type { VideoItem } from "../types";
import { ContextMenu } from "./ContextMenu";
import { BookmarkIcon, CheckIcon, DownloadIcon, FolderIcon, PlaylistIcon, PlusIcon, RotateCcwIcon, TrashIcon } from "./Icons";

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
  isLater,
  onLater,
  onSaveTo,
  onRemoveFromList,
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
  /** It is in Watch later, and putting it there or taking it out. */
  isLater: boolean;
  onLater: (item: VideoItem) => void;
  /** Choosing which lists it is in. */
  onSaveTo: (item: VideoItem) => void;
  /** Out of the list whose page is open, when one is. */
  onRemoveFromList?: (item: VideoItem) => void;
}) {
  const { t } = useI18n();
  const act = async (change: () => Promise<unknown>) => {
    try {
      await change();
      onChanged();
    } catch (e) {
      onError(String(e));
    }
  };
  return (
    <ContextMenu x={menu.x} y={menu.y} onClose={onClose}>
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
      <button
        role="menuitem"
        onClick={() => {
          const item = menu.item;
          onClose();
          onLater(item);
        }}
      >
        <BookmarkIcon size={15} filled={isLater} />
        <span>{t(isLater ? "later.remove" : "later.add")}</span>
      </button>
      <button
        role="menuitem"
        onClick={() => {
          const item = menu.item;
          onClose();
          onSaveTo(item);
        }}
      >
        <PlaylistIcon size={15} />
        <span>{t("playlist.saveMenu")}</span>
      </button>
      {onRemoveFromList && (
        <button
          role="menuitem"
          onClick={() => {
            const item = menu.item;
            onClose();
            onRemoveFromList(item);
          }}
        >
          <TrashIcon size={15} />
          <span>{t("playlist.remove")}</span>
        </button>
      )}
      {isOnline(menu.item) ? (
        !isLive(menu.item.details) && (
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
        )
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
    </ContextMenu>
  );
}
