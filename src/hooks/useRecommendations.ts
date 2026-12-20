import { useRef, useState } from "react";
import { newFeedSeed, pluginRecommendations } from "../api";
import type { RecBlock } from "../homeLayout";
import type { RemoteVideoItem } from "../types";

/** Home's recommended videos (Shorts among them), page by page.
 * `perPage`: how many to ask for at a time; `onRefresh` runs with the feed's
 * seed each time the feed starts again. */
export function useRecommendations(enabled: boolean, perPage: number, onRefresh: (seed: number) => void) {
  const [recs, setRecs] = useState<RemoteVideoItem[]>([]);
  const [recsLoading, setRecsLoading] = useState(false);
  const [recsLoadingMore, setRecsLoadingMore] = useState(false);
  const [recsHasMore, setRecsHasMore] = useState(false);
  const recsOffsetRef = useRef(0);
  const recsBusyRef = useRef(false);
  const recsHasMoreRef = useRef(false);
  const recsUrlsRef = useRef<Set<string>>(new Set());
  const recsEmptyStreak = useRef(0);
  // Each feed keeps one seed while it grows; Refresh draws a new one, so it
  // really brings other videos instead of the same first page again.
  const recsSeedRef = useRef(newFeedSeed());
  const recsGenRef = useRef(0);
  // The Home layout already on screen, which loading more only extends below.
  const recLayoutRef = useRef<{ key: string; blocks: RecBlock[] } | null>(null);

  const loadRecommendations = async (append = false, reseed = false) => {
    if (!enabled) {
      if (!append) {
        setRecs([]);
        recsUrlsRef.current.clear();
        recsHasMoreRef.current = false;
        setRecsHasMore(false);
      }
      return;
    }
    // A refresh always goes ahead; a load-more still running is then dropped.
    if (append && (recsBusyRef.current || !recsHasMoreRef.current)) return;
    if (!append && recsBusyRef.current && !reseed) return;
    const gen = ++recsGenRef.current;
    recsBusyRef.current = true;
    if (append) {
      setRecsLoadingMore(true);
    } else {
      setRecsLoading(true);
      if (reseed) recsSeedRef.current = newFeedSeed();
      onRefresh(recsSeedRef.current);
      recsOffsetRef.current = 0;
      recsUrlsRef.current.clear();
      recsHasMoreRef.current = false;
      setRecsHasMore(false);
      recsEmptyStreak.current = 0;
    }
    try {
      const nextOff = append ? recsOffsetRef.current : 0;
      const list = await pluginRecommendations(perPage, "all", nextOff, recsSeedRef.current);
      if (gen !== recsGenRef.current) return;
      if (append) {
        const fresh = list.filter((x) => !recsUrlsRef.current.has(x.webpage_url));
        for (const item of fresh) recsUrlsRef.current.add(item.webpage_url);
        if (fresh.length > 0) setRecs((prev) => [...prev, ...fresh]);
        // Shorts only wait for videos to be placed between them (see planRecBlocks),
        // so a page that brings no new video does not make Home longer and the
        // bottom stays in view. Count it like an empty page so loading stops.
        if (fresh.some((x) => x.media_kind !== "short")) {
          recsEmptyStreak.current = 0;
        } else {
          recsEmptyStreak.current += 1;
          if (recsEmptyStreak.current >= 3) {
            recsHasMoreRef.current = false;
            setRecsHasMore(false);
          }
        }
        recsOffsetRef.current = nextOff + 6;
      } else {
        recsUrlsRef.current = new Set(list.map((x) => x.webpage_url));
        recLayoutRef.current = null;
        setRecs(list);
        recsOffsetRef.current = 6;
        const more = list.length > 0;
        recsHasMoreRef.current = more;
        setRecsHasMore(more);
      }
    } catch {
      if (gen !== recsGenRef.current) return;
      if (append) {
        recsEmptyStreak.current += 1;
        if (recsEmptyStreak.current >= 3) {
          recsHasMoreRef.current = false;
          setRecsHasMore(false);
        }
      }
    } finally {
      if (gen === recsGenRef.current) {
        recsBusyRef.current = false;
        setRecsLoadingMore(false);
        setRecsLoading(false);
      }
    }
  };

  /** Takes recommendations off the feed, keeping them seen so they do not come back. */
  const dropRecommendations = (drop: (r: RemoteVideoItem) => boolean) =>
    setRecs((prev) => prev.filter((r) => !drop(r)));

  return {
    recs,
    dropRecommendations,
    recsLoading,
    recsLoadingMore,
    recsHasMore,
    recsBusyRef,
    recsHasMoreRef,
    recLayoutRef,
    loadRecommendations,
  };
}

