import { useRef, useState } from "react";
import { pluginCollection, pluginSearchCollections } from "../api";
import type { CollectionView } from "../components/CollectionPage";
import type { CollectionKind, RemoteVideoItem } from "../types";

type StackEntry = CollectionView & {
  nextOffset: number;
  /** The last page brought nothing to show: the next is only asked for by hand. */
  dry?: boolean;
};

const COLLECTION_PAGE = 24;

/** Home's shelf as it last was: shown at once when the app opens, while the
 * new one is found, which takes several seconds. */
const HOME_SHELF_KEY = "annntube_home_shelf";

function lastHomeShelf(): RemoteVideoItem[] {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(HOME_SHELF_KEY) ?? "[]");
    return Array.isArray(kept) ? (kept as RemoteVideoItem[]).filter((i) => typeof i?.webpage_url === "string") : [];
  } catch {
    return [];
  }
}

function keepHomeShelf(items: RemoteVideoItem[]) {
  try {
    if (items.length > 0) localStorage.setItem(HOME_SHELF_KEY, JSON.stringify(items));
    else localStorage.removeItem(HOME_SHELF_KEY);
  } catch {
    // Storage is full or off: the next start then waits for the shelf.
  }
}

/** Channels, playlists and series: the ones opened, one inside another, and
 * the shelves of them on Home and in search results. */
export function useCollections(hasCollectionSearch: boolean) {
  // Opened collections, outermost first (a series, then one of its seasons).
  const [collStack, showCollStack] = useState<StackEntry[]>([]);
  // The same, readable at once after a change (the state only is once rendered).
  const stackRef = useRef<StackEntry[]>([]);
  const setCollStack = (change: StackEntry[] | ((stack: StackEntry[]) => StackEntry[])) => {
    stackRef.current = typeof change === "function" ? change(stackRef.current) : change;
    showCollStack(stackRef.current);
  };
  const collection = collStack.length > 0 ? collStack[collStack.length - 1] : null;
  const collectionReqRef = useRef(0);
  // Channels, playlists and series on Home, from the feed's topics.
  const [collRecs, setCollRecs] = useState<{ items: RemoteVideoItem[]; loading: boolean }>(() => ({
    items: lastHomeShelf(),
    loading: false,
  }));
  const collRecsReqRef = useRef(0);
  // ...and for the current search.
  const [searchColls, setSearchColls] = useState<{ q: string; items: RemoteVideoItem[]; loading: boolean }>({
    q: "",
    items: [],
    loading: false,
  });
  const searchCollsReqRef = useRef(0);

  /** Channels, playlists and series for Home (query null: the feed's topics) or a
   * search, from one source or from all of them. */
  const loadCollectionShelf = async (query: string | null, seed = 0, source: string | null = null) => {
    // Home's shelf and the search's are asked apart; each drops its own stale answers.
    const counter = query === null ? collRecsReqRef : searchCollsReqRef;
    const req = ++counter.current;
    if (!hasCollectionSearch) {
      if (query === null) setCollRecs({ items: [], loading: false });
      else setSearchColls({ q: query, items: [], loading: false });
      return;
    }
    if (query === null) setCollRecs((c) => ({ ...c, loading: true }));
    else setSearchColls({ q: query, items: [], loading: true });
    const items = await pluginSearchCollections(query, 12, 0, seed, source).catch(() => [] as RemoteVideoItem[]);
    if (req !== counter.current) return;
    if (query !== null) {
      setSearchColls({ q: query, items, loading: false });
    } else if (items.length > 0) {
      setCollRecs({ items, loading: false });
      keepHomeShelf(items);
    } else {
      // Nothing found, perhaps for no network: what is there stays.
      setCollRecs((c) => ({ ...c, loading: false }));
    }
  };

  /** Empties Home's shelf, made for sources or an account no longer there. */
  const forgetHomeShelf = () => {
    collRecsReqRef.current += 1;
    setCollRecs({ items: [], loading: false });
    keepHomeShelf([]);
  };

  /** Loads a page of a collection: a new one on its own ("replace"), one
   * opened from inside the current one ("push"), or more of the current one.
   * Gives the page's entries (none when it failed or was overtaken). */
  const loadCollection = async (
    url: string,
    kind: CollectionKind | null,
    mode: "replace" | "push" | "append",
    title = "",
  ): Promise<RemoteVideoItem[]> => {
    const req = ++collectionReqRef.current;
    const blank = {
      url,
      kind: kind ?? "playlist",
      title,
      pluginName: "",
      items: [],
      hasMore: false,
      loading: true,
      nextOffset: 0,
    };
    // A level left while loading keeps what it had, and may load more later.
    const settle = (v: StackEntry) => (v.loading ? { ...v, loading: false, hasMore: true } : v);
    const offset = mode === "append" ? (stackRef.current[stackRef.current.length - 1]?.nextOffset ?? 0) : 0;
    setCollStack((stack) => {
      if (mode === "append" && stack.length > 0) {
        const top = stack[stack.length - 1];
        return [...stack.slice(0, -1), { ...top, loading: true, error: undefined }];
      }
      return mode === "push" ? [...stack.map(settle), blank] : [blank];
    });
    const updateTop = (f: (v: StackEntry) => StackEntry) =>
      setCollStack((stack) =>
        stack.length > 0 && stack[stack.length - 1].url === url ? [...stack.slice(0, -1), f(stack[stack.length - 1])] : stack,
      );
    try {
      const c = await pluginCollection(url, kind, COLLECTION_PAGE, offset);
      if (req !== collectionReqRef.current) return [];
      updateTop((prev) => {
        const base = mode === "append" ? prev.items : [];
        const seen = new Set(base.map((i) => i.webpage_url));
        const fresh = c.items.filter((i) => !seen.has(i.webpage_url));
        return {
          ...prev,
          kind: c.kind,
          title: c.title || prev.title,
          channelUrl: c.channel_url ?? prev.channelUrl,
          pluginName: c.plugin_name,
          description: c.description ?? prev.description,
          thumbnail: c.thumbnail ?? prev.thumbnail,
          itemCount: c.item_count ?? prev.itemCount,
          items: [...base, ...fresh],
          // A page repeating the last one is a source that has no pages.
          hasMore: c.has_more && (fresh.length > 0 || c.items.length === 0),
          loading: false,
          nextOffset: offset + COLLECTION_PAGE,
          dry: fresh.length === 0,
        };
      });
      return c.items;
    } catch (e) {
      if (req !== collectionReqRef.current) return [];
      // Kept open to another try with the same button.
      updateTop((prev) => ({ ...prev, loading: false, hasMore: true, error: String(e) }));
      return [];
    }
  };

  /** Leaves the collection on top, back to the one it was opened from. */
  const closeCollection = () => {
    collectionReqRef.current += 1;
    setCollStack((stack) => stack.slice(0, -1));
  };

  return {
    collStack,
    setCollStack,
    collection,
    collRecs,
    searchColls,
    loadCollectionShelf,
    forgetHomeShelf,
    loadCollection,
    closeCollection,
  };
}
