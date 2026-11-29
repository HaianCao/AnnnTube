import type { ReactNode } from "react";
import { fmtDuration } from "../api";
import { useI18n } from "../i18n";
import { DownloadIcon, FilmIcon, PlaySolidIcon } from "./Icons";

interface Props {
  title: string;
  subtitle: string;
  thumbnail: string | null;
  duration: number;
  isShort?: boolean;
  resolving?: boolean;
  canDownload?: boolean;
  customThumb?: ReactNode;
  onPlay: () => void;
  onDownload?: () => void;
}

export function RemoteCard({
  title,
  subtitle,
  thumbnail,
  duration,
  isShort = false,
  resolving = false,
  canDownload = false,
  customThumb,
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
            <img className="thumb-img" src={thumbnail} alt="" loading="lazy" referrerPolicy="no-referrer" />
          ) : (
            <div className="thumb-placeholder">
              <FilmIcon size={34} />
            </div>
          ))}
        {isShort && <span className="compressed-badge">Short</span>}
        {duration > 0 && <span className="dur-badge">{fmtDuration(duration)}</span>}
        <div className="thumb-play-hover" aria-hidden="true">
          <PlaySolidIcon size={22} />
        </div>
      </div>
      <div className="card-meta">
        <div className="card-title" title={title}>
          {title}
        </div>
        <div className="card-sub">{subtitle}</div>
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
