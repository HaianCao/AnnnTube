import { useRef } from "react";
import { fullRows, planSearchBlocks, type RecBlock } from "../homeLayout";
import { useI18n } from "../i18n";
import type { MediaKind, UnifiedMediaItem } from "../media/adapter";
import type { RemoteVideoItem, VideoItem } from "../types";
import { SourceLine } from "./ChannelLink";
import { CollectionShelf } from "./CollectionCard";
import { Thumb } from "./LibraryCard";
import { LoadingMore } from "./LoadingMore";
import { MixedFeed } from "./MixedFeed";
import { RemoteCard, type CardMenuItem } from "./RemoteCard";
import { VirtualGrid } from "./VirtualGrid";
import { CardSkeletons } from "./CardSkeletons";

/** Search results from the library and the sources turned on: videos with
 * rows of Shorts between them, or only one kind. */
export function SearchResults({
  kindFilter,
  onKindFilter,
  collections,
  searching,
  error,
  results,
  videos,
  shorts,
  hasMore,
  loadingMore,
  layoutKey,
  cols,
  resolvingUrl,
  onOpenCollection,
  onPlayLocal,
  onPlayUrl,
  onOpenShort,
  menuFor,
}: {
  kindFilter: "all" | MediaKind;
  onKindFilter: (kind: "all" | MediaKind) => void;
  /** Channels, playlists and series found for this search, when asked for it. */
  collections: { items: RemoteVideoItem[]; loading: boolean } | null;
  searching: boolean;
  error: string;
  results: UnifiedMediaItem[];
  videos: UnifiedMediaItem[];
  shorts: UnifiedMediaItem[];
  hasMore: boolean;
  loadingMore: boolean;
  /** What was searched for, and where. */
  layoutKey: string;
  cols: { video: number; short: number };
  resolvingUrl: string;
  onOpenCollection: (r: RemoteVideoItem) => void;
  onPlayLocal: (v: VideoItem) => void;
  onPlayUrl: (url: string, title: string) => void;
  /** Opens the Shorts player at this one of `shorts`. */
  onOpenShort: (index: number) => void;
  menuFor: (item: UnifiedMediaItem) => CardMenuItem[];
}) {
  const { t } = useI18n();
  /** The layout on screen, which loading more only extends below. */
  const layoutRef = useRef<{ key: string; blocks: RecBlock[] } | null>(null);
  return (
    <section className="remote-section">
      <div className="library-toolbar">
        <h3 className="section-title">{t("lib.treeTitle")}</h3>
        <div className="toolbar-controls">
          <button
            className={`btn ${kindFilter === "all" ? "accent" : ""}`}
            onClick={() => onKindFilter("all")}
          >
            {t("lib.filterAll")}
          </button>
          <button
            className={`btn ${kindFilter === "video" ? "accent" : ""}`}
            onClick={() => onKindFilter("video")}
          >
            {t("lib.treeLong")}
          </button>
          <button
            className={`btn ${kindFilter === "short" ? "accent" : ""}`}
            onClick={() => onKindFilter("short")}
          >
            {t("lib.treeShorts")}
          </button>
        </div>
      </div>
      {kindFilter === "all" && collections && (
        <CollectionShelf
          title={t("lib.collectionsTitle")}
          items={collections.items}
          loading={collections.loading}
          onOpen={onOpenCollection}
        />
      )}
      {searching && <CardSkeletons cols={cols.video} />}
      {error && <div className="empty error">{error}</div>}
      {!searching && !error && results.length === 0 && <div className="empty">{t("lib.searchEmpty")}</div>}
      {!searching && results.length > 0 && (
        <>
          {(() => {
            const renderVideoCard = (item: UnifiedMediaItem) => (
              <RemoteCard
                key={`${item.sourceId}:${item.key}`}
                title={item.title}
                subtitle={
                  <SourceLine
                    source={item.sourceName}
                    sourceId={item.sourceId}
                    by={item.subtitle}
                    url={item.details?.channel_url}
                  />
                }
                thumbnail={item.thumbnail}
                duration={item.duration}
                details={item.details}
                resolving={resolvingUrl === item.key}
                customThumb={item.rawLocal ? <Thumb item={item.rawLocal} /> : undefined}
                onPlay={() =>
                  item.rawLocal
                    ? onPlayLocal(item.rawLocal)
                    : onPlayUrl(item.key, item.title)
                }
                menu={menuFor(item)}
              />
            );
            const renderShortCard = (item: UnifiedMediaItem, globalIdx: number) => (
              <RemoteCard
                key={`${item.sourceId}:${item.key}`}
                title={item.title}
                subtitle={item.sourceName}
                thumbnail={item.thumbnail}
                duration={item.duration}
                details={item.details}
                isShort
                resolving={resolvingUrl === item.key}
                customThumb={item.rawLocal ? <Thumb item={item.rawLocal} /> : undefined}
                onPlay={() => onOpenShort(globalIdx)}
                menu={menuFor(item)}
              />
            );

            if (kindFilter === "video") {
              return (
                <VirtualGrid
                  className="grid"
                  cols={cols.video}
                  items={videos.slice(0, fullRows(videos.length, cols.video, hasMore))}
                  render={renderVideoCard}
                />
              );
            }
            if (kindFilter === "short") {
              return (
                <VirtualGrid
                  className="grid shorts-grid"
                  cols={cols.short}
                  estimateRowHeight={330}
                  items={shorts.slice(0, fullRows(shorts.length, cols.short, hasMore))}
                  render={renderShortCard}
                />
              );
            }
            const key = `${cols.video}|${cols.short}|${layoutKey}`;
            const shown = layoutRef.current?.key === key ? layoutRef.current.blocks : [];
            const blocks = planSearchBlocks(videos.length, shorts.length, cols.video, cols.short, hasMore, shown);
            layoutRef.current = { key, blocks };
            return (
              <MixedFeed
                blocks={blocks}
                videos={videos}
                shorts={shorts}
                cols={cols}
                renderVideo={renderVideoCard}
                renderShort={renderShortCard}
              />
            );
          })()}

          {loadingMore && <LoadingMore />}
        </>
      )}
    </section>
  );
}
