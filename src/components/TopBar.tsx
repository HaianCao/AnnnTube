import type { RefObject } from "react";
import { pressable } from "../a11y";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useI18n } from "../i18n";
import {
  BrandLogo,
  CloseIcon,
  MenuIcon,
  SearchIcon,
  WinCloseIcon,
  WinMaxIcon,
  WinMinIcon,
  WinRestoreIcon,
} from "./Icons";
import { DecorPlace } from "./ThemeDecor";

/** The bar at the top: menu, logo, search with suggestions and the window's
 * own buttons. The window is moved by any part of it that is not a control. */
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
  windowControls: boolean;
  maximized: boolean;
}) {
  const { t } = useI18n();
  return (
    <header className="topbar" data-tauri-drag-region="deep">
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
          <DecorPlace place="logo" />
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