/** The Shorts page's recommended Shorts, page by page. */
export function useShortRecommendations(enabled: boolean) {
  const [shortRecs, setShortRecs] = useState<RemoteVideoItem[]>([]);
  const [shortRecsLoading, setShortRecsLoading] = useState(false);
  const [shortRecsLoadingMore, setShortRecsLoadingMore] = useState(false);
  const [shortRecsHasMore, setShortRecsHasMore] = useState(false);
  const shortRecsOffsetRef = useRef(0);
  const shortRecsBusyRef = useRef(false);
  const shortRecsHasMoreRef = useRef(false);
  const shortRecsUrlsRef = useRef<Set<string>>(new Set());
  const shortRecsEmptyStreak = useRef(0);
  const shortRecsGenRef = useRef(0);
  const shortRecsSeedRef = useRef(newFeedSeed());

  const loadShortRecommendations = async (append = false, reseed = false) => {
    if (!enabled) {
      if (!append) {
        setShortRecs([]);
        shortRecsUrlsRef.current.clear();
        shortRecsHasMoreRef.current = false;
        setShortRecsHasMore(false);
      }
      return;
    }
    // A refresh always goes ahead; a load-more still running is then dropped.
    if (append && (shortRecsBusyRef.current || !shortRecsHasMoreRef.current)) return;
    if (!append && shortRecsBusyRef.current && !reseed) return;
    const gen = ++shortRecsGenRef.current;
    shortRecsBusyRef.current = true;
    if (append) {
      setShortRecsLoadingMore(true);
    } else {
      setShortRecsLoading(true);
      if (reseed) shortRecsSeedRef.current = newFeedSeed();
      shortRecsOffsetRef.current = 0;
      shortRecsUrlsRef.current.clear();
      shortRecsHasMoreRef.current = false;
      setShortRecsHasMore(false);
      shortRecsEmptyStreak.current = 0;
    }
    try {
      const nextOff = append ? shortRecsOffsetRef.current : 0;
      const list = await pluginRecommendations(15, "short", nextOff, shortRecsSeedRef.current);
      if (gen !== shortRecsGenRef.current) return;
      if (append) {
        const fresh = list.filter((x) => !shortRecsUrlsRef.current.has(x.webpage_url));
        for (const item of fresh) shortRecsUrlsRef.current.add(item.webpage_url);
        if (fresh.length > 0) {
          setShortRecs((prev) => [...prev, ...fresh]);
          shortRecsEmptyStreak.current = 0;
        } else {
          shortRecsEmptyStreak.current += 1;
          if (shortRecsEmptyStreak.current >= 3) {
            shortRecsHasMoreRef.current = false;
            setShortRecsHasMore(false);
          }
        }
        shortRecsOffsetRef.current = nextOff + 6;
      } else {
        shortRecsUrlsRef.current = new Set(list.map((x) => x.webpage_url));
        setShortRecs(list);
        shortRecsOffsetRef.current = 6;
        const more = list.length > 0;
        shortRecsHasMoreRef.current = more;
        setShortRecsHasMore(more);
      }
    } catch {
      if (gen !== shortRecsGenRef.current) return;
      if (append) {
        shortRecsEmptyStreak.current += 1;
        if (shortRecsEmptyStreak.current >= 3) {
          shortRecsHasMoreRef.current = false;
          setShortRecsHasMore(false);
        }
      }
    } finally {
      if (gen === shortRecsGenRef.current) {
        shortRecsBusyRef.current = false;
        setShortRecsLoadingMore(false);
        setShortRecsLoading(false);
      }
    }
  };

  /** Takes Shorts off the feed, keeping them seen so they do not come back. */
  const dropShortRecommendations = (drop: (r: RemoteVideoItem) => boolean) =>
    setShortRecs((prev) => prev.filter((r) => !drop(r)));

  return {
    shortRecs,
    dropShortRecommendations,
    shortRecsLoading,
    shortRecsLoadingMore,
    shortRecsHasMore,
    shortRecsBusyRef,
    shortRecsHasMoreRef,
    loadShortRecommendations,
  };
}
