import type { ReactNode, RefObject } from "react";
import { planRecBlocks, type RecBlock } from "../homeLayout";
import { useI18n } from "../i18n";
import type { RemoteVideoItem } from "../types";
import { CollectionShelf } from "./CollectionCard";
import { RefreshIcon, SearchIcon, ShortsIcon } from "./Icons";
import { RemoteCard, type CardMenuItem } from "./RemoteCard";
import { VirtualGrid } from "./VirtualGrid";
import { CardSkeletons } from "./CardSkeletons";

/** Home's recommendations: channels and playlists, then videos with rows of
 * Shorts between them; or a card that invites a first search. */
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
      {collections && (
        <CollectionShelf
          title={t("lib.collectionsTitle")}
          items={collections.items}
          loading={collections.loading}
          onOpen={onOpenCollection}
        />
      )}
      {loading && items.length === 0 && <CardSkeletons cols={cols.video} />}
      {(() => {
        const visibleRecs = items;
        const recVideos = visibleRecs.filter((r) => r.media_kind !== "short");
        const recShorts = visibleRecs.filter((r) => r.media_kind === "short");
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
        for (const b of blocks) {
          if (b.kind === "videos") {
            const vSlice = recVideos.slice(b.start, b.start + b.count);
          sections.push(
            <VirtualGrid
              key={`rv-${b.start}`}
              className="grid"
              cols={cols.video}
              style={b.start > 0 ? { marginTop: 22 } : undefined}
              items={vSlice}
              render={(r) => (
                <RemoteCard
                  key={r.webpage_url}
                  title={r.title}
                  subtitle={r.uploader ? `${r.plugin_name} · ${r.uploader}` : r.plugin_name}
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
            const sSlice = recShorts.slice(b.start, b.start + b.count);
          const baseIdx = b.start;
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
                items={sSlice}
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
                    onPlay={() =>
                      onOpenShort(baseIdx + i)
                    }
                    onDownload={() => onDownload(r.webpage_url, r.title)}
                    menu={menuFor(r)}
                  />
                )}
              />
            </div>,
          );
          }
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
