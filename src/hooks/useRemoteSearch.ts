import { useRef, useState } from "react";
import { pluginSearch } from "../api";
import type { RemoteVideoItem } from "../types";

/** Searching the sources turned on, page by page. `onSearch` runs when a new
 * search starts. */
export function useRemoteSearch(enabled: boolean, onSearch: (q: string) => void) {
  const searchReqRef = useRef(0);
  const [remoteResults, setRemoteResults] = useState<RemoteVideoItem[]>([]);
  const [remoteSearching, setRemoteSearching] = useState(false);
  const [remoteLoadingMore, setRemoteLoadingMore] = useState(false);
  const [remoteHasMore, setRemoteHasMore] = useState(false);
  const [remoteError, setRemoteError] = useState("");
  // The search was answered, so having no results means nothing was found.
  const [remoteAnswered, setRemoteAnswered] = useState(false);
  const remoteQueryRef = useRef("");
  const remoteOffsetRef = useRef(0);
  const remoteBusyRef = useRef(false);
  const remoteHasMoreRef = useRef(false);
  const remoteUrlsRef = useRef<Set<string>>(new Set());
  const remoteEmptyStreak = useRef(0);

  const searchOnline = async (q: string) => {
    const reqId = ++searchReqRef.current;
    remoteQueryRef.current = q;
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
    onSearch(q);
    try {
      const res = await pluginSearch(q, 16, 0);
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
      const more = await pluginSearch(q, 12, nextOff);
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

  /** Drops the results, and the answer of a search still running. */
  const clearRemoteSearch = () => {
    searchReqRef.current += 1;
    remoteQueryRef.current = "";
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
    loadMoreRemoteSearch,
    clearRemoteSearch,
  };
}
