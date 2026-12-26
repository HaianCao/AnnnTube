import type { ComponentProps } from "react";
import { pressable } from "../a11y";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useI18n } from "../i18n";
import {
  BrandLogo,
  MenuIcon,
  WinCloseIcon,
  WinMaxIcon,
  WinMinIcon,
  WinRestoreIcon,
} from "./Icons";
import { SearchBox } from "./SearchBox";
import { DecorPlace } from "./ThemeDecor";

/** The bar at the top: menu, logo, search with suggestions and the window's
 * own buttons. The window is moved by any part of it that is not a control. */
export function TopBar({
  sidebarOpen,
  onToggleSidebar,
  onHome,
  search,
  windowControls,
  maximized,
}: {
  sidebarOpen: boolean;
  onToggleSidebar: () => void;
  onHome: () => void;
  search: ComponentProps<typeof SearchBox>;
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
      <SearchBox {...search} />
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
