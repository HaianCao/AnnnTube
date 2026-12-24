import type { ComponentType } from "react";
import { useI18n } from "../i18n";
import type { UpdateInfo } from "../api";
import {
  ClockPlayIcon,
  CompressIcon,
  DownloadIcon,
  GridIcon,
  HistoryIcon,
  HomeIcon,
  PlusIcon,
  PuzzleIcon,
  RefreshIcon,
  SettingsIcon,
  ShortsIcon,
} from "./Icons";
import { DecorPlace } from "./ThemeDecor";

export type View = "home" | "shorts" | "continue" | "all" | "history" | "queue" | "extensions" | "settings";

/** The pages on the left, the update when there is one, and the library folder
 * with adding and rescanning videos. */
export function Sidebar({
  open,
  onClose,
  view,
  onNavigate,
  showQueue,
  update,
  onOpenUpdate,
  root,
  onAddVideos,
  onRescan,
  scanning,
}: {
  open: boolean;
  onClose: () => void;
  view: View;
  onNavigate: (view: View) => void;
  showQueue: boolean;
  update: UpdateInfo | null;
  onOpenUpdate: () => void;
  root: string;
  onAddVideos: () => void;
  onRescan: () => void;
  scanning: boolean;
}) {
  const { t } = useI18n();
  // A narrow window shows the sidebar over the page: picking closes it.
  const closeIfNarrow = () => {
    if (window.innerWidth <= 720) onClose();
  };
  const item = (id: View, Icon: ComponentType<{ size?: number }>, label: string) => (
    <button
      className={view === id ? "side-item active" : "side-item"}
      data-tour={`nav-${id}`}
      onClick={() => { onNavigate(id); closeIfNarrow(); }}
    >
      <Icon size={18} />
      <span>{label}</span>
    </button>
  );
  return (
    <>
      {open && (
        <div
          className="sidebar-backdrop"
          onClick={onClose}
        />
      )}
      <aside className={`sidebar${open ? "" : " collapsed"}`}>
        {item("home", HomeIcon, t("nav.home"))}
        {item("shorts", ShortsIcon, t("nav.shorts"))}
        {item("continue", ClockPlayIcon, t("nav.continue"))}
        {item("all", GridIcon, t("nav.all"))}
        {item("history", HistoryIcon, t("nav.history"))}
        {showQueue && item("queue", CompressIcon, t("nav.queue"))}
        <div className="side-divider" />
        {item("extensions", PuzzleIcon, t("nav.extensions"))}
        {item("settings", SettingsIcon, t("nav.settings"))}
        {update?.available && (
          <button
            className="side-item update-item"
            title={t("update.title", { version: update.version })}
            onClick={() => { onOpenUpdate(); closeIfNarrow(); }}
          >
            <DownloadIcon size={18} />
            <span>{t("update.nav")}</span>
            <span className="update-badge">{update.version}</span>
          </button>
        )}
        <DecorPlace place="sidebar" />
        <div className="side-note">
          <div className="side-note-label">{t("nav.scanningDir")}</div>
          <div className="side-path" title={root}>{root || "..."}</div>
          <div className="side-note-actions">
            <button
              className="primary-btn"
              data-tour="add"
              onClick={() => { onAddVideos(); closeIfNarrow(); }}
              title={t("app.importFiles")}
            >
              <PlusIcon size={15} />
              <span>{t("topbar.addVideo")}</span>
            </button>
            <button
              className="ghost-btn icon-only"
              onClick={onRescan}
              title={t("topbar.rescan")}
              aria-label={t("topbar.rescan")}
            >
              <RefreshIcon size={15} className={scanning ? "spin" : ""} />
            </button>
          </div>
          <div className="side-note-hint">
            {t("nav.dropHint")}
          </div>
        </div>
      </aside>
    </>
  );
}
