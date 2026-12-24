import { useRef, useState } from "react";
import { pluginSearch } from "../api";
import type { RemoteVideoItem } from "../types";

/** Searching the sources turned on, or only one of them, page by page.
 * `onSearch` runs when a new search starts. */
export function useRemoteSearch(enabled: boolean, onSearch: (q: string, source: string | null) => void) {
  const searchReqRef = useRef(0);
  const [remoteResults, setRemoteResults] = useState<RemoteVideoItem[]>([]);
  const [remoteSearching, setRemoteSearching] = useState(false);
  const [remoteLoadingMore, setRemoteLoadingMore] = useState(false);
  const [remoteHasMore, setRemoteHasMore] = useState(false);
  const [remoteError, setRemoteError] = useState("");
  // The search was answered, so having no results means nothing was found.
  const [remoteAnswered, setRemoteAnswered] = useState(false);
  const remoteQueryRef = useRef("");
  // The one source asked, or null for all of them.
  const remoteSourceRef = useRef<string | null>(null);
  const remoteOffsetRef = useRef(0);
  const remoteBusyRef = useRef(false);
  const remoteHasMoreRef = useRef(false);
  const remoteUrlsRef = useRef<Set<string>>(new Set());
  const remoteEmptyStreak = useRef(0);

  const searchOnline = async (q: string, source: string | null) => {
    const reqId = ++searchReqRef.current;
    remoteQueryRef.current = q;
    remoteSourceRef.current = source;
    remoteBusyRef.current = true;
    remoteOffsetRef.current = 0;
    remoteUrlsRef.current.clear();
    remoteHasMoreRef.current = false;
    remoteEmptyStreak.current = 0;
    setRemoteSearching(true);
    setRemoteLoadingMore(false);
    setRemoteHasMore(false);
    setRemoteError("");
    setRemoteAnswered(false);
    onSearch(q, source);
    try {
      const res = await pluginSearch(q, 16, 0, source);
      if (reqId !== searchReqRef.current) return;
      remoteUrlsRef.current = new Set(res.map((x) => x.webpage_url));
      setRemoteResults(res);
      setRemoteAnswered(true);
      remoteOffsetRef.current = 16;
      const more = res.length >= 4;
      remoteHasMoreRef.current = more;
      setRemoteHasMore(more);
    } catch (e) {
      if (reqId !== searchReqRef.current) return;
      setRemoteError(String(e));
      setRemoteResults([]);
    } finally {
      if (reqId === searchReqRef.current) {
        remoteBusyRef.current = false;
        setRemoteSearching(false);
      }
    }
  };

  const loadMoreRemoteSearch = async () => {
    const q = remoteQueryRef.current.trim();
    if (!q || !enabled || remoteBusyRef.current || !remoteHasMoreRef.current) return;
    if (remoteOffsetRef.current >= 400) {
      remoteHasMoreRef.current = false;
      setRemoteHasMore(false);
      return;
    }
    const reqId = searchReqRef.current;
    const nextOff = remoteOffsetRef.current;
    remoteBusyRef.current = true;
    setRemoteLoadingMore(true);
    try {
      const more = await pluginSearch(q, 12, nextOff, remoteSourceRef.current);
      if (reqId !== searchReqRef.current) return;
      const fresh = more.filter((x) => !remoteUrlsRef.current.has(x.webpage_url));
      for (const item of fresh) remoteUrlsRef.current.add(item.webpage_url);
      if (fresh.length > 0) {
        setRemoteResults((prev) => [...prev, ...fresh]);
        remoteEmptyStreak.current = 0;
      } else {
        remoteEmptyStreak.current += 1;
        if (remoteEmptyStreak.current >= 2 || more.length === 0) {
          remoteHasMoreRef.current = false;
          setRemoteHasMore(false);
        }
      }
      remoteOffsetRef.current = nextOff + 12;
    } catch {
      if (reqId !== searchReqRef.current) return;
      remoteEmptyStreak.current += 1;
      if (remoteEmptyStreak.current >= 2) {
        remoteHasMoreRef.current = false;
        setRemoteHasMore(false);
      }
    } finally {
      if (reqId === searchReqRef.current) {
        remoteBusyRef.current = false;
        setRemoteLoadingMore(false);
      }
    }
  };

  /** Goes on with the search for another source. What all of them gave is
   * enough when it has some of that source's; anything else is asked again. */
  const searchSource = (source: string | null) => {
    const q = remoteQueryRef.current;
    if (!q || remoteSourceRef.current === source) return;
    const given = remoteSourceRef.current === null && !remoteSearching && remoteResults.some((r) => r.plugin_id === source);
    if (!given) void searchOnline(q, source);
  };

  /** Drops the results, and the answer of a search still running. */
  const clearRemoteSearch = () => {
    searchReqRef.current += 1;
    remoteQueryRef.current = "";
    remoteSourceRef.current = null;
    remoteOffsetRef.current = 0;
    remoteBusyRef.current = false;
    remoteHasMoreRef.current = false;
    remoteUrlsRef.current.clear();
    setRemoteResults([]);
    setRemoteHasMore(false);
    setRemoteSearching(false);
    setRemoteLoadingMore(false);
    setRemoteError("");
    setRemoteAnswered(false);
  };

  return {
    remoteResults,
    remoteSearching,
    remoteLoadingMore,
    remoteHasMore,
    remoteError,
    remoteAnswered,
    remoteQueryRef,
    remoteBusyRef,
    remoteHasMoreRef,
    searchOnline,
    searchSource,
    loadMoreRemoteSearch,
    clearRemoteSearch,
  };
}
