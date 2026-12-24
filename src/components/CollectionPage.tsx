import { useState } from "react";
import { pressable } from "../a11y";
import { useI18n } from "../i18n";
import { sourceLine } from "../mediaFormat";
import type { CollectionKind, RemoteVideoItem } from "../types";
import { CollectionCard, collectionKindLabel } from "./CollectionCard";
import { ArrowLeftIcon, BellIcon, RefreshIcon } from "./Icons";
import { RemoteCard, type CardMenuItem } from "./RemoteCard";
import { VirtualGrid } from "./VirtualGrid";

/** A channel's, playlist's or series' entries, as its source's extension lists them. */
export interface CollectionView {
  url: string;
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

interface Props {
  view: CollectionView;
  /** The titles of the collections this one was opened from, outermost first. */
  trail: string[];
  cols: number;
  resolvingUrl?: string | null;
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
  const { t } = useI18n();
  const [descOpen, setDescOpen] = useState(false);
  const kindLabel = t(collectionKindLabel(view.kind));
  const meta = [view.pluginName ? `${kindLabel} · ${view.pluginName}` : kindLabel];
  if (view.itemCount) meta.push(t("coll.count", { n: view.itemCount }));
  return (
    <section className="collection-page">
      <div className="library-toolbar collection-head">
        <button className="ghost-btn" onClick={onBack}>
          <ArrowLeftIcon size={14} />
          <span>{t("player.back")}</span>
        </button>
        {view.thumbnail && <img className="collection-cover" src={view.thumbnail} alt="" referrerPolicy="no-referrer" />}
        <div className="collection-title">
          <span className="collection-kind">
            {trail.length > 0 && <span className="collection-trail">{trail.join(" › ")} › </span>}
            {meta.join(" · ")}
          </span>
          <h3 className="section-title">{view.title || (view.loading ? "…" : kindLabel)}</h3>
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
          <button className="ghost-btn follow-btn" aria-pressed={following} onClick={onFollow}>
            <BellIcon size={14} filled={following} />
            <span>{t(following ? "follow.following" : "follow.follow")}</span>
          </button>
        )}
      </div>
      {view.items.length > 0 && (
        <VirtualGrid
          className="grid"
          cols={cols}
          items={view.items}
          render={(r) =>
            r.media_kind === "collection" ? (
              <CollectionCard key={r.webpage_url} item={r} onOpen={() => onOpen(r)} />
            ) : (
              <RemoteCard
                key={r.webpage_url}
                title={r.title}
                subtitle={sourceLine(r.episode ? t("coll.episode", { n: r.episode }) : r.plugin_name, r.uploader)}
                thumbnail={r.thumbnail}
                duration={r.duration}
                isShort={r.media_kind === "short"}
                details={r}
                resolving={resolvingUrl === r.webpage_url}
                onPlay={() => onPlay(r)}
                menu={menuFor(r)}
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
      {(view.loading || view.hasMore) && (
        <div className="collection-more">
          <button className="ghost-btn" disabled={view.loading} onClick={onLoadMore}>
            <RefreshIcon size={14} className={view.loading ? "spin" : ""} />
            <span>{view.loading ? t("coll.loading") : t("coll.loadMore")}</span>
          </button>
        </div>
      )}
    </section>
  );
}
