import { useI18n } from "../i18n";
import type { RemoteVideoItem, VideoItem } from "../types";
import { PuzzleIcon, RefreshIcon, SearchIcon } from "./Icons";
import { Card } from "./LibraryCard";
import { RemoteCard, type CardMenuItem } from "./RemoteCard";
import { VirtualGrid } from "./VirtualGrid";

/** The Shorts page: the library's short clips, then recommended Shorts. */
export function ShortsPage({
  localShorts,
  hasSources,
  recs,
  loading,
  loadingMore,
  hasMore,
  cols,
  resolvingUrl,
  onRefresh,
  onOpenShort,
  onMenu,
  onDownload,
  onOpenExtensions,
  onSearchNow,
  menuFor,
}: {
  localShorts: VideoItem[];
  /** Whether a source that can search is on. */
  hasSources: boolean;
  recs: RemoteVideoItem[];
  loading: boolean;
  loadingMore: boolean;
  hasMore: boolean;
  cols: { video: number; short: number };
  resolvingUrl: string;
  onRefresh: () => void;
  /** Opens the Shorts player at this one of the clips, then the recommended ones. */
  onOpenShort: (index: number) => void;
  onMenu: (x: number, y: number, item: VideoItem) => void;
  onDownload: (url: string, title: string) => void;
  onOpenExtensions: () => void;
  onSearchNow: () => void;
  /** The menu of a recommended Short (Not interested). */
  menuFor: (r: RemoteVideoItem) => CardMenuItem[];
}) {
  const { t } = useI18n();
  return (
    <div className="shorts-page">
      {(localShorts.length > 0 || !hasSources) && (
        <>
          <div className="library-toolbar">
            <h3 className="section-title">{t("lib.shortsLocal")}</h3>
          </div>
          {localShorts.length === 0 ? (
            <div className="empty">
              <p>{t("lib.shortsEmptyLocal")}</p>
              <button className="btn accent" style={{ marginTop: 10 }} onClick={onOpenExtensions}>
                <PuzzleIcon size={14} />
                <span>{t("lib.openMarketplace")}</span>
              </button>
            </div>
          ) : (
            <VirtualGrid
              className="grid shorts-grid"
              cols={cols.short}
              estimateRowHeight={330}
              items={localShorts}
              render={(v, idx) => (
                <Card
                  key={v.path}
                  item={v}
                  onPlay={() => onOpenShort(idx)}
                  onMenu={(x, y) => onMenu(x, y, v)}
                />
              )}
            />
          )}
        </>
      )}
      {hasSources && (
        <section
          className="remote-section"
          style={localShorts.length === 0 ? { marginTop: 0, paddingTop: 0, borderTop: "none" } : undefined}
        >
          <div className="library-toolbar">
            <h3 className="section-title">{t("lib.shortsRecs")}</h3>
            <button
              className="ghost-btn"
              disabled={loading}
              onClick={onRefresh}
            >
              <RefreshIcon size={14} className={loading ? "spin" : ""} />
              <span>{loading ? "..." : t("lib.shortsRefresh")}</span>
            </button>
          </div>
          {loading && <div className="empty">...</div>}
          {!loading && recs.length === 0 && (
            <div className="discover-empty-card">
              <SearchIcon size={24} />
              <h3>{t("lib.shortsEmptyTitle")}</h3>
              <p>{t("lib.shortsEmptyDesc")}</p>
              <button
                className="btn accent"
                onClick={onSearchNow}
              >
                <SearchIcon size={14} />
                <span>{t("lib.searchNow")}</span>
              </button>
            </div>
          )}
          {!loading && recs.length > 0 && (() => {
            const visibleShortRecs =
              hasMore && recs.length >= cols.short
                ? recs.slice(0, Math.floor(recs.length / cols.short) * cols.short)
                : recs;
            return (
              <>
                <VirtualGrid
                  className="grid shorts-grid"
                  cols={cols.short}
                  estimateRowHeight={330}
                  items={visibleShortRecs}
                  render={(r, idx) => (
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
                      onPlay={() => onOpenShort(localShorts.length + idx)}
                      onDownload={() => onDownload(r.webpage_url, r.title)}
                      menu={menuFor(r)}
                    />
                  )}
                />
                {loadingMore && (
                  <div className="load-more-wrap" style={{ marginTop: 20 }}>
                    <span className="muted" style={{ display: "inline-flex", alignItems: "center", gap: 8, fontSize: 13 }}>
                      <RefreshIcon size={14} className="spin" />
                      <span>...</span>
                    </span>
                  </div>
                )}
              </>
            );
          })()}
        </section>
      )}
    </div>
  );
}
