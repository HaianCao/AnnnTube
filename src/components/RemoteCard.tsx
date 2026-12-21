import { useEffect, useRef, useState, type ReactNode } from "react";
import { moveMenuFocus, pressable } from "../a11y";
import { fmtDuration } from "../api";
import { useI18n } from "../i18n";
import type { MediaDetails } from "../types";
import { DownloadIcon, FilmIcon, MoreIcon, PlaySolidIcon } from "./Icons";
import { StatsLine, ThumbBadges, VerifiedMark } from "./MediaBadges";

interface Props {
  title: string;
  subtitle: string;
  /** Why it is recommended, shown under the subtitle. */
  thumbnail: string | null;
  duration: number;
  isShort?: boolean;
  resolving?: boolean;
  canDownload?: boolean;
  customThumb?: ReactNode;
  /** Optional source details: views, upload date, live state, resolution. */
  details?: MediaDetails | null;
  onPlay: () => void;
  onDownload?: () => void;
  /** The card's own menu, opened by its ⋮ button or a right click. */
  menu?: CardMenuItem[];
}

export interface CardMenuItem {
  label: string;
  icon?: ReactNode;
  onClick: () => void;
}

/** A card's menu at x, y; any click elsewhere or Escape closes it. */
function CardMenu({ x, y, items, onClose }: { x: number; y: number; items: CardMenuItem[]; onClose: () => void }) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("click", onClose);
    window.addEventListener("contextmenu", onClose);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", onClose);
      window.removeEventListener("contextmenu", onClose);
      window.removeEventListener("keydown", onKey);
    };
  }, [onClose]);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>("[role='menuitem']")?.focus();
  }, []);
  return (
    <div
      ref={ref}
      className="ctx-menu"
      role="menu"
      onKeyDown={moveMenuFocus}
      style={{ left: Math.min(x, window.innerWidth - 260), top: Math.min(y, window.innerHeight - 50 * items.length - 20) }}
      onClick={(e) => e.stopPropagation()}
    >
      {items.map((it) => (
        <button
          key={it.label}
          role="menuitem"
          onClick={() => {
            onClose();
            it.onClick();
          }}
        >
          {it.icon}
          <span>{it.label}</span>
        </button>
      ))}
    </div>
  );
}

import { CardTitle } from "./CardTitle";
import { cardThumbnail } from "../mediaFormat";

export function RemoteCard({
  title,
  subtitle,
  thumbnail,
  duration,
  isShort = false,
  resolving = false,
  canDownload = false,
  customThumb,
  details,
  onPlay,
  onDownload,
  menu,
}: Props) {
  const { t } = useI18n();
  const [menuAt, setMenuAt] = useState<{ x: number; y: number } | null>(null);
  const hasMenu = !!menu && menu.length > 0;
  return (
    <div
      className="card"
      onContextMenu={
        hasMenu
          ? (e) => {
              e.preventDefault();
              e.stopPropagation();
              setMenuAt({ x: e.clientX, y: e.clientY });
            }
          : undefined
      }
    >
      <div
        className={`thumb-wrap${isShort ? " short-thumb" : ""}`}
        {...pressable(onPlay, t("card.playNamed", { title }))}
      >
        {customThumb ??
          (thumbnail ? (
            <img className="thumb-img" src={cardThumbnail(thumbnail, isShort) ?? undefined} alt="" loading="lazy" referrerPolicy="no-referrer" />
          ) : (
            <div className="thumb-placeholder">
              <FilmIcon size={34} />
            </div>
          ))}
        {isShort && <span className="compressed-badge">Short</span>}
        {duration > 0 && <span className="dur-badge">{fmtDuration(duration)}</span>}
        <ThumbBadges details={details} />
        <div className="thumb-play-hover" aria-hidden="true">
          <PlaySolidIcon size={22} />
        </div>
      </div>
      <div className={hasMenu ? "card-meta has-menu" : "card-meta"}>
        {hasMenu && (
          <button
            className="card-more"
            title={t("rec.more")}
            aria-label={t("rec.more")}
            aria-haspopup="menu"
            aria-expanded={!!menuAt}
            onClick={(e) => {
              e.stopPropagation();
              const r = e.currentTarget.getBoundingClientRect();
              setMenuAt(menuAt ? null : { x: r.right - 215, y: r.bottom + 4 });
            }}
          >
            <MoreIcon size={16} />
          </button>
        )}
        <CardTitle text={title} />
        <div className="card-sub">
          {subtitle}
          <VerifiedMark details={details} />
        </div>
        <StatsLine details={details} />
        {canDownload && onDownload && (
          <div className="remote-card-actions">
            <button
              className="btn accent"
              disabled={resolving}
              onClick={onPlay}
            >
              <PlaySolidIcon size={12} />
              <span>{resolving ? (isShort ? "..." : t("card.opening")) : t("card.watch")}</span>
            </button>
            <button className="btn" onClick={onDownload}>
              <DownloadIcon size={13} />
              <span>{isShort ? t("card.save") : t("card.download")}</span>
            </button>
          </div>
        )}
      </div>
      {menuAt && menu && <CardMenu x={menuAt.x} y={menuAt.y} items={menu} onClose={() => setMenuAt(null)} />}
    </div>
  );
}
