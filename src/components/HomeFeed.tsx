import type { RefObject } from "react";
import { planRecBlocks, type RecBlock } from "../homeLayout";
import { useI18n } from "../i18n";
import type { RemoteVideoItem } from "../types";
import { CollectionShelf } from "./CollectionCard";
import { RefreshIcon, SearchIcon } from "./Icons";
import { LoadingMore } from "./LoadingMore";
import { MixedFeed } from "./MixedFeed";
import { OnlineCard } from "./OnlineCard";
import type { CardMenuItem } from "./RemoteCard";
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
            title={t("lib.collectionsTitle")}
            items={collections.items}
            loading={collections.loading}
            onOpen={onOpenCollection}
          />
        );
        return (
          <MixedFeed
            blocks={blocks}
            videos={recVideos}
            shorts={recShorts}
            cols={cols}
            shelf={items.length > 0 && shelf}
            renderVideo={(r) => (
              <OnlineCard
                key={r.webpage_url}
                item={r}
                resolvingUrl={resolvingUrl}
                onPlay={() => onPlayUrl(r.webpage_url, r.title)}
                menuFor={menuFor}
              />
            )}
            renderShort={(r, i) => (
              <OnlineCard
                key={r.webpage_url}
                item={r}
                subtitle={r.plugin_name}
                resolvingUrl={resolvingUrl}
                onPlay={() => onOpenShort(i)}
                menuFor={menuFor}
              />
            )}
          />
        );
      })()}
      {loadingMore && <LoadingMore />}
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
