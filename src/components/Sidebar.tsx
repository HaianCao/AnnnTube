import { useEffect, useRef, useState, type ComponentType } from "react";
import { useI18n } from "../i18n";
import type { UpdateInfo } from "../api";
import {
  BellIcon,
  BookmarkIcon,
  ChevronDownIcon,
  ClockPlayIcon,
  CompressIcon,
  DownloadIcon,
  GridIcon,
  HistoryIcon,
  HomeIcon,
  PlaylistIcon,
  PlusIcon,
  PuzzleIcon,
  RefreshIcon,
  SettingsIcon,
  ShortsIcon,
} from "./Icons";
import { DecorPlace } from "./ThemeDecor";

export type View = "home" | "shorts" | "following" | "continue" | "later" | "playlists" | "all" | "history" | "queue" | "extensions" | "settings";

/** The pages on the left, the update when there is one, and adding and
 * rescanning videos. */
export function Sidebar({
  open,
  onClose,
  view,
  onNavigate,
  showQueue,
  update,
  onOpenUpdate,
  onAddVideos,
  onRescan,
  scanning,
  newVideos,
}: {
  open: boolean;
  onClose: () => void;
  view: View;
  onNavigate: (view: View) => void;
  showQueue: boolean;
  update: UpdateInfo | null;
  onOpenUpdate: () => void;
  onAddVideos: () => void;
  onRescan: () => void;
  scanning: boolean;
  /** New videos in what the user follows. */
  newVideos: number;
}) {
  const { t } = useI18n();
  // Only a few pages show at once, which leaves the theme's pictures their
  // room; the others are scrolled to.
  const pagesRef = useRef<HTMLDivElement>(null);
  const [hidden, setHidden] = useState<"none" | "below" | "above">("none");
  const measure = () => {
    const el = pagesRef.current;
    if (!el) return;
    const rest = el.scrollHeight - el.clientHeight;
    setHidden(rest <= 1 ? "none" : el.scrollTop < rest - 1 ? "below" : "above");
  };
  useEffect(measure, [showQueue]);
  useEffect(() => {
    pagesRef.current?.querySelector(".active")?.scrollIntoView?.({ block: "nearest" });
  }, [view]);
  // A narrow window shows the sidebar over the page: picking closes it.
  const closeIfNarrow = () => {
    if (window.innerWidth <= 720) onClose();
  };
  const item = (id: View, Icon: ComponentType<{ size?: number }>, label: string, count = 0) => (
    <button
      className={view === id ? "side-item active" : "side-item"}
      data-tour={`nav-${id}`}
      onClick={() => { onNavigate(id); closeIfNarrow(); }}
    >
      <Icon size={18} />
      <span>{label}</span>
      {count > 0 && (
        <span className="update-badge" title={t("follow.waiting", { n: count })}>
          {count > 99 ? "99+" : count}
        </span>
      )}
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
        <div className="side-pages" ref={pagesRef} onScroll={measure}>
        {item("home", HomeIcon, t("nav.home"))}
        {item("shorts", ShortsIcon, t("nav.shorts"))}
        {item("following", BellIcon, t("nav.following"), newVideos)}
        {item("continue", ClockPlayIcon, t("nav.continue"))}
        {item("later", BookmarkIcon, t("nav.later"))}
        {item("playlists", PlaylistIcon, t("nav.playlists"))}
        {item("all", GridIcon, t("nav.all"))}
        {item("history", HistoryIcon, t("nav.history"))}
        {showQueue && item("queue", CompressIcon, t("nav.queue"))}
        </div>
        <div className="side-divider">
          {hidden !== "none" && (
            <button
              className={hidden}
              title={t(hidden === "below" ? "nav.more" : "nav.less")}
              aria-label={t(hidden === "below" ? "nav.more" : "nav.less")}
              onClick={() => {
                const el = pagesRef.current;
                el?.scrollTo({ top: hidden === "below" ? el.scrollHeight : 0, behavior: "smooth" });
              }}
            >
              <ChevronDownIcon size={13} />
            </button>
          )}
        </div>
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
          <div className="side-note-hint">{t("nav.dropHint")}</div>
        </div>
      </aside>
    </>
  );
}
