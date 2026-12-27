import { useState } from "react";
import { pressable } from "../a11y";
import { fmtDuration } from "../api";
import { useDragOrder } from "../hooks/useDragOrder";
import { useI18n } from "../i18n";
import { sameLinkKey } from "../mediaFormat";
import { sourceLabel, sourceOf } from "../media/adapter";
import type { VideoItem } from "../types";
import { SourceLine } from "./ChannelLink";
import {
  ArrowLeftIcon,
  CheckIcon,
  EditIcon,
  GripIcon,
  MoreIcon,
  PlaySolidIcon,
  ShuffleIcon,
  TrashIcon,
} from "./Icons";
import { Thumb } from "./LibraryCard";
import { StatsLine } from "./MediaBadges";
import { NameDialog } from "./PlaylistDialogs";
import { VirtualGrid } from "./VirtualGrid";

const uriOf = (v: VideoItem) => v.mediaKey ?? v.path;

/** The same videos in a random order. */
export function shuffled<T>(list: T[], random: () => number = Math.random): T[] {
  const out = [...list];
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(random() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

/** One list of the user's: its videos in the order they play. */
export function PlaylistPage({
  name,
  videos,
  isFiltered,
  isLater,
  resolvingUrl,
  playingKey,
  onBack,
  onPlay,
  onPlayAll,
  onMove,
  onMenu,
  onRename,
  onDelete,
  onRemoveWatched,
}: {
  name: string;
  /** Those to show: a search or a source leaves some out (`isFiltered`). */
  videos: VideoItem[];
  isFiltered: boolean;
  /** Watch Later, which keeps its name and cannot be deleted. */
  isLater: boolean;
  resolvingUrl: string;
  /** What plays in the corner. */
  playingKey: string | null;
  onBack?: () => void;
  /** Plays a video, and after it the others of `order`. */
  onPlay: (v: VideoItem, order: VideoItem[]) => void;
  /** Plays them from the first; `mixed`: in an order of their own. */
  onPlayAll: (order: VideoItem[], mixed: boolean) => void;
  onMove: (uri: string, before: string | null) => void;
  onMenu: (x: number, y: number, v: VideoItem) => void;
  onRename: (name: string) => void;
  onDelete: () => void;
  onRemoveWatched: () => void;
}) {
  const { t, lang } = useI18n();
  const [naming, setNaming] = useState(false);
  const order = useDragOrder(videos.map(uriOf), onMove);
  const total = videos.reduce((sum, v) => sum + (v.duration > 0 ? v.duration : 0), 0);
  // Among a part of the list, a place would not be the one it looks like.
  const canMove = !isFiltered && videos.length > 1;

  return (
    <section className="playlist-page">
      {onBack && (
        <div className="collection-back">
          <button className="ghost-btn" onClick={onBack}>
            <ArrowLeftIcon size={14} />
            <span>{t("player.back")}</span>
          </button>
        </div>
      )}
      <header className="playlist-head">
        <div className="collection-title">
          <h2>{name}</h2>
          <span className="collection-kind">
            {[t("playlist.count", { n: videos.length.toLocaleString(lang) }), total > 0 ? fmtDuration(total) : ""]
              .filter(Boolean)
              .join(" · ")}
          </span>
        </div>
        <div className="playlist-actions">
          {videos.length > 0 && (
            <>
              <button className="btn accent" onClick={() => onPlayAll(videos, false)}>
                <PlaySolidIcon size={14} />
                <span>{t("playlist.play")}</span>
              </button>
              <button
                className="ghost-btn"
                onClick={() => onPlayAll(shuffled(videos), true)}
              >
                <ShuffleIcon size={14} />
                <span>{t("playlist.shuffle")}</span>
              </button>
            </>
          )}
          {videos.some((v) => v.watched) && (
            <button className="ghost-btn" onClick={onRemoveWatched}>
              <CheckIcon size={14} />
              <span>{t("later.removeWatched")}</span>
            </button>
          )}
          {!isLater && (
            <>
              <button
                className="ghost-btn icon-only"
                title={t("playlist.rename")}
                aria-label={t("playlist.rename")}
                onClick={() => setNaming(true)}
              >
                <EditIcon size={15} />
              </button>
              <button
                className="ghost-btn icon-only"
                title={t("playlist.delete")}
                aria-label={t("playlist.delete")}
                onClick={onDelete}
              >
                <TrashIcon size={15} />
              </button>
            </>
          )}
        </div>
      </header>
      {videos.length === 0 && (
        <div className="empty">{t(isFiltered ? "lib.emptyFiltered" : isLater ? "later.empty" : "playlist.empty")}</div>
      )}
      <div ref={order.listRef} className={order.dragging ? "playlist-rows dragging" : "playlist-rows"}>
        <VirtualGrid
          cols={1}
          className="playlist-line"
          estimateRowHeight={88}
          items={videos}
          render={(v, i) => {
            const uri = uriOf(v);
            const pct = Math.round(v.progress * 100);
            return (
              <div
                key={uri}
                data-row={i}
                className={`playlist-row ${order.classOf(i)}${playingKey !== null && sameLinkKey(playingKey) === sameLinkKey(uri) ? " playing" : ""}`}
                {...pressable(() => onPlay(v, videos), t("card.playNamed", { title: v.name }))}
                aria-busy={resolvingUrl === uri}
                onContextMenu={(e) => {
                  e.preventDefault();
                  onMenu(e.clientX, e.clientY, v);
                }}
              >
                {canMove ? (
                  <button
                    className="playlist-grip"
                    title={t("playlist.move")}
                    aria-label={t("playlist.moveNamed", { title: v.name })}
                    {...order.grip(uri)}
                  >
                    <GripIcon size={16} />
                  </button>
                ) : null}
                <span className="playlist-number">{i + 1}</span>
                <div className="thumb-wrap">
                  <Thumb item={v} />
                  {v.duration > 0 && <span className="dur-badge">{fmtDuration(v.duration)}</span>}
                  {v.progress > 0 && !v.watched && (
                    <div className="progress-track">
                      <div className="progress-fill" style={{ width: `${pct}%` }} />
                    </div>
                  )}
                </div>
                <div className="playlist-text">
                  <div className="playlist-title" title={v.name}>{v.name}</div>
                  <div className="card-sub">
                    <SourceLine
                      source={sourceLabel(sourceOf(v))}
                      sourceId={sourceOf(v)}
                      by={v.uploader}
                      url={v.details?.channel_url}
                    />
                  </div>
                  {v.watched ? (
                    <div className="card-sub playlist-watched">
                      <CheckIcon size={11} /> {t("card.watched")}
                    </div>
                  ) : (
                    <StatsLine details={v.details} />
                  )}
                </div>
                <button
                  className="ghost-btn icon-only playlist-more"
                  title={t("rec.more")}
                  aria-label={t("rec.more")}
                  aria-haspopup="menu"
                  onClick={(e) => {
                    e.stopPropagation();
                    const r = e.currentTarget.getBoundingClientRect();
                    onMenu(r.right - 215, r.bottom + 4, v);
                  }}
                >
                  <MoreIcon size={16} />
                </button>
              </div>
            );
          }}
        />
      </div>
      {naming && (
        <NameDialog title={t("playlist.rename")} name={name} onDone={onRename} onClose={() => setNaming(false)} />
      )}
    </section>
  );
}
