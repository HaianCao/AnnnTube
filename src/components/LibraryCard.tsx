import { useEffect, useState } from "react";
import { pressable } from "../a11y";
import { CardTitle } from "./CardTitle";
import { StatsLine, ThumbBadges, VerifiedMark } from "./MediaBadges";
import { CheckIcon, FilmIcon, PlaySolidIcon } from "./Icons";
import { fmtDuration, fmtSize, thumbUrl } from "../api";
import { cardThumbnail, fmtDate, sourceLine } from "../mediaFormat";
import { sourceLabel } from "../media/adapter";
import { useI18n } from "../i18n";
import type { VideoItem } from "../types";

/** The picture of a library video: its local frame or its source's image. */
export function Thumb({ item }: { item: VideoItem }) {
  const thumb = item.thumbnail;
  const isRemote = !!thumb && (thumb.startsWith("http://") || thumb.startsWith("https://"));
  // Worked out on every render, so it follows the extensions' rules once they load.
  const remoteUrl = isRemote ? cardThumbnail(thumb) ?? "" : "";
  const [localUrl, setLocalUrl] = useState<string>("");
  useEffect(() => {
    let alive = true;
    setLocalUrl("");
    if (thumb && !isRemote) {
      void thumbUrl(thumb)
        .then((u) => {
          if (alive) setLocalUrl(u);
        })
        .catch(() => undefined);
    }
    return () => {
      alive = false;
    };
  }, [thumb, isRemote]);
  const url = isRemote ? remoteUrl : localUrl;
  if (!url) {
    return (
      <div className="thumb-placeholder">
        <FilmIcon size={34} />
      </div>
    );
  }
  // No Referer: image CDNs such as Bilibili's refuse requests from other sites.
  return <img className="thumb-img" src={url} alt="" loading="lazy" referrerPolicy="no-referrer" />;
}

/** A video of the library or the history, with its progress. */
export function Card({
  item,
  onPlay,
  onMenu,
  saved = false,
}: {
  item: VideoItem;
  /** In Watch later, where `modified` of an online video is when it was added. */
  saved?: boolean;
  onPlay: () => void;
  onMenu: (x: number, y: number) => void;
}) {
  const { t, lang } = useI18n();
  const pct = Math.round(item.progress * 100);
  const isRemote = !!item.sourceId && item.sourceId !== "local";
  const details = isRemote ? item.details : { width: item.width, height: item.height };
  const watchedPct = pct >= 1 && !item.watched ? ` · ${t("card.watchedPct", { n: pct })}` : "";
  return (
    <div
      className="card"
      {...pressable(onPlay, t("card.playNamed", { title: item.name }))}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu(e.clientX, e.clientY);
      }}
      title={item.description || item.path}
    >
      <div className="thumb-wrap">
        <Thumb item={item} />
        <div className="thumb-play-hover" aria-hidden="true">
          <PlaySolidIcon size={22} />
        </div>
        {item.duration > 0 && <span className="dur-badge">{fmtDuration(item.duration)}</span>}
        {item.watched && (
          <span className="watched-badge">
            <CheckIcon size={11} /> {t("card.watched")}
          </span>
        )}
        {item.path.toLowerCase().endsWith(".annntube.mp4") && <span className="compressed-badge">AV1</span>}
        <ThumbBadges details={details} />
        {item.progress > 0 && !item.watched && (
          <div className="progress-track">
            <div className="progress-fill" style={{ width: `${pct}%` }} />
          </div>
        )}
      </div>
      <div className="card-meta">
        <CardTitle text={item.name} />
        {isRemote ? (
          <>
            <div className="card-sub">
              {sourceLine(sourceLabel(item.sourceId!), item.uploader)}
              <VerifiedMark details={details} />
            </div>
            <StatsLine details={details} />
            <div className="card-sub">
              {t(saved ? "card.savedOn" : "card.lastWatched", { date: fmtDate(item.modified, lang) })}
              {watchedPct}
            </div>
          </>
        ) : (
          <div className="card-sub">
            {`${item.ext.toUpperCase()} · ${fmtSize(item.size)} · ${fmtDate(item.modified, lang)}`}
            {watchedPct}
          </div>
        )}
      </div>
    </div>
  );
}
