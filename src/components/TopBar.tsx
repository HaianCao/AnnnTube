import type { RefObject } from "react";
import { pressable } from "../a11y";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useI18n } from "../i18n";
import {
  BrandLogo,
  CloseIcon,
  MenuIcon,
  PlusIcon,
  RefreshIcon,
  SearchIcon,
  WinCloseIcon,
  WinMaxIcon,
  WinMinIcon,
  WinRestoreIcon,
} from "./Icons";

/** The bar at the top: menu, logo, search with suggestions, adding and
 * rescanning videos, and the window's own buttons. */
export function TopBar({
  sidebarOpen,
  onToggleSidebar,
  onHome,
  query,
  onQueryChange,
  onClearResults,
  onSearch,
  searchFocused,
  onSearchFocus,
  suggestions,
  inputRef,
  searchesOnline,
  onAddVideos,
  onRescan,
  scanning,
  windowControls,
  maximized,
}: {
  sidebarOpen: boolean;
  onToggleSidebar: () => void;
  onHome: () => void;
  query: string;
  onQueryChange: (q: string) => void;
  /** Drops the online results, and a search still running. */
  onClearResults: () => void;
  /** Searches for `q`, or for the query when left out. */
  onSearch: (q?: string) => void;
  searchFocused: boolean;
  onSearchFocus: (focused: boolean) => void;
  suggestions: string[];
  inputRef: RefObject<HTMLInputElement | null>;
  /** Whether an extension is on, so the search box offers to search online. */
  searchesOnline: boolean;
  onAddVideos: () => void;
  onRescan: () => void;
  scanning: boolean;
  windowControls: boolean;
  maximized: boolean;
}) {
  const { t } = useI18n();
  return (
    <header className="topbar" data-tauri-drag-region>
      <div className="topbar-left">
        <button
          className="ghost-btn icon-only"
          onClick={onToggleSidebar}
          title={sidebarOpen ? t("app.sidebarCollapse") : t("app.sidebarExpand")}
        >
          <MenuIcon size={17} />
        </button>
        <div className="logo" {...pressable(onHome, t("nav.home"))}>
          <BrandLogo size={30} />
          <span className="logo-text">
            Annn<span className="logo-accent">Tube</span>
          </span>
        </div>
      </div>
      <div className="search-box" data-tour="search">
        <SearchIcon size={16} className="search-icon" />
        <input
          ref={inputRef}
          value={query}
          onFocus={() => onSearchFocus(true)}
          onBlur={() => window.setTimeout(() => onSearchFocus(false), 160)}
          onChange={(e) => {
            const v = e.target.value;
            onQueryChange(v);
            onSearchFocus(true);
            if (!v.trim()) {
              onClearResults();
            }
          }}
          onKeyDown={(e) => {
            // Enter that ends typing with an input method is not a search yet.
            if (e.key === "Enter" && !e.nativeEvent.isComposing) {
              onSearch();
            }
          }}
          placeholder={
            searchesOnline
              ? t("topbar.searchOnlinePlaceholder")
              : t("topbar.searchPlaceholder")
          }
        />
        {searchFocused && suggestions.length > 0 && (
          <div className="search-suggest">
            {suggestions.map((s) => (
              <button
                key={s}
                className="search-suggest-item"
                onMouseDown={(e) => {
                  if (e.button !== 0) return;
                  e.preventDefault();
                  onQueryChange(s);
                  onSearch(s);
                }}
              >
                <SearchIcon size={13} />
                <span>{s}</span>
              </button>
            ))}
          </div>
        )}
        {query && (
          <button
            className="search-clear"
            onClick={() => {
              onClearResults();
              onQueryChange("");
            }}
            title={t("topbar.clearSearch")}
          >
            <CloseIcon size={14} />
          </button>
        )}
      </div>
      <div className="topbar-actions">
        <button
          className="primary-btn add-top-btn"
          data-tour="add"
          onClick={onAddVideos}
          title={t("app.importFiles")}
        >
          <PlusIcon size={15} />
          <span className="btn-label">{t("topbar.addVideo")}</span>
        </button>
        <button
          className="ghost-btn rescan-top-btn"
          onClick={onRescan}
          title={t("topbar.rescan")}
        >
          <RefreshIcon size={15} className={scanning ? "spin" : ""} />
          <span className="btn-label">{t("topbar.rescan")}</span>
        </button>
        {windowControls && (
        <div className="win-controls">
          <button
            className="win-btn"
            onClick={() => void getCurrentWindow().minimize()}
            title={t("win.minimize")}
          >
            <WinMinIcon size={14} />
          </button>
          <button
            className="win-btn"
            onClick={() => void getCurrentWindow().toggleMaximize()}
            title={maximized ? t("win.restore") : t("win.maximize")}
          >
            {maximized ? <WinRestoreIcon size={13} /> : <WinMaxIcon size={13} />}
          </button>
          <button
            className="win-btn close"
            onClick={() => void getCurrentWindow().close()}
            title={t("win.close")}
          >
            <WinCloseIcon size={14} />
          </button>
        </div>
        )}
      </div>
    </header>
  );
}
