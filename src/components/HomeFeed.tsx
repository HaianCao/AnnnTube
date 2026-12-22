import type { ReactNode, RefObject } from "react";
import { planRecBlocks, type RecBlock } from "../homeLayout";
import { useI18n } from "../i18n";
import { sourceLine } from "../mediaFormat";
import type { RemoteVideoItem } from "../types";
import { CollectionShelf } from "./CollectionCard";
import { RefreshIcon, SearchIcon, ShortsIcon } from "./Icons";
import { RemoteCard, type CardMenuItem } from "./RemoteCard";
import { VirtualGrid } from "./VirtualGrid";
import { CardSkeletons } from "./CardSkeletons";

/** Home's recommendations: videos with rows of Shorts between them, and the
 * shelf of channels and playlists under the first rows; or a card that invites
 * a first search. */
export function HomeFeed({
  items,
  loading,
  loadingMore,
  hasMore,
  flush,
  collections,
  layoutKey,
  layoutRef,
  cols,
  resolvingUrl,
  onRefresh,
  onOpenCollection,
  onPlayUrl,
  onDownload,
  onOpenShort,
  onSearchNow,
  menuFor,
}: {
  items: RemoteVideoItem[];
  loading: boolean;
  loadingMore: boolean;
  hasMore: boolean;
  /** Nothing above it on the page, so no line or space on top. */
  flush: boolean;
  collections: { items: RemoteVideoItem[]; loading: boolean } | null;
  /** What else decides the layout besides the column counts. */
  layoutKey: string;
  /** The layout on screen, which loading more only extends below. */
  layoutRef: RefObject<{ key: string; blocks: RecBlock[] } | null>;
  cols: { video: number; short: number };
  resolvingUrl: string;
  onRefresh: () => void;
  onOpenCollection: (r: RemoteVideoItem) => void;
  onPlayUrl: (url: string, title: string) => void;
  onDownload: (url: string, title: string) => void;
  /** Opens the Shorts player at this one of the Shorts in `items`. */
  onOpenShort: (index: number) => void;
  onSearchNow: () => void;
  /** The menu of a recommended video (Not interested). */
  menuFor: (r: RemoteVideoItem) => CardMenuItem[];
}) {
  const { t } = useI18n();
  return loading || items.length > 0 ? (
    <section
      className="remote-section"
      style={flush ? { marginTop: 0, paddingTop: 0, borderTop: "none" } : undefined}
    >
      <div className="library-toolbar">
        <h3 className="section-title">{t("lib.recsTitle")}</h3>
        <button
          className="ghost-btn"
          disabled={loading}
          onClick={onRefresh}
        >
          <RefreshIcon size={14} className={loading ? "spin" : ""} />
          <span>{loading ? "..." : t("lib.refreshRecs")}</span>
        </button>
      </div>
      {loading && items.length === 0 && <CardSkeletons cols={cols.video} />}
      {(() => {
        const recVideos = items.filter((r) => r.media_kind !== "short");
        const recShorts = items.filter((r) => r.media_kind === "short");
        const sections: ReactNode[] = [];
        const key = `${cols.video}|${cols.short}|${layoutKey}`;
        const shownBlocks = layoutRef.current?.key === key ? layoutRef.current.blocks : [];
        const blocks = planRecBlocks(
          recVideos.length,
          recShorts.length,
          cols.video,
          cols.short,
          hasMore,
          3,
          shownBlocks,
        );
        layoutRef.current = { key, blocks };
        // Under the first rows of videos: it takes longer to find than they do,
        // and on top it would hold the page back.
        const shelf = collections && (
          <CollectionShelf
            key="collections"
            title={t("lib.collectionsTitle")}
            items={collections.items}
            loading={collections.loading}
            onOpen={onOpenCollection}
          />
        );
        for (const b of blocks) {
          if (b.kind === "videos") {
            sections.push(
              <VirtualGrid
                key={`rv-${b.start}`}
                className="grid"
                cols={cols.video}
                style={b.start > 0 ? { marginTop: 22 } : undefined}
                items={recVideos.slice(b.start, b.start + b.count)}
                render={(r) => (
                  <RemoteCard
                    key={r.webpage_url}
                    title={r.title}
                    subtitle={sourceLine(r.plugin_name, r.uploader)}
                    thumbnail={r.thumbnail}
                    duration={r.duration}
                    details={r}
                    resolving={resolvingUrl === r.webpage_url}
                    canDownload
                    onPlay={() => onPlayUrl(r.webpage_url, r.title)}
                    onDownload={() => onDownload(r.webpage_url, r.title)}
                    menu={menuFor(r)}
                  />
                )}
              />,
            );
          } else {
            sections.push(
              <div key={`rs-${b.start}`} style={{ marginTop: 22 }}>
                <h4 className="rec-sub-title" style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <ShortsIcon size={15} />
                  <span>{t("lib.treeShorts")}</span>
                </h4>
                <VirtualGrid
                  className="grid shorts-grid"
                  cols={cols.short}
                  estimateRowHeight={330}
                  items={recShorts.slice(b.start, b.start + b.count)}
                  render={(r, i) => (
                    <RemoteCard
                      key={r.webpage_url}
                      title={r.title}
                      subtitle={r.plugin_name}
                      thumbnail={r.thumbnail}
                      duration={r.duration}
                      details={r}
                      isShort
                      resolving={resolvingUrl === r.webpage_url}
                      canDownload
                      onPlay={() => onOpenShort(b.start + i)}
                      onDownload={() => onDownload(r.webpage_url, r.title)}
                      menu={menuFor(r)}
                    />
                  )}
                />
              </div>,
            );
          }
        }
        if (items.length > 0) sections.splice(blocks[0]?.kind === "videos" ? 1 : 0, 0, shelf);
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
    </section>
  ) : (
    <section className="remote-section">
      <div className="discover-empty-card">
        <SearchIcon size={28} />
        <h3>{t("lib.discoverTitle")}</h3>
        <p>
          {t("lib.discoverDesc")}
        </p>
        <button
          className="btn accent"
          onClick={onSearchNow}
        >
          <SearchIcon size={14} />
          <span>{t("lib.searchNow")}</span>
        </button>
      </div>
    </section>
  );
}
