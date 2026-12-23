import { useRef, useState } from "react";
import { newFeedSeed, pluginRecommendations } from "../api";
import type { RecBlock } from "../homeLayout";
import type { RemoteVideoItem } from "../types";

/** How far the feed moves on with each page (`RECS_PAGE_STEP` in the backend). */
const PAGE_STEP = 6;
/** Pages in a row without anything new after which the feed counts as ended. */
const MAX_EMPTY_PAGES = 3;

interface FeedOptions {
  enabled: boolean;
  /** The one source the feed is of; without it, of all of them. */
  source?: string | null;
  /** How many to ask for at a time. */
  perPage: number;
  kind: "all" | "short";
  /** Whether a page's new items make the page on screen longer. */
  grows: (fresh: RemoteVideoItem[]) => boolean;
  /** Runs with the feed's seed each time the feed starts again. */
  onRefresh?: (seed: number) => void;
  /** Runs when a new first page takes the place of what was there. */
  onReplaced?: () => void;
}

/** A feed of recommendations, page by page, each video once. */
function useFeed({ enabled, source = null, perPage, kind, grows, onRefresh, onReplaced }: FeedOptions) {
  const [items, setItems] = useState<RemoteVideoItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [hasMore, setHasMore] = useState(false);
  const offsetRef = useRef(0);
  const busyRef = useRef(false);
  const hasMoreRef = useRef(false);
  const urlsRef = useRef<Set<string>>(new Set());
  const emptyStreak = useRef(0);
  // Each feed keeps one seed while it grows; Refresh draws a new one, so it
  // really brings other videos instead of the same first page again.
  const seedRef = useRef(newFeedSeed());
  const genRef = useRef(0);
  // The source of the feed on screen: its next pages are of the same.
  const sourceRef = useRef(source);

  const setMore = (more: boolean) => {
    hasMoreRef.current = more;
    setHasMore(more);
  };
  const countEmptyPage = () => {
    emptyStreak.current += 1;
    if (emptyStreak.current >= MAX_EMPTY_PAGES) setMore(false);
  };

  const load = async (append = false, reseed = false) => {
    if (!enabled) {
      if (!append) {
        // An answer still on its way is for a feed turned off since.
        genRef.current += 1;
        busyRef.current = false;
        setLoading(false);
        setLoadingMore(false);
        setItems([]);
        urlsRef.current.clear();
        setMore(false);
      }
      return;
    }
    // A refresh always goes ahead; a load-more still running is then dropped.
    if (append && (busyRef.current || !hasMoreRef.current)) return;
    if (!append && busyRef.current && !reseed) return;
    const gen = ++genRef.current;
    busyRef.current = true;
    if (append) {
      setLoadingMore(true);
    } else {
      setLoading(true);
      if (reseed) seedRef.current = newFeedSeed();
      onRefresh?.(seedRef.current);
      sourceRef.current = source;
      offsetRef.current = 0;
      urlsRef.current.clear();
      setMore(false);
      emptyStreak.current = 0;
    }
    const offset = offsetRef.current;
    try {
      const list = await pluginRecommendations(perPage, kind, offset, seedRef.current, sourceRef.current);
      if (gen !== genRef.current) return;
      const fresh = list.filter((x) => !urlsRef.current.has(x.webpage_url));
      for (const item of fresh) urlsRef.current.add(item.webpage_url);
      offsetRef.current = offset + PAGE_STEP;
      if (append) {
        if (fresh.length > 0) setItems((prev) => [...prev, ...fresh]);
        if (grows(fresh)) emptyStreak.current = 0;
        else countEmptyPage();
      } else {
        onReplaced?.();
        setItems(list);
        setMore(list.length > 0);
      }
    } catch {
      if (gen === genRef.current && append) countEmptyPage();
    } finally {
      if (gen === genRef.current) {
        busyRef.current = false;
        setLoadingMore(false);
        setLoading(false);
      }
    }
  };

  /** Takes items off the feed, keeping them seen so they do not come back. */
  const drop = (gone: (r: RemoteVideoItem) => boolean) => setItems((prev) => prev.filter((r) => !gone(r)));

  return { items, loading, loadingMore, hasMore, busyRef, hasMoreRef, load, drop };
}

/** Home's recommended videos (Shorts among them), page by page.
 * `source`: the one to ask, or null for all; `perPage`: how many to ask for
 * at a time; `onRefresh` runs with the feed's
 * seed each time the feed starts again. */
export function useRecommendations(
  enabled: boolean,
  source: string | null,
  perPage: number,
  onRefresh: (seed: number) => void,
) {
  // The Home layout already on screen, which loading more only extends below.
  const recLayoutRef = useRef<{ key: string; blocks: RecBlock[] } | null>(null);
  const feed = useFeed({
    enabled,
    source,
    perPage,
    kind: "all",
    // Shorts only wait for videos to be placed between them (see planRecBlocks),
    // so a page that brings no new video does not make Home longer and the
    // bottom stays in view. Count it like an empty page so loading stops.
    grows: (fresh) => fresh.some((x) => x.media_kind !== "short"),
    onRefresh,
    onReplaced: () => {
      recLayoutRef.current = null;
    },
  });
  return {
    recs: feed.items,
    dropRecommendations: feed.drop,
    recsLoading: feed.loading,
    recsLoadingMore: feed.loadingMore,
    recsHasMore: feed.hasMore,
    recsBusyRef: feed.busyRef,
    recsHasMoreRef: feed.hasMoreRef,
    recLayoutRef,
    loadRecommendations: feed.load,
  };
}

/** The Shorts page's recommended Shorts, page by page. */
export function useShortRecommendations(enabled: boolean) {
  const feed = useFeed({ enabled, perPage: 15, kind: "short", grows: (fresh) => fresh.length > 0 });
  return {
    shortRecs: feed.items,
    dropShortRecommendations: feed.drop,
    shortRecsLoading: feed.loading,
    shortRecsLoadingMore: feed.loadingMore,
    shortRecsHasMore: feed.hasMore,
    shortRecsBusyRef: feed.busyRef,
    shortRecsHasMoreRef: feed.hasMoreRef,
    loadShortRecommendations: feed.load,
  };
}
