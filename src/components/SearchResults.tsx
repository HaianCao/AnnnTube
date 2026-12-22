import type { ReactNode } from "react";
import { useI18n } from "../i18n";
import { sourceLine } from "../mediaFormat";
import type { MediaKind, UnifiedMediaItem } from "../media/adapter";
import type { RemoteVideoItem, VideoItem } from "../types";
import { CollectionShelf } from "./CollectionCard";
import { RefreshIcon, ShortsIcon } from "./Icons";
import { Thumb } from "./LibraryCard";
import { RemoteCard } from "./RemoteCard";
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
  cols,
  resolvingUrl,
  onOpenCollection,
  onPlayLocal,
  onPlayUrl,
  onDownload,
  onOpenShort,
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
  cols: { video: number; short: number };
  resolvingUrl: string;
  onOpenCollection: (r: RemoteVideoItem) => void;
  onPlayLocal: (v: VideoItem) => void;
  onPlayUrl: (url: string, title: string) => void;
  onDownload: (url: string, title: string) => void;
  /** Opens the Shorts player at this one of `shorts`. */
  onOpenShort: (index: number) => void;
}) {
  const { t } = useI18n();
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
                subtitle={sourceLine(item.sourceName, item.subtitle)}
                thumbnail={item.thumbnail}
                duration={item.duration}
                details={item.details}
                resolving={resolvingUrl === item.key}
                canDownload={item.canDownload}
                customThumb={item.rawLocal ? <Thumb item={item.rawLocal} /> : undefined}
                onPlay={() =>
                  item.rawLocal
                    ? onPlayLocal(item.rawLocal)
                    : onPlayUrl(item.key, item.title)
                }
                onDownload={() => onDownload(item.key, item.title)}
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
                canDownload={item.canDownload}
                customThumb={item.rawLocal ? <Thumb item={item.rawLocal} /> : undefined}
                onPlay={() => onOpenShort(globalIdx)}
                onDownload={() => onDownload(item.key, item.title)}
              />
            );

            if (kindFilter === "video") {
              const listV =
                hasMore && videos.length >= cols.video
                  ? videos.slice(0, Math.floor(videos.length / cols.video) * cols.video)
                  : videos;
              return (
                <VirtualGrid
                  className="grid"
                  cols={cols.video}
                  items={listV}
                  render={renderVideoCard}
                />
              );
            }
            if (kindFilter === "short") {
              const listS =
                hasMore && shorts.length >= cols.short
                  ? shorts.slice(0, Math.floor(shorts.length / cols.short) * cols.short)
                  : shorts;
              return (
                <VirtualGrid
                  className="grid shorts-grid"
                  cols={cols.short}
                  estimateRowHeight={330}
                  items={listS}
                  render={(it, i) => renderShortCard(it, i)}
                />
              );
            }

            // Responsive YouTube-style interleaved layout:
            // 2 full rows of videos (videoCols * 2) -> 1 single full row of Shorts (shortCols) — zero blank holes!
            const VIDEOS_PER_BLOCK = cols.video * 2;
            const SHORTS_PER_SHELF = cols.short;
            const sections: ReactNode[] = [];
            let vCursor = 0;
            let sCursor = 0;
            let blockIdx = 0;
            while (vCursor < videos.length || sCursor < shorts.length) {
              const remainingV = videos.length - vCursor;
              const fullV = Math.floor(remainingV / cols.video) * cols.video;
              const takeV =
                remainingV >= VIDEOS_PER_BLOCK
                  ? VIDEOS_PER_BLOCK
                  : !hasMore
                    ? remainingV
                    : fullV > 0
                      ? fullV
                      : sections.length === 0 && shorts.length < SHORTS_PER_SHELF
                        ? remainingV
                        : 0;
              const vSlice = takeV > 0 ? videos.slice(vCursor, vCursor + takeV) : [];
              if (vSlice.length > 0) {
                sections.push(
                  <VirtualGrid
                    key={`vblk-${blockIdx}`}
                    className="grid"
                    cols={cols.video}
                    style={blockIdx > 0 ? { marginTop: 22 } : undefined}
                    items={vSlice}
                    render={renderVideoCard}
                  />,
                );
                vCursor += vSlice.length;
              }
              const remainingS = shorts.length - sCursor;
              const takeS =
                remainingS >= SHORTS_PER_SHELF
                  ? SHORTS_PER_SHELF
                  : !hasMore
                    ? remainingS
                    : 0;
              const sSlice = takeS > 0 ? shorts.slice(sCursor, sCursor + takeS) : [];
              if (sSlice.length > 0) {
                const baseIdx = sCursor;
                sections.push(
                  <div key={`sblk-${blockIdx}`} style={{ marginTop: 22 }}>
                    <h4 className="rec-sub-title" style={{ display: "flex", alignItems: "center", gap: 6 }}>
                      <ShortsIcon size={15} />
                      <span>{t("lib.treeShorts")}</span>
                    </h4>
                    <VirtualGrid
                      className="grid shorts-grid"
                      cols={cols.short}
                      estimateRowHeight={330}
                      items={sSlice}
                      render={(it, i) => renderShortCard(it, baseIdx + i)}
                    />
                  </div>,
                );
                sCursor += sSlice.length;
              }
              if (vSlice.length === 0 && sSlice.length === 0) break;
              blockIdx++;
            }
            return sections;
          })()}

          {loadingMore && (
            <div className="load-more-wrap" style={{ marginTop: 20 }}>
              <span className="muted" style={{ display: "inline-flex", alignItems: "center", gap: 8, fontSize: 13 }}>
                <RefreshIcon size={14} className="spin" />
                <span>...</span>
              </span>
            </div>
          )}
        </>
      )}
    </section>
  );
}
