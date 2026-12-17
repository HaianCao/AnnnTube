import type { ReactNode } from "react";
import { fmtDuration } from "../api";
import { useI18n } from "../i18n";
import type { MediaDetails } from "../types";
import { DownloadIcon, FilmIcon, PlaySolidIcon } from "./Icons";
import { StatsLine, ThumbBadges, VerifiedMark } from "./MediaBadges";

interface Props {
  title: string;
  subtitle: string;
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
}: Props) {
  const { t } = useI18n();
  return (
    <div className="card">
      <div
        className={`thumb-wrap${isShort ? " short-thumb" : ""}`}
        onClick={onPlay}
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
      <div className="card-meta">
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
    </div>
  );
}
