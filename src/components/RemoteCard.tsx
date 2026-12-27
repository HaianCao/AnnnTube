import { useState, type ReactNode } from "react";
import { pressable } from "../a11y";
import { fmtDuration } from "../api";
import { useI18n } from "../i18n";
import { cardThumbnail } from "../mediaFormat";
import type { MediaDetails } from "../types";
import { CardTitle } from "./CardTitle";
import { ContextMenu } from "./ContextMenu";
import { FilmIcon, MoreIcon, PlaySolidIcon, RefreshIcon } from "./Icons";
import { StatsLine, ThumbBadges, VerifiedMark } from "./MediaBadges";

interface Props {
  title: string;
  /** None on the page of a channel, which says it once. */
  subtitle: ReactNode;
  thumbnail: string | null;
  duration: number;
  isShort?: boolean;
  /** New to the user, on the page of what they follow. */
  isNew?: boolean;
  resolving?: boolean;
  customThumb?: ReactNode;
  /** Optional source details: views, upload date, live state, resolution. */
  details?: MediaDetails | null;
  onPlay: () => void;
  /** The card's own menu, opened by its ⋮ button or a right click. */
  menu?: CardMenuItem[];
}

export interface CardMenuItem {
  label: string;
  icon?: ReactNode;
  onClick: () => void;
}

export function RemoteCard({
  title,
  subtitle,
  thumbnail,
  duration,
  isShort = false,
  isNew = false,
  resolving = false,
  customThumb,
  details,
  onPlay,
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
        {isNew && <span className="new-badge">{t("follow.new")}</span>}
        {isShort && <span className="compressed-badge">{t("shorts.one")}</span>}
        {duration > 0 && <span className="dur-badge">{fmtDuration(duration)}</span>}
        <ThumbBadges details={details} />
        {resolving ? (
          <div className="thumb-play-hover opening" role="status" aria-label={t("card.opening")}>
            <RefreshIcon size={22} className="spin" />
          </div>
        ) : (
          <div className="thumb-play-hover" aria-hidden="true">
            <PlaySolidIcon size={22} />
          </div>
        )}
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
        {subtitle && (
          <div className="card-sub">
            {subtitle}
            <VerifiedMark details={details} />
          </div>
        )}
        <StatsLine details={details} />
      </div>
      {menuAt && menu && (
        <ContextMenu x={menuAt.x} y={menuAt.y} onClose={() => setMenuAt(null)}>
          {menu.map((it) => (
            <button
              key={it.label}
              role="menuitem"
              onClick={() => {
                setMenuAt(null);
                it.onClick();
              }}
            >
              {it.icon}
              <span>{it.label}</span>
            </button>
          ))}
        </ContextMenu>
      )}
    </div>
  );
}
