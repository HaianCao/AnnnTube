import { useState } from "react";
import { pressable } from "../a11y";
import { useI18n } from "../i18n";
import { sameLinkKey } from "../mediaFormat";
import type { CollectionKind, RemoteVideoItem } from "../types";
import { SourceLine } from "./ChannelLink";
import { CardSkeletons } from "./CardSkeletons";
import { CollectionCard, collectionKindLabel } from "./CollectionCard";
import { ArrowLeftIcon, BellIcon, RefreshIcon } from "./Icons";
import { LoadingMore } from "./LoadingMore";
import { OnlineCard } from "./OnlineCard";
import type { CardMenuItem } from "./RemoteCard";
import { VirtualGrid } from "./VirtualGrid";

/** A channel's, playlist's or series' entries, as its source's extension lists them. */
export interface CollectionView {
  url: string;
  /** A channel's link as its videos give it, when it was opened by another. */
  channelUrl?: string;
  kind: CollectionKind;
  title: string;
  pluginName: string;
  description?: string;
  thumbnail?: string;
  itemCount?: number;
  /** Videos, or collections inside it (a series' seasons). */
  items: RemoteVideoItem[];
  hasMore: boolean;
  loading: boolean;
  error?: string;
}

/** Whether `view` is the page of the channel at `url`, by either of its links. */
export const isPageOf = (view: CollectionView, url: string): boolean =>
  [view.url, view.channelUrl].some((u) => !!u && sameLinkKey(u) === sameLinkKey(url));

interface Props {
  view: CollectionView;
  /** The titles of the collections this one was opened from, outermost first. */
  trail: string[];
  cols: number;
  resolvingUrl: string;
  onBack: () => void;
  onLoadMore: () => void;
  onPlay: (item: RemoteVideoItem) => void;
  onOpen: (item: RemoteVideoItem) => void;
  /** Whether it is followed, and changing that. */
  following: boolean;
  onFollow: () => void;
  menuFor: (item: RemoteVideoItem) => CardMenuItem[];
}

export function CollectionPage({ view, trail, cols, resolvingUrl, onBack, onLoadMore, onPlay, onOpen, following, onFollow, menuFor }: Props) {
  const { t, lang } = useI18n();
  const [descOpen, setDescOpen] = useState(false);
  const kindLabel = t(collectionKindLabel(view.kind));
  const meta = [kindLabel, view.pluginName, view.itemCount ? t("coll.count", { n: view.itemCount.toLocaleString(lang) }) : ""].filter(Boolean);
  const isChannel = view.kind === "channel";
  /** Whether a video is by the channel this page is of. */
  const ownVideo = (r: RemoteVideoItem) =>
    isChannel && (!r.uploader || r.uploader === view.title || (!!r.channel_url && isPageOf(view, r.channel_url)));
  return (
    <section className="collection-page">
      <div className="collection-back">
        <button className="ghost-btn" onClick={onBack}>
          <ArrowLeftIcon size={14} />
          <span>{t("player.back")}</span>
        </button>
        {trail.length > 0 && <span className="collection-trail">{trail.join(" › ")}</span>}
      </div>
      <header className={`collection-head${isChannel ? " is-channel" : ""}`}>
        {view.thumbnail ? (
          <img className="collection-cover" src={view.thumbnail} alt="" referrerPolicy="no-referrer" />
        ) : (
          isChannel && (
            <span className="collection-cover collection-letter" aria-hidden="true">
              {[...view.title.trim()][0]?.toUpperCase()}
            </span>
          )
        )}
        <div className="collection-title">
          <h2>{view.title || (view.loading ? "…" : kindLabel)}</h2>
          <span className="collection-kind">{meta.join(" · ")}</span>
          {view.description && (
            <p
              className={`collection-desc${descOpen ? " open" : ""}`}
              {...pressable(() => setDescOpen((o) => !o))}
              aria-expanded={descOpen}
            >
              {view.description}
            </p>
          )}
        </div>
        {/* A list of lists (a series' seasons) has no videos of its own to look for. */}
        {(following || view.items.some((i) => i.media_kind !== "collection")) && (
          <button className={`follow-btn ${following ? "ghost-btn" : "btn accent"}`} aria-pressed={following} onClick={onFollow}>
            <BellIcon size={14} filled={following} />
            <span>{t(following ? "follow.following" : "follow.follow")}</span>
          </button>
        )}
      </header>
      {view.loading && view.items.length === 0 && <CardSkeletons cols={cols} />}
      {view.items.length > 0 && (
        <VirtualGrid
          className="grid"
          cols={cols}
          items={view.items}
          render={(r) =>
            r.media_kind === "collection" ? (
              <CollectionCard key={r.webpage_url} item={r} onOpen={() => onOpen(r)} />
            ) : (
              <OnlineCard
                key={r.webpage_url}
                item={r}
                subtitle={
                  ownVideo(r) ? null : (
                    <SourceLine
                      source={r.episode ? t("coll.episode", { n: r.episode }) : r.plugin_name}
                      sourceId={r.plugin_id}
                      by={r.uploader}
                      url={r.channel_url}
                    />
                  )
                }
                resolvingUrl={resolvingUrl}
                onPlay={() => onPlay(r)}
                menuFor={menuFor}
              />
            )
          }
        />
      )}
      {view.error && (
        <div className="empty">
          <p>{view.error}</p>
        </div>
      )}
      {!view.loading && !view.error && view.items.length === 0 && (
        <div className="empty">
          <p>{t("coll.empty")}</p>
        </div>
      )}
      {/* More comes by itself on reaching the end; the button is for when that stopped. */}
      {view.loading && view.items.length > 0 && <LoadingMore />}
      {!view.loading && view.hasMore && (
        <div className="collection-more">
          <button className="ghost-btn" onClick={onLoadMore}>
            <RefreshIcon size={14} />
            <span>{t("coll.loadMore")}</span>
          </button>
        </div>
      )}
    </section>
  );
}
