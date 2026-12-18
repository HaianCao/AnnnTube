import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
// Use the plugin's `confirm` and await it: inside Tauri `window.confirm` is replaced
// by one that returns a Promise, which is always truthy, so `if (!confirm(...))`
// never stopped anything.
import { confirm as askConfirm, open } from "@tauri-apps/plugin-dialog";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import Player from "./components/Player";
import QueuePanel from "./components/QueuePanel";
import SettingsPanel from "./components/SettingsPanel";
import { ExtensionsPanel } from "./components/ExtensionsPanel";
import { ProgressDock } from "./components/ProgressDock";
import { UpdateModal } from "./components/UpdateModal";
import { VirtualGrid } from "./components/VirtualGrid";
import { useAppUpdate } from "./updates";
import { ShortsPlayer } from "./components/ShortsPlayer";
import { CollectionPage, type CollectionView } from "./components/CollectionPage";
import { CollectionShelf } from "./components/CollectionCard";
import { ImportModal } from "./components/ImportModal";
import { RemoteCard } from "./components/RemoteCard";
import { StatsLine, ThumbBadges, VerifiedMark } from "./components/MediaBadges";
import { planRecBlocks, type RecBlock } from "./homeLayout";
import { cardThumbnail, detailsForStorage, pickDetails, setCardThumbnailRules, storedDetails } from "./mediaFormat";
import { applyTheme, loadTheme, restoreCustomThemeVars, type ThemeId } from "./theme";
import { isErrorCode, LANG_KEY, useI18n, type Lang } from "./i18n";
import { useCapabilities } from "./capabilities";
import {
  BrandLogo,
  CheckIcon,
  ClockPlayIcon,
  CloseIcon,
  CompressIcon,
  DownloadIcon,
  FilmIcon,
  FolderIcon,
  GridIcon,
  HistoryIcon,
  HomeIcon,
  MenuIcon,
  PlaySolidIcon,
  PlusIcon,
  PuzzleIcon,
  RefreshIcon,
  RotateCcwIcon,
  SearchIcon,
  SettingsIcon,
  ShortsIcon,
  TrashIcon,
  UploadCloudIcon,
  WinCloseIcon,
  WinMaxIcon,
  WinMinIcon,
  WinRestoreIcon,
} from "./components/Icons";
import {
  checkFfmpeg,
  clearHistory,
  clearProgress,
  deleteVideo,
  fmtDate,
  fmtDuration,
  fmtSize,
  getAppPaths,
  getSetting,
  listHistory,
  autoUpdateExtensions,
  listPlugins,
  listRemoteMedia,
  markWatched,
  pluginDownload,
  pluginRecommendations,
  pluginCollection,
  pluginLinkKind,
  pluginSearchCollections,
  pluginRelated,
  newFeedSeed,
  pluginResolve,
  pluginSearch,
  remoteProxyUrl,
  resetDatabase,
  revealInFolder,
  scanVideos,
  setSetting,
  thumbUrl,
  upsertMediaMeta,
} from "./api";
import {
  balancedSearchTree,
  fromLocalVideo,
  fromRemoteSearch,
  isShortLength,
  setSourceNames,
  sourceLabel,
  suggestQueries,
  type MediaKind,
  type UnifiedMediaItem,
} from "./media/adapter";
import type {
  CollectionKind,
  DownloadEvent,
  HistoryEntry,
  PluginInfo,
  RemoteMediaMeta,
  RemoteVideoItem,
  VideoItem,
} from "./types";
import { CardTitle } from "./components/CardTitle";
import { PagedRow } from "./components/PagedRow";

type View = "home" | "shorts" | "continue" | "all" | "history" | "queue" | "extensions" | "settings";
type SortBy = "recent" | "name" | "duration";
type FilterBy = "all" | "unwatched" | "compressed";

function Thumb({ item }: { item: VideoItem }) {
  const thumb = item.thumbnail;
  const isRemote = !!thumb && (thumb.startsWith("http://") || thumb.startsWith("https://"));
  // Worked out on every render, so it follows the extensions' rules once they load.
  const remoteUrl = isRemote ? cardThumbnail(thumb) ?? "" : "";
  const [localUrl, setLocalUrl] = useState<string>("");
  useEffect(() => {
    let alive = true;
    setLocalUrl("");
    if (thumb && !isRemote) {
      void thumbUrl(thumb).then((u) => {
        if (alive) setLocalUrl(u);
      });
    }
    return () => {
      alive = false;
    };
  }, [thumb, isRemote]);
  const url = isRemote ? remoteUrl : localUrl;
  if (!url) {
    return (
      <div className="thumb-placeholder">
        <FilmIcon size={34} />
      </div>
    );
  }
  // No Referer: image CDNs such as Bilibili's refuse requests from other sites.
  return <img className="thumb-img" src={url} alt="" loading="lazy" referrerPolicy="no-referrer" />;
}

export default function App() {
  const { setLang, t } = useI18n();
  const update = useAppUpdate();
  const [updateOpen, setUpdateOpen] = useState(false);
  const caps = useCapabilities();
  useEffect(() => {
    if (localStorage.getItem(LANG_KEY)) return;
    getSetting(LANG_KEY).then((v) => {
      if (v === "vi" || v === "en") setLang(v as Lang);
    }).catch(() => {});
  }, [setLang]);
  const [root, setRoot] = useState<string>("");
  const [videos, setVideos] = useState<VideoItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string>("");
  const [query, setQuery] = useState("");
  const [view, setView] = useState<View>("home");
  const [sidebarOpen, setSidebarOpen] = useState(() =>
    typeof window !== "undefined" ? window.innerWidth > 720 : true,
  );
  const [theme, setTheme] = useState<ThemeId>(loadTheme);
  const [maximized, setMaximized] = useState(false);
  const [sortBy, setSortBy] = useState<SortBy>("recent");
  const [filterBy, setFilterBy] = useState<FilterBy>("all");
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number; item: VideoItem } | null>(null);
  const [playing, setPlaying] = useState<VideoItem | null>(null);
  const [shortsFeed, setShortsFeed] = useState<{
    mode: "feed" | "search" | "recs" | "single";
    custom?: UnifiedMediaItem[];
    index: number;
    preloaded?: { key: string; src: string; audioSrc?: string };
  } | null>(null);
  // A required update blocks the app: stop whatever plays behind it.
  const updateRequired = !!update?.required;
  useEffect(() => {
    if (updateRequired) {
      setPlaying(null);
      setShortsFeed(null);
    }
  }, [updateRequired]);
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [remoteMedia, setRemoteMedia] = useState<RemoteMediaMeta[]>([]);
  const [draggingOver, setDraggingOver] = useState(false);
  const [toast, setToast] = useState("");
  const [ffmpegMissing, setFfmpegMissing] = useState(false);
  const [visibleLimit, setVisibleLimit] = useState(60);
  const toastTimer = useRef<number | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const mainRef = useRef<HTMLElement>(null);
  const searchReqRef = useRef(0);
  const resolveReqRef = useRef(0);
  const [refreshKey, setRefreshKey] = useState(0);
  const [plugins, setPlugins] = useState<PluginInfo[]>([]);
  // Opened collections, outermost first (a series, then one of its seasons).
  const [collStack, setCollStack] = useState<(CollectionView & { nextOffset: number })[]>([]);
  const collection = collStack.length > 0 ? collStack[collStack.length - 1] : null;
  const collectionReqRef = useRef(0);
  // Channels, playlists and series on Home, from the feed's topics.
  const [collRecs, setCollRecs] = useState<{ items: RemoteVideoItem[]; loading: boolean }>({ items: [], loading: false });
  const collRecsReqRef = useRef(0);
  // ...and for the current search.
  const [searchColls, setSearchColls] = useState<{ q: string; items: RemoteVideoItem[]; loading: boolean }>({
    q: "",
    items: [],
    loading: false,
  });
  const searchCollsReqRef = useRef(0);
  // Videos to watch after the online video playing, from its source.
  const [related, setRelated] = useState<{ key: string; items: RemoteVideoItem[]; loading: boolean } | null>(null);
  const [remoteResults, setRemoteResults] = useState<RemoteVideoItem[]>([]);
  const [remoteSearching, setRemoteSearching] = useState(false);
  const [remoteLoadingMore, setRemoteLoadingMore] = useState(false);
  const [remoteHasMore, setRemoteHasMore] = useState(false);
  const [remoteError, setRemoteError] = useState("");
  const remoteQueryRef = useRef("");
  const remoteOffsetRef = useRef(0);
  const remoteBusyRef = useRef(false);
  const remoteHasMoreRef = useRef(false);
  const remoteUrlsRef = useRef<Set<string>>(new Set());
  const remoteEmptyStreak = useRef(0);
  const [resolvingUrl, setResolvingUrl] = useState("");
  const [kindFilter, setKindFilter] = useState<"all" | MediaKind>("all");
  /** "all", "local" or a source plugin id. */
  const [sourceFilter, setSourceFilter] = useState<string>("all");
  const [recs, setRecs] = useState<RemoteVideoItem[]>([]);
  const [recsLoading, setRecsLoading] = useState(false);
  const [recsLoadingMore, setRecsLoadingMore] = useState(false);
  const [recsHasMore, setRecsHasMore] = useState(false);
  const recsOffsetRef = useRef(0);
  const recsBusyRef = useRef(false);
  const recsHasMoreRef = useRef(false);
  const recsUrlsRef = useRef<Set<string>>(new Set());
  const [shortRecs, setShortRecs] = useState<RemoteVideoItem[]>([]);
  const [shortRecsLoading, setShortRecsLoading] = useState(false);
  const [shortRecsLoadingMore, setShortRecsLoadingMore] = useState(false);
  const [shortRecsHasMore, setShortRecsHasMore] = useState(false);
  const shortRecsOffsetRef = useRef(0);
  const shortRecsBusyRef = useRef(false);
  const shortRecsHasMoreRef = useRef(false);
  const shortRecsUrlsRef = useRef<Set<string>>(new Set());
  const shortRecsEmptyStreak = useRef(0);
  const checkAutoLoadRef = useRef<() => void>(() => {});
  const [gridCols, setGridCols] = useState<{ video: number; short: number }>({ video: 4, short: 5 });

  useEffect(() => {
    const el = mainRef.current;
    if (!el) return;
    const calc = () => {
      const style = window.getComputedStyle(el);
      const pad = parseFloat(style.paddingLeft || "24") + parseFloat(style.paddingRight || "24");
      const inner = Math.max(240, el.clientWidth - pad);
      const gap = window.innerWidth <= 720 ? 14 : 18;
      const vMin = window.innerWidth <= 500 ? inner : window.innerWidth <= 720 ? 170 : 252;
      const sMin = 150;
      const vCols = Math.max(1, Math.floor((inner + gap) / (vMin + gap)));
      const sCols = Math.max(2, Math.floor((inner + gap) / (sMin + gap)));
      setGridCols((prev) => (prev.video === vCols && prev.short === sCols ? prev : { video: vCols, short: sCols }));
    };
    calc();
    const ro = new ResizeObserver(calc);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const [searchFocused, setSearchFocused] = useState(false);
  const [importModal, setImportModal] = useState<{ paths?: string[]; editItem?: VideoItem | null } | null>(null);

  useEffect(() => {
    if (view === "queue" && !caps.compress) setView("home");
  }, [view, caps.compress]);

  // Set during render, before the cards below read them.
  useMemo(() => {
    setCardThumbnailRules(plugins.flatMap((p) => p.card_thumbnail_rules ?? []));
    setSourceNames(plugins);
  }, [plugins]);

  const reloadPlugins = () => {
    void listPlugins().then(setPlugins).catch(() => undefined);
  };

  // Extension updates: shortly after start, when the network comes back and
  // every 6 hours. Each install shows in the corner; the list reloads after.
  useEffect(() => {
    let running = false;
    const check = () => {
      if (running || !navigator.onLine) return;
      running = true;
      void autoUpdateExtensions()
        .then((names) => {
          if (names.length > 0) reloadPlugins();
        })
        .catch(() => undefined)
        .finally(() => {
          running = false;
        });
    };
    const first = window.setTimeout(check, 10_000);
    const every = window.setInterval(check, 6 * 60 * 60 * 1000);
    window.addEventListener("online", check);
    return () => {
      window.clearTimeout(first);
      window.clearInterval(every);
      window.removeEventListener("online", check);
    };
  }, []);

  useEffect(() => {
    reloadPlugins();
    // Progress, completion and cancel are shown in the corner (ProgressDock);
    // errors by downloadRemote, with the reason.
    const unlisten = listen<DownloadEvent>("download://update", (ev) => {
      if (ev.payload.status === "done") setRefreshKey((k) => k + 1);
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, []);

  const hasSearchPlugin = plugins.some((p) => p.id !== "local" && p.enabled && p.capabilities.search);
  const hasAnyPlugin = plugins.some((p) => p.id !== "local" && p.enabled);
  const hasCollectionSearch = plugins.some(
    (p) => p.id !== "local" && p.enabled && p.capabilities.collection_search,
  );

  /** Channels, playlists and series for Home (query null: the feed's topics) or a search. */
  const loadCollectionShelf = async (query: string | null, seed = 0) => {
    if (!hasCollectionSearch) {
      if (query === null) setCollRecs({ items: [], loading: false });
      else setSearchColls({ q: query, items: [], loading: false });
      return;
    }
    // Home's shelf and the search's are asked apart; each drops its own stale answers.
    const counter = query === null ? collRecsReqRef : searchCollsReqRef;
    const req = ++counter.current;
    if (query === null) setCollRecs((c) => ({ ...c, loading: true }));
    else setSearchColls({ q: query, items: [], loading: true });
    const items = await pluginSearchCollections(query, 12, 0, seed).catch(() => [] as RemoteVideoItem[]);
    if (req !== counter.current) return;
    if (query === null) setCollRecs({ items, loading: false });
    else setSearchColls({ q: query, items, loading: false });
  };
  const sourceOptions = useMemo(
    () => plugins.filter((p) => p.id !== "local" && p.enabled && p.kind === "source"),
    [plugins],
  );
  const matchesSource = (id: string | undefined) =>
    sourceFilter === "all" || (id ?? "local") === sourceFilter;
  const showLocal = sourceFilter === "all" || sourceFilter === "local";
  useEffect(() => {
    // Drop a filter whose plugin was disabled or uninstalled.
    if (sourceFilter !== "all" && sourceFilter !== "local" && !sourceOptions.some((p) => p.id === sourceFilter)) {
      setSourceFilter("all");
    }
  }, [sourceFilter, sourceOptions]);

  const shortOnlyPlugins = useMemo(
    () =>
      new Set(
        plugins
          .filter((p) => p.media_types && p.media_types.length > 0 && p.media_types.every((m) => m === "short"))
          .map((p) => p.id),
      ),
    [plugins],
  );

  const openVideoItem = (v: VideoItem) => {
    const isShort =
      (!!v.sourceId && shortOnlyPlugins.has(v.sourceId)) || isShortLength(v.sourceId, v.duration);
    if (isShort) {
      const idx = allShortsFeed.findIndex((s) => s.key === (v.mediaKey ?? v.path));
      if (idx >= 0) {
        setShortsFeed({ mode: "feed", index: idx });
      } else {
        const single =
          v.sourceId && v.sourceId !== "local"
            ? fromRemoteSearch({
                id: v.mediaKey ?? v.path,
                plugin_id: v.sourceId,
                plugin_name: sourceLabel(v.sourceId),
                title: v.name,
                webpage_url: v.mediaKey ?? v.path,
                thumbnail: v.thumbnail,
                duration: v.duration,
                uploader: null,
                media_kind: "short",
                tags: [v.sourceId],
                score: 1,
              })
            : fromLocalVideo(v);
        setShortsFeed({ mode: "single", custom: [single], index: 0 });
      }
      return;
    }
    if (v.sourceId && v.sourceId !== "local") {
      void playRemoteUrl(v.mediaKey ?? v.path, v.name);
    } else {
      setPlaying(v);
    }
  };

  const recsEmptyStreak = useRef(0);
  // Each feed keeps one seed while it grows; Refresh draws a new one, so it
  // really brings other videos instead of the same first page again.
  const recsSeedRef = useRef(newFeedSeed());
  const recsGenRef = useRef(0);
  const shortRecsGenRef = useRef(0);
  const shortRecsSeedRef = useRef(newFeedSeed());
  // The Home layout already on screen, which loading more only extends below.
  const recLayoutRef = useRef<{ key: string; blocks: RecBlock[] } | null>(null);

  const loadRecommendations = async (append = false, reseed = false) => {
    if (!hasSearchPlugin) {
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
      void loadCollectionShelf(null, recsSeedRef.current);
      recsOffsetRef.current = 0;
      recsUrlsRef.current.clear();
      recsHasMoreRef.current = false;
      setRecsHasMore(false);
      recsEmptyStreak.current = 0;
    }
    try {
      const nextOff = append ? recsOffsetRef.current : 0;
      const vidQuota = Math.max(9, Math.min(18, gridCols.video * 3));
      const list = await pluginRecommendations(vidQuota, "all", nextOff, recsSeedRef.current);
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

  const loadShortRecommendations = async (append = false, reseed = false) => {
    if (!hasSearchPlugin) {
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

  useEffect(() => {
    if (view === "home" && hasSearchPlugin && recs.length === 0 && !recsLoading) {
      void loadRecommendations();
    }
    if (view === "shorts" && hasSearchPlugin && shortRecs.length === 0 && !shortRecsLoading) {
      void loadShortRecommendations();
    }
  }, [view, hasSearchPlugin]);

  const COLLECTION_PAGE = 24;
  /** Loads a page of a collection: a new one on its own ("replace"), one
   * opened from inside the current one ("push"), or more of the current one. */
  const loadCollection = async (
    url: string,
    kind: CollectionKind | null,
    mode: "replace" | "push" | "append",
    title = "",
  ) => {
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
    const settle = (v: (typeof collStack)[number]) => (v.loading ? { ...v, loading: false, hasMore: true } : v);
    let offset = 0;
    setCollStack((stack) => {
      if (mode === "append" && stack.length > 0) {
        const top = stack[stack.length - 1];
        offset = top.nextOffset;
        return [...stack.slice(0, -1), { ...top, loading: true, error: undefined }];
      }
      return mode === "push" ? [...stack.map(settle), blank] : [blank];
    });
    // setCollStack runs its updater at once, so `offset` is set by now.
    const updateTop = (f: (v: (typeof collStack)[number]) => (typeof collStack)[number]) =>
      setCollStack((stack) =>
        stack.length > 0 && stack[stack.length - 1].url === url ? [...stack.slice(0, -1), f(stack[stack.length - 1])] : stack,
      );
    try {
      const c = await pluginCollection(url, kind, COLLECTION_PAGE, offset);
      if (req !== collectionReqRef.current) return;
      updateTop((prev) => {
        const base = mode === "append" ? prev.items : [];
        const seen = new Set(base.map((i) => i.webpage_url));
        const fresh = c.items.filter((i) => !seen.has(i.webpage_url));
        return {
          ...prev,
          kind: c.kind,
          title: c.title || prev.title,
          pluginName: c.plugin_name,
          description: c.description ?? prev.description,
          thumbnail: c.thumbnail ?? prev.thumbnail,
          itemCount: c.item_count ?? prev.itemCount,
          items: [...base, ...fresh],
          hasMore: fresh.length > 0 && c.items.length >= COLLECTION_PAGE - 1,
          loading: false,
          nextOffset: offset + COLLECTION_PAGE,
        };
      });
    } catch (e) {
      if (req !== collectionReqRef.current) return;
      updateTop((prev) => ({ ...prev, loading: false, hasMore: false, error: String(e) }));
    }
  };

  const openCollection = (url: string, kind: CollectionKind | null, title = "", inside = false) => {
    setPlaying(null);
    setShortsFeed(null);
    void loadCollection(url, kind, inside ? "push" : "replace", title);
  };
  const openCollectionItem = (r: RemoteVideoItem, inside = false) =>
    openCollection(r.webpage_url, r.collection_kind ?? null, r.title, inside);

  const playRemoteUrl = async (url: string, fallbackTitle?: string) => {
    // A channel or playlist link opens as a list, when its extension says so.
    const linkKind = await pluginLinkKind(url).catch(() => null);
    if (linkKind) {
      openCollection(url, linkKind);
      return;
    }
    const reqId = ++resolveReqRef.current;
    setResolvingUrl(url);
    showToast(t("app.toastResolving"));
    try {
      // pluginResolve installs the engine first when it is missing, with its
      // progress in the corner.
      const info = await pluginResolve(url);
      if (reqId !== resolveReqRef.current) return;
      // Decided by the backend from the source's extension (see classify_media_kind).
      const isShort = info.media_kind
        ? info.media_kind === "short"
        : shortOnlyPlugins.has(info.plugin_id) || isShortLength(info.plugin_id, info.duration);
      if (isShort) {
        // Hand the resolved streams over, so the Shorts player starts at once.
        const src = await remoteProxyUrl(info.stream_url, info.referer, info.user_agent, info.stream_session);
        const audioSrc = info.audio_url
          ? await remoteProxyUrl(info.audio_url, info.referer, info.user_agent, info.stream_session)
          : undefined;
        if (reqId !== resolveReqRef.current) return;
        void upsertMediaMeta(
          info.webpage_url,
          info.plugin_id,
          info.title || fallbackTitle || "Short",
          info.thumbnail,
          info.duration,
          undefined,
          undefined,
          undefined,
          detailsForStorage(info),
          "short",
        ).catch(() => undefined);
        const single = fromRemoteSearch({
          id: info.webpage_url,
          plugin_id: info.plugin_id,
          plugin_name: sourceLabel(info.plugin_id),
          title: info.title || fallbackTitle || "Short",
          webpage_url: info.webpage_url,
          thumbnail: info.thumbnail,
          duration: info.duration,
          uploader: info.uploader,
          media_kind: "short",
          tags: [info.plugin_id],
          score: 1,
        });
        setPlaying(null);
        setShortsFeed({
          mode: "single",
          custom: [single],
          index: 0,
          preloaded: { key: single.key, src, audioSrc },
        });
        return;
      }
      const proxied = await remoteProxyUrl(info.stream_url, info.referer, info.user_agent, info.stream_session);
      const proxiedAudio = info.audio_url
        ? await remoteProxyUrl(info.audio_url, info.referer, info.user_agent, info.stream_session)
        : undefined;
      const proxiedSubs = await Promise.all(
        (info.subtitles ?? []).map(async (s) => ({
          ...s,
          url: await remoteProxyUrl(s.url, info.referer, info.user_agent, info.stream_session),
        })),
      );
      if (reqId !== resolveReqRef.current) return;
      const finalTitle = info.title || fallbackTitle || t("app.onlineVideo");
      void upsertMediaMeta(
        info.webpage_url,
        info.plugin_id,
        finalTitle,
        info.thumbnail,
        info.duration,
        undefined,
        undefined,
        undefined,
        detailsForStorage(info),
        info.media_kind,
      ).catch(() => undefined);
      setPlaying({
        path: proxied,
        mediaKey: info.webpage_url,
        sourceId: info.plugin_id,
        name: finalTitle,
        ext: info.plugin_id,
        size: 0,
        duration: info.duration,
        modified: Date.now(),
        thumbnail: info.thumbnail,
        progress: 0,
        watched: false,
        audioSrc: proxiedAudio,
        subtitles: proxiedSubs,
        uploader: info.uploader,
        description: info.description ?? undefined,
        uploadDate: info.upload_date ?? undefined,
        viewCount: info.view_count ?? undefined,
        likeCount: info.like_count ?? undefined,
        tagsList: info.tags ?? [],
        details: pickDetails(info),
      });
    } catch (e) {
      if (reqId === resolveReqRef.current) {
        showToast(t("app.toastPlayErr", { err: String(e) }));
      }
    } finally {
      if (reqId === resolveReqRef.current) {
        setResolvingUrl("");
      }
    }
  };

  const downloadRemote = async (url: string, title?: string) => {
    if (!root) {
      showToast(t("app.toastNoRoot"));
      return;
    }
    try {
      await pluginDownload(url, root, title);
    } catch (e) {
      // A cancel already has its own toast.
      if (!isErrorCode(e, "download.cancelled")) showToast(t("app.toastDlError", { title: String(e) }));
    }
  };

  const handleSearchEnter = async (overrideQuery?: string) => {
    const q = (overrideQuery ?? query).trim();
    if (!q) return;
    setSearchFocused(false);
    if (q.startsWith("http://") || q.startsWith("https://")) {
      await playRemoteUrl(q);
      return;
    }
    if (!hasSearchPlugin) return;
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
    void loadCollectionShelf(q);
    try {
      const res = await pluginSearch(q, 16, 0);
      if (reqId !== searchReqRef.current) return;
      remoteUrlsRef.current = new Set(res.map((x) => x.webpage_url));
      setRemoteResults(res);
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
    if (!q || !hasSearchPlugin || remoteBusyRef.current || !remoteHasMoreRef.current) return;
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

  useEffect(() => {
    if (playing || shortsFeed) {
      mainRef.current?.scrollTo({ top: 0 });
    }
  }, [playing, shortsFeed]);

  useEffect(() => {
    setVisibleLimit(60);
  }, [view, query, sortBy, filterBy, root]);

  const initialThemeMount = useRef(true);
  useEffect(() => {
    if (initialThemeMount.current) {
      initialThemeMount.current = false;
      document.documentElement.dataset.theme = theme;
      restoreCustomThemeVars();
      return;
    }
    applyTheme(theme);
  }, [theme]);

  const showToast = (msg: string) => {
    setToast(msg);
    if (toastTimer.current != null) window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => {
      toastTimer.current = null;
      setToast("");
    }, 3000);
  };

  useEffect(() => {
    const win = getCurrentWindow();
    let disposed = false;
    void win.isMaximized().then((m) => { if (!disposed) setMaximized(m); }).catch(() => undefined);
    let unResize: (() => void) | undefined;
    let unDrop: (() => void) | undefined;
    void win.onResized(() => {
      void win.isMaximized().then((m) => { if (!disposed) setMaximized(m); }).catch(() => undefined);
    }).then((u) => {
      if (disposed) u();
      else unResize = u;
    });
    void win.onDragDropEvent((event) => {
      if (disposed) return;
      if (event.payload.type === "enter" || event.payload.type === "over") {
        setDraggingOver(true);
      } else if (event.payload.type === "leave") {
        setDraggingOver(false);
      } else if (event.payload.type === "drop") {
        setDraggingOver(false);
        if (event.payload.paths.length > 0) {
          setImportModal({ paths: event.payload.paths });
        }
      }
    }).then((u) => {
      if (disposed) u();
      else unDrop = u;
    });
    return () => {
      disposed = true;
      unResize?.();
      unDrop?.();
    };
  }, []);

  useEffect(() => {
    void checkFfmpeg().then((ok) => setFfmpegMissing(!ok)).catch(() => undefined);
    // Hydrate preferences from SQLite if localStorage was cleared
    for (const k of ["annntube_enhance", "annntube_volume", "annntube_muted", "annntube_compress_preset"]) {
      void getSetting(k).then((v) => {
        if (v) {
          try { if (!localStorage.getItem(k)) localStorage.setItem(k, v); } catch { /* ignore */ }
        }
      }).catch(() => undefined);
    }
    void getSetting("annntube_theme").then((v) => {
      if (v && ["annn-studio", "midnight-ocean", "sakura-night", "light", "warm-paper"].includes(v)) {
        setTheme(v as ThemeId);
      }
    }).catch(() => undefined);
    (async () => {
      try {
        const saved = await getSetting("library_root");
        const paths = await getAppPaths();
        setRoot(saved || paths.default_root);
      } catch {
        setRoot("");
      }
    })();
    return () => {
      if (toastTimer.current != null) window.clearTimeout(toastTimer.current);
    };
  }, []);

  useEffect(() => {
    let alive = true;
    void listRemoteMedia()
      .then((m) => {
        if (alive) setRemoteMedia(m);
      })
      .catch(() => undefined);
    if (view === "history") {
      void listHistory()
        .then((h) => {
          if (alive) setHistory(h);
        })
        .catch(() => undefined);
    }
    return () => {
      alive = false;
    };
  }, [view, refreshKey]);

  useEffect(() => {
    if (!root) return;
    let alive = true;
    (async () => {
      setLoading(true);
      setError("");
      try {
        const list = await scanVideos(root);
        if (alive) setVideos(list);
      } catch (e) {
        if (alive) setError(String(e));
      } finally {
        if (alive) setLoading(false);
      }
    })();
    return () => {
      alive = false;
    };
  }, [root, refreshKey]);

  useEffect(() => {
    if (!ctxMenu) return;
    const close = () => setCtxMenu(null);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setCtxMenu(null);
    };
    window.addEventListener("click", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("keydown", onKey);
    };
  }, [ctxMenu]);

  const localWithMeta = useMemo(() => {
    const metaByUri = new Map(remoteMedia.map((m) => [m.uri, m]));
    return videos.map((v) => {
      const m = metaByUri.get(v.path);
      const autoSub = v.subtitle_path ?? undefined;
      if (!m) {
        return autoSub ? { ...v, subtitlePath: autoSub } : v;
      }
      return {
        ...v,
        name: m.title || v.name,
        description: m.description ?? undefined,
        tagsText: m.tags ?? undefined,
        subtitlePath: m.subtitle_path ?? autoSub,
      };
    });
  }, [videos, remoteMedia]);

  const suggestions = useMemo(
    () => suggestQueries(query, localWithMeta, remoteMedia, 6),
    [query, localWithMeta, remoteMedia],
  );

  const treeResults = useMemo(() => {
    const merged = balancedSearchTree(query, localWithMeta, remoteResults).filter(
      (m) => sourceFilter === "all" || m.sourceId === sourceFilter,
    );
    return kindFilter === "all" ? merged : merged.filter((m) => m.mediaKind === kindFilter);
  }, [query, localWithMeta, remoteResults, kindFilter, sourceFilter]);

  const treeVideos = useMemo(
    () => treeResults.filter((m) => m.mediaKind !== "short"),
    [treeResults],
  );
  const treeShorts = useMemo(
    () => treeResults.filter((m) => m.mediaKind === "short"),
    [treeResults],
  );

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = localWithMeta.filter((v) => {
      if (q) {
        const hay = `${v.name} ${v.description ?? ""} ${v.tagsText ?? ""}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      if (filterBy === "unwatched" && v.watched) return false;
      if (filterBy === "compressed" && !v.path.toLowerCase().endsWith(".annntube.mp4")) return false;
      return true;
    });
    const sorted = [...list];
    if (sortBy === "name") {
      sorted.sort((a, b) => a.name.localeCompare(b.name, "vi", { numeric: true, sensitivity: "base" }));
    } else if (sortBy === "duration") {
      sorted.sort((a, b) => b.duration - a.duration);
    } else {
      sorted.sort((a, b) => b.modified - a.modified);
    }
    return sorted;
  }, [localWithMeta, query, sortBy, filterBy]);

  const localShorts = useMemo(
    () => filtered.filter((v) => v.duration > 0 && v.duration <= 62),
    [filtered],
  );
  const localLongVideos = useMemo(
    () => filtered.filter((v) => !(v.duration > 0 && v.duration <= 62)),
    [filtered],
  );
  const recShortsUnified = useMemo<UnifiedMediaItem[]>(
    // Same order as the Shorts shelves on Home, which follow the source filter;
    // a shelf opens this list at the index of the card that was clicked.
    () =>
      recs
        .filter((r) => r.media_kind === "short" && (sourceFilter === "all" || r.plugin_id === sourceFilter))
        .map(fromRemoteSearch),
    [recs, sourceFilter],
  );
  const allShortsFeed = useMemo<UnifiedMediaItem[]>(
    () => [...localShorts.map(fromLocalVideo), ...shortRecs.map(fromRemoteSearch)],
    [localShorts, shortRecs],
  );
  const relatedKey =
    playing && playing.sourceId && playing.sourceId !== "local" ? (playing.mediaKey ?? null) : null;
  useEffect(() => {
    if (!relatedKey || !playing) {
      setRelated(null);
      return;
    }
    const key = relatedKey;
    let alive = true;
    setRelated({ key, items: [], loading: true });
    pluginRelated(key, playing.name, 12)
      .then((items) => alive && setRelated({ key, items, loading: false }))
      .catch(() => alive && setRelated({ key, items: [], loading: false }));
    return () => {
      alive = false;
    };
    // Only a new video asks again; its title arrives with it.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [relatedKey]);

  const nextVideo = useMemo(() => {
    if (!playing || (playing.sourceId && playing.sourceId !== "local")) return null;
    const ordered = [...localLongVideos].sort((a, b) =>
      a.name.localeCompare(b.name, "vi", { numeric: true, sensitivity: "base" }),
    );
    const idx = ordered.findIndex((v) => v.path === playing.path);
    return idx >= 0 && idx + 1 < ordered.length ? ordered[idx + 1] : null;
  }, [playing, localLongVideos]);

  const remoteAsVideos = useMemo<VideoItem[]>(
    () =>
      remoteMedia
        .filter((m) => m.source_id !== "local")
        .map((m) => {
          const d = storedDetails(m);
          return {
          path: m.uri,
          mediaKey: m.uri,
          sourceId: m.source_id,
          name: m.title,
          description: m.description ?? undefined,
          tagsText: m.tags ?? undefined,
          subtitlePath: m.subtitle_path ?? undefined,
          ext: m.source_id,
          size: 0,
          duration: m.duration,
          modified: m.updated_at,
          thumbnail: m.thumbnail,
          progress: m.progress,
          watched: m.watched,
          uploader: d.uploader ?? undefined,
          uploadDate: d.upload_date ?? undefined,
          viewCount: d.view_count ?? undefined,
          likeCount: d.like_count ?? undefined,
          details: d,
          };
        }),
    [remoteMedia],
  );

  const continueList = useMemo(() => {
    const q = query.trim().toLowerCase();
    const remoteCont = remoteAsVideos.filter(
      (v) => v.progress > 0 && !v.watched && (!q || v.name.toLowerCase().includes(q)),
    );
    const localCont = filtered.filter((v) => v.progress > 0 && !v.watched);
    return [...localCont, ...remoteCont]
      .filter((v) => sourceFilter === "all" || (v.sourceId ?? "local") === sourceFilter)
      .sort((a, b) => b.modified - a.modified);
  }, [filtered, remoteAsVideos, query, sourceFilter]);

  // Home shows one row of Continue Watching, paged left and right.
  const continueRow = (
    <PagedRow
      items={continueList}
      perPage={gridCols.video}
      render={(v) => (
        <Card
          key={v.path}
          item={v}
          onPlay={() => openVideoItem(v)}
          onMenu={(x, y) => setCtxMenu({ x, y, item: v })}
        />
      )}
    />
  );

  const historyList = useMemo(() => {
    const byPath = new Map(localWithMeta.map((v) => [v.path, v]));
    const byRemote = new Map(remoteAsVideos.map((v) => [v.path, v]));
    const q = query.trim().toLowerCase();
    return history
      .map((h) => byPath.get(h.path) ?? byRemote.get(h.path))
      .filter((v): v is VideoItem => !!v && (!q || v.name.toLowerCase().includes(q)))
      .filter((v) => sourceFilter === "all" || (v.sourceId ?? "local") === sourceFilter);
  }, [history, localWithMeta, remoteAsVideos, query, sourceFilter]);

  // "All Videos" lists the whole local library, short clips included; Home keeps
  // shorts in their own shelf.
  const shown =
    view === "continue"
      ? continueList
      : view === "history"
        ? historyList
        : view === "shorts"
          ? localShorts
          : view === "all"
            ? filtered
            : showLocal
              ? localLongVideos
              : [];

  checkAutoLoadRef.current = () => {
    const el = mainRef.current;
    if (!el || playing || shortsFeed) return;
    if (view === "extensions" || view === "settings" || view === "queue") return;
    const distToBottom = el.scrollHeight - (el.scrollTop + el.clientHeight);
    if (distToBottom > 1100) return;

    // 1) Active online search results
    if (remoteResults.length > 0 && !remoteSearching && remoteHasMoreRef.current && !remoteBusyRef.current) {
      void loadMoreRemoteSearch();
      return;
    }
    // 2) Shorts tab online feed
    if (view === "shorts" && hasSearchPlugin && shortRecs.length > 0 && shortRecsHasMoreRef.current && !shortRecsBusyRef.current) {
      void loadShortRecommendations(true);
      return;
    }
    // 3) Home Multi-Source Recommendations
    if (view === "home" && !query.trim() && hasSearchPlugin && recs.length > 0 && recsHasMoreRef.current && !recsBusyRef.current) {
      void loadRecommendations(true);
      return;
    }
    // 4) Local library pagination
    if (shown.length > visibleLimit) {
      setVisibleLimit((n) => n + 60);
    }
  };

  useEffect(() => {
    const el = mainRef.current;
    if (!el) return;
    const onScroll = () => checkAutoLoadRef.current();
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => el.removeEventListener("scroll", onScroll);
  }, []);

  useEffect(() => {
    const id = window.requestAnimationFrame(() => checkAutoLoadRef.current());
    return () => window.cancelAnimationFrame(id);
  }, [
    view,
    playing,
    shortsFeed,
    query,
    kindFilter,
    recs.length,
    recsLoading,
    recsLoadingMore,
    recsHasMore,
    shortRecs.length,
    shortRecsLoading,
    shortRecsLoadingMore,
    shortRecsHasMore,
    remoteResults.length,
    remoteSearching,
    remoteLoadingMore,
    remoteHasMore,
    shown.length,
    visibleLimit,
    gridCols.video,
    gridCols.short,
  ]);

  const pickVideos = () => {
    setImportModal({ paths: [] });
  };

  const handleDeleteVideo = async (item: VideoItem) => {
    if (!(await askConfirm(t("app.confirmDelete", { name: item.name }), { kind: "warning" }))) return;
    try {
      if (playing?.path === item.path) {
        // Close the player first: Windows cannot move a file that is still open.
        setPlaying(null);
        await new Promise((r) => setTimeout(r, 400));
      }
      await deleteVideo(item.path);
      setRefreshKey((k) => k + 1);
      showToast(t("app.toastDeleted", { name: item.name }));
    } catch (e) {
      alert(String(e));
    }
  };

  const chooseFolder = async () => {
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked === "string" && picked) {
      await setSetting("library_root", picked);
      setRoot(picked);
      setPlaying(null);
    }
  };

  const resetFolder = async () => {
    const paths = await getAppPaths();
    await setSetting("library_root", paths.default_root);
    setRoot(paths.default_root);
    setPlaying(null);
  };

  const doReset = async () => {
    if (!(await askConfirm(t("app.confirmReset"), { kind: "warning" }))) return;
    try {
      await resetDatabase();
      setRefreshKey((k) => k + 1);
      setPlaying(null);
    } catch (e) {
      alert(t("app.resetFailed", { err: String(e) }));
    }
  };

  return (
    <div className={`app${maximized ? " is-max" : ""}`}>
      <header className="topbar" data-tauri-drag-region>
        <div className="topbar-left">
          <button
            className="ghost-btn icon-only"
            onClick={() => setSidebarOpen((o) => !o)}
            title={sidebarOpen ? t("app.sidebarCollapse") : t("app.sidebarExpand")}
          >
            <MenuIcon size={17} />
          </button>
          <div className="logo" onClick={() => { setPlaying(null); setView("home"); }}>
            <BrandLogo size={30} />
            <span className="logo-text">
              Annn<span className="logo-accent">Tube</span>
            </span>
          </div>
        </div>
        <div className="search-box">
          <SearchIcon size={16} className="search-icon" />
          <input
            ref={searchInputRef}
            value={query}
            onFocus={() => setSearchFocused(true)}
            onBlur={() => window.setTimeout(() => setSearchFocused(false), 160)}
            onChange={(e) => {
              const v = e.target.value;
              setQuery(v);
              setSearchFocused(true);
              if (!v.trim()) {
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
              }
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                void handleSearchEnter();
              }
            }}
            placeholder={
              hasAnyPlugin
                ? t("topbar.searchOnlinePlaceholder")
                : t("topbar.searchPlaceholder")
            }
          />
          {searchFocused && suggestions.length > 0 && (
            <div className="search-suggest">
              {suggestions.map((s) => (
                <button
                  key={s}
                  className="search-suggest-item"
                  onMouseDown={(e) => {
                    e.preventDefault();
                    setQuery(s);
                    void handleSearchEnter(s);
                  }}
                >
                  <SearchIcon size={13} />
                  <span>{s}</span>
                </button>
              ))}
            </div>
          )}
          {query && (
            <button
              className="search-clear"
              onClick={() => {
                searchReqRef.current += 1;
                remoteQueryRef.current = "";
                remoteOffsetRef.current = 0;
                remoteBusyRef.current = false;
                remoteHasMoreRef.current = false;
                remoteUrlsRef.current.clear();
                setQuery("");
                setRemoteResults([]);
                setRemoteHasMore(false);
                setRemoteSearching(false);
                setRemoteLoadingMore(false);
                setRemoteError("");
              }}
              title={t("topbar.clearSearch")}
            >
              <CloseIcon size={14} />
            </button>
          )}
        </div>
        <div className="topbar-actions">
          <button
            className="primary-btn add-top-btn"
            onClick={() => void pickVideos()}
            title={t("app.importFiles")}
          >
            <PlusIcon size={15} />
            <span className="btn-label">{t("topbar.addVideo")}</span>
          </button>
          <button
            className="ghost-btn rescan-top-btn"
            onClick={() => setRefreshKey((k) => k + 1)}
            title={t("topbar.rescan")}
          >
            <RefreshIcon size={15} className={loading ? "spin" : ""} />
            <span className="btn-label">{t("topbar.rescan")}</span>
          </button>
          {caps.window_controls && (
          <div className="win-controls">
            <button
              className="win-btn"
              onClick={() => void getCurrentWindow().minimize()}
              title={t("win.minimize")}
            >
              <WinMinIcon size={14} />
            </button>
            <button
              className="win-btn"
              onClick={() => void getCurrentWindow().toggleMaximize()}
              title={maximized ? t("win.restore") : t("win.maximize")}
            >
              {maximized ? <WinRestoreIcon size={13} /> : <WinMaxIcon size={13} />}
            </button>
            <button
              className="win-btn close"
              onClick={() => void getCurrentWindow().close()}
              title={t("win.close")}
            >
              <WinCloseIcon size={14} />
            </button>
          </div>
          )}
        </div>
      </header>

      <div className="body">
        {sidebarOpen && (
          <div
            className="sidebar-backdrop"
            onClick={() => setSidebarOpen(false)}
          />
        )}
        <aside className={`sidebar${sidebarOpen ? "" : " collapsed"}`}>
          <button
            className={view === "home" ? "side-item active" : "side-item"}
            onClick={() => { setView("home"); setPlaying(null); setShortsFeed(null); setCollStack([]); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <HomeIcon size={18} />
            <span>{t("nav.home")}</span>
          </button>
          <button
            className={view === "shorts" ? "side-item active" : "side-item"}
            onClick={() => { setView("shorts"); setPlaying(null); setShortsFeed(null); setCollStack([]); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <ShortsIcon size={18} />
            <span>{t("nav.shorts")}</span>
          </button>
          <button
            className={view === "continue" ? "side-item active" : "side-item"}
            onClick={() => { setView("continue"); setPlaying(null); setShortsFeed(null); setCollStack([]); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <ClockPlayIcon size={18} />
            <span>{t("nav.continue")}</span>
          </button>
          <button
            className={view === "all" ? "side-item active" : "side-item"}
            onClick={() => { setView("all"); setPlaying(null); setShortsFeed(null); setCollStack([]); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <GridIcon size={18} />
            <span>{t("nav.all")}</span>
          </button>
          <button
            className={view === "history" ? "side-item active" : "side-item"}
            onClick={() => { setView("history"); setPlaying(null); setShortsFeed(null); setCollStack([]); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <HistoryIcon size={18} />
            <span>{t("nav.history")}</span>
          </button>
          {caps.compress && (
          <button
            className={view === "queue" ? "side-item active" : "side-item"}
            onClick={() => { setView("queue"); setPlaying(null); setShortsFeed(null); setCollStack([]); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <CompressIcon size={18} />
            <span>{t("nav.queue")}</span>
          </button>
          )}
          <div className="side-divider" />
          <button
            className={view === "extensions" ? "side-item active" : "side-item"}
            onClick={() => { setView("extensions"); setPlaying(null); setShortsFeed(null); setCollStack([]); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <PuzzleIcon size={18} />
            <span>{t("nav.extensions")}</span>
          </button>
          <button
            className={view === "settings" ? "side-item active" : "side-item"}
            onClick={() => { setView("settings"); setPlaying(null); setShortsFeed(null); setCollStack([]); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <SettingsIcon size={18} />
            <span>{t("nav.settings")}</span>
          </button>
          {update?.available && (
            <button
              className="side-item update-item"
              title={t("update.title", { version: update.version })}
              onClick={() => { setUpdateOpen(true); if (window.innerWidth <= 720) setSidebarOpen(false); }}
            >
              <DownloadIcon size={18} />
              <span>{t("update.nav")}</span>
              <span className="update-badge">{update.version}</span>
            </button>
          )}
          <div className="side-note">
            <div className="side-note-label">{t("nav.scanningDir")}</div>
            <div className="side-path" title={root}>{root || "..."}</div>
            <div className="side-note-hint">
              {t("nav.dropHint")}
            </div>
          </div>
        </aside>

        <main ref={mainRef} className="main">
          {ffmpegMissing && caps.desktop && (
            <div className="warn-banner">
              <span>{t("app.ffmpegMissing")}</span>
              <button onClick={() => setFfmpegMissing(false)}>{t("app.close")}</button>
            </div>
          )}
          {!playing &&
            !shortsFeed &&
            (view === "home" || view === "continue" || view === "history") &&
            sourceOptions.length > 0 && (
              <div className="source-filter-bar" role="tablist">
                {[
                  { id: "all", name: t("lib.sourceAll") },
                  { id: "local", name: t("lib.sourceLocal") },
                  ...sourceOptions.map((p) => ({ id: p.id, name: p.name })),
                ].map((o) => (
                  <button
                    key={o.id}
                    role="tab"
                    aria-selected={sourceFilter === o.id}
                    className={`btn ${sourceFilter === o.id ? "accent" : ""}`}
                    onClick={() => setSourceFilter(o.id)}
                  >
                    {o.name}
                  </button>
                ))}
              </div>
            )}
          {shortsFeed ? (
            <ShortsPlayer
              items={
                shortsFeed.mode === "feed"
                  ? allShortsFeed
                  : shortsFeed.mode === "search"
                    ? treeShorts
                    : shortsFeed.mode === "recs"
                      ? recShortsUnified
                      : (shortsFeed.custom ?? [])
              }
              initialIndex={shortsFeed.index}
              preloaded={shortsFeed.preloaded}
              onClose={() => {
                setShortsFeed(null);
                setRefreshKey((k) => k + 1);
              }}
              onDownload={(u, t) => void downloadRemote(u, t)}
              onReachEnd={() => {
                if (shortsFeed.mode === "feed" && hasSearchPlugin && !shortRecsLoading && !shortRecsLoadingMore) {
                  void loadShortRecommendations(true);
                } else if (shortsFeed.mode === "recs" && hasSearchPlugin && !recsLoading && !recsLoadingMore) {
                  void loadRecommendations(true);
                } else if (shortsFeed.mode === "search" && hasSearchPlugin && !remoteSearching && !remoteLoadingMore) {
                  void loadMoreRemoteSearch();
                }
              }}
            />
          ) : view === "extensions" && !playing ? (
            <ExtensionsPanel
              onPluginsChanged={reloadPlugins}
              onOpenSettings={() => setView("settings")}
            />
          ) : view === "settings" && !playing ? (
            <SettingsPanel
              theme={theme}
              onChangeTheme={setTheme}
              root={root}
              videos={videos}
              onChooseFolder={() => void chooseFolder()}
              onResetFolder={() => void resetFolder()}
              onRescan={() => setRefreshKey((k) => k + 1)}
              onDeleteVideo={(v) => void handleDeleteVideo(v)}
              onResetAll={() => void doReset()}
            />
          ) : view === "queue" && !playing ? (
            <QueuePanel videos={localWithMeta} onChanged={() => setRefreshKey((k) => k + 1)} />
          ) : playing ? (
            <Player
              path={playing.path}
              mediaKey={playing.mediaKey}
              sourceName={sourceLabel(playing.sourceId ?? "local")}
              uploader={playing.uploader}
              description={playing.description}
              tags={
                playing.tagsList && playing.tagsList.length > 0
                  ? playing.tagsList
                  : (playing.tagsText
                      ?.split(/[,\n]+/)
                      .map((s) => s.trim())
                      .filter(Boolean) ?? [])
              }
              uploadDate={playing.uploadDate}
              viewCount={playing.viewCount}
              likeCount={playing.likeCount}
              details={
                playing.sourceId && playing.sourceId !== "local"
                  ? playing.details
                  : { width: playing.width, height: playing.height }
              }
              videoCodec={playing.sourceId && playing.sourceId !== "local" ? null : playing.video_codec}
              fileSize={playing.size}
              fileExt={playing.ext}
              modifiedAt={playing.modified}
              audioSrc={playing.audioSrc}
              subtitles={playing.subtitles}
              subtitlePath={playing.subtitlePath}
              thumbnail={playing.thumbnail}
              onDownload={
                playing.sourceId && playing.sourceId !== "local" && playing.mediaKey
                  ? () => void downloadRemote(playing.mediaKey!, playing.name)
                  : undefined
              }
              onReloadStream={
                playing.sourceId && playing.sourceId !== "local" && playing.mediaKey
                  ? () => void playRemoteUrl(playing.mediaKey!, playing.name)
                  : undefined
              }
              title={playing.name}
              {...(() => {
                // Inside a playlist or series: its next entry (the next episode).
                // Otherwise online videos go on with their source's related videos.
                const inList = collection?.items ?? [];
                const at = inList.findIndex((i) => i.webpage_url === playing.mediaKey);
                const next =
                  at >= 0
                    ? inList.slice(at + 1).find((i) => i.media_kind !== "collection")
                    : playing.sourceId && playing.sourceId !== "local" && related?.key === playing.mediaKey
                      ? related?.items.find((i) => i.media_kind === "video")
                      : undefined;
                if (next) {
                  const label = next.episode ? `${t("coll.episode", { n: next.episode })} · ${next.title}` : next.title;
                  return { onNext: () => void playRemoteUrl(next.webpage_url, next.title), nextTitle: label };
                }
                return { onNext: nextVideo ? () => setPlaying(nextVideo) : undefined, nextTitle: nextVideo?.name };
              })()}
              onOpenChannel={
                playing.sourceId &&
                playing.sourceId !== "local" &&
                plugins.find((p) => p.id === playing.sourceId)?.capabilities.collections
                  ? (url) => openCollection(url, "channel", playing.uploader ?? "")
                  : undefined
              }
              belowInfo={
                related && related.key === playing.mediaKey && (related.loading || related.items.length > 0) ? (
                  <section className="player-related">
                    <h3 className="section-title">{t("player.related")}</h3>
                    {related.loading ? (
                      <div className="player-related-loading">
                        <RefreshIcon size={16} className="spin" />
                      </div>
                    ) : (
                      <VirtualGrid
                        className="grid"
                        cols={gridCols.video}
                        items={related.items}
                        render={(r) => (
                          <RemoteCard
                            key={r.webpage_url}
                            title={r.title}
                            subtitle={r.uploader ? `${r.plugin_name} · ${r.uploader}` : r.plugin_name}
                            thumbnail={r.thumbnail}
                            duration={r.duration}
                            isShort={r.media_kind === "short"}
                            details={r}
                            resolving={resolvingUrl === r.webpage_url}
                            canDownload
                            onPlay={() =>
                              r.media_kind === "collection"
                                ? openCollectionItem(r)
                                : void playRemoteUrl(r.webpage_url, r.title)
                            }
                            onDownload={() => void downloadRemote(r.webpage_url, r.title)}
                          />
                        )}
                      />
                    )}
                  </section>
                ) : undefined
              }
              onClose={() => {
                setPlaying(null);
                setRefreshKey((k) => k + 1);
              }}
            />
          ) : collection ? (
            <CollectionPage
              key={collection.url}
              view={collection}
              trail={collStack.slice(0, -1).map((c) => c.title).filter(Boolean)}
              cols={gridCols.video}
              resolvingUrl={resolvingUrl}
              onBack={() => {
                collectionReqRef.current += 1;
                setCollStack((stack) => stack.slice(0, -1));
              }}
              onLoadMore={() => void loadCollection(collection.url, collection.kind, "append")}
              onPlay={(r) => void playRemoteUrl(r.webpage_url, r.title)}
              onOpen={(r) => openCollectionItem(r, true)}
              onDownload={(r) => void downloadRemote(r.webpage_url, r.title)}
            />
          ) : view === "shorts" && !playing ? (
            <div className="shorts-page">
              {(localShorts.length > 0 || !hasSearchPlugin) && (
                <>
                  <div className="library-toolbar">
                    <h3 className="section-title">{t("lib.shortsLocal")}</h3>
                  </div>
                  {localShorts.length === 0 ? (
                    <div className="empty">
                      <p>{t("lib.shortsEmptyLocal")}</p>
                      <button className="btn accent" style={{ marginTop: 10 }} onClick={() => setView("extensions")}>
                        <PuzzleIcon size={14} />
                        <span>{t("lib.openMarketplace")}</span>
                      </button>
                    </div>
                  ) : (
                    <VirtualGrid
                      className="grid shorts-grid"
                      cols={gridCols.short}
                      estimateRowHeight={330}
                      items={localShorts}
                      render={(v, idx) => (
                        <Card
                          key={v.path}
                          item={v}
                          onPlay={() => setShortsFeed({ mode: "feed", index: idx })}
                          onMenu={(x, y) => setCtxMenu({ x, y, item: v })}
                        />
                      )}
                    />
                  )}
                </>
              )}
              {hasSearchPlugin && (
                <section
                  className="remote-section"
                  style={localShorts.length === 0 ? { marginTop: 0, paddingTop: 0, borderTop: "none" } : undefined}
                >
                  <div className="library-toolbar">
                    <h3 className="section-title">{t("lib.shortsRecs")}</h3>
                    <button
                      className="ghost-btn"
                      disabled={shortRecsLoading}
                      onClick={() => void loadShortRecommendations(false, true)}
                    >
                      <RefreshIcon size={14} className={shortRecsLoading ? "spin" : ""} />
                      <span>{shortRecsLoading ? "..." : t("lib.shortsRefresh")}</span>
                    </button>
                  </div>
                  {shortRecsLoading && <div className="empty">...</div>}
                  {!shortRecsLoading && shortRecs.length === 0 && (
                    <div className="discover-empty-card">
                      <SearchIcon size={24} />
                      <h3>{t("lib.shortsEmptyTitle")}</h3>
                      <p>{t("lib.shortsEmptyDesc")}</p>
                      <button
                        className="btn accent"
                        onClick={() => {
                          searchInputRef.current?.focus();
                          searchInputRef.current?.select();
                        }}
                      >
                        <SearchIcon size={14} />
                        <span>{t("lib.searchNow")}</span>
                      </button>
                    </div>
                  )}
                  {!shortRecsLoading && shortRecs.length > 0 && (() => {
                    const visibleShortRecs =
                      shortRecsHasMore && shortRecs.length >= gridCols.short
                        ? shortRecs.slice(0, Math.floor(shortRecs.length / gridCols.short) * gridCols.short)
                        : shortRecs;
                    return (
                      <>
                        <VirtualGrid
                          className="grid shorts-grid"
                          cols={gridCols.short}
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
                              onPlay={() =>
                                setShortsFeed({
                                  mode: "feed",
                                  index: localShorts.length + idx,
                                })
                              }
                              onDownload={() => void downloadRemote(r.webpage_url, r.title)}
                            />
                          )}
                        />
                        {shortRecsLoadingMore && (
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
          ) : remoteSearching || remoteError || remoteResults.length > 0 ? (
            null
          ) : loading ? (
            <div className="empty">{t("lib.scanning")}</div>
          ) : error ? (
            <div className="empty error">{t("err.prefix", { err: error })}</div>
          ) : shown.length === 0 ? (
            view === "home" && !query.trim() && hasSearchPlugin ? (
              continueList.length > 0 ? (
                <section className="continue-row">
                  <h3>{t("lib.continue")}</h3>
                  {continueRow}
                </section>
              ) : null
            ) : (
              <div className="empty">
                {view === "continue"
                  ? t("lib.emptyContinue")
                  : view === "history"
                    ? t("lib.emptyHistory")
                    : t("lib.emptyAll")}
              </div>
            )
          ) : (
            <>
              {view === "home" && continueList.length > 0 && (
                <section className="continue-row">
                  <h3>{t("lib.continue")}</h3>
                  {continueRow}
                </section>
              )}
              <div className="library-toolbar">
                <h3 className="section-title">
                  {view === "continue"
                    ? t("lib.continue")
                    : view === "all"
                      ? t("lib.all")
                      : view === "history"
                        ? t("lib.history")
                        : t("lib.recent")}
                </h3>
                {view === "history" ? (
                  <button
                    className="ghost-btn danger-btn-top"
                    onClick={async () => {
                      await clearHistory();
                      setHistory([]);
                    }}
                  >
                    <TrashIcon size={14} />
                    <span>{t("lib.clearHistory")}</span>
                  </button>
                ) : (
                  <div className="toolbar-controls">
                    <select value={filterBy} onChange={(e) => setFilterBy(e.target.value as FilterBy)}>
                      <option value="all">{t("lib.filterAll")}</option>
                      <option value="unwatched">{t("lib.filterUnwatched")}</option>
                      <option value="compressed">{t("lib.filterCompressed")}</option>
                    </select>
                    <select value={sortBy} onChange={(e) => setSortBy(e.target.value as SortBy)}>
                      <option value="recent">{t("lib.sortRecent")}</option>
                      <option value="name">{t("lib.sortName")}</option>
                      <option value="duration">{t("lib.sortDuration")}</option>
                    </select>
                  </div>
                )}
              </div>
              <VirtualGrid
                cols={gridCols.video}
                items={shown.slice(0, visibleLimit)}
                render={(v) => (
                  <Card
                    key={v.path}
                    item={v}
                    onPlay={() => openVideoItem(v)}
                    onMenu={(x, y) => setCtxMenu({ x, y, item: v })}
                  />
                )}
              />
            </>
          )}
          {!playing &&
            !shortsFeed &&
            view !== "extensions" &&
            view !== "settings" &&
            view !== "queue" &&
            query.trim() &&
            (hasSearchPlugin ||
              (hasAnyPlugin &&
                (query.trim().startsWith("http://") || query.trim().startsWith("https://")))) &&
            !remoteSearching &&
            remoteResults.length === 0 &&
            !remoteError && (
              <div style={{ marginTop: 14, display: "flex", justifyContent: "center" }}>
                <button
                  className="btn accent"
                  onClick={() => void handleSearchEnter()}
                >
                  <SearchIcon size={14} />
                  <span>
                    {query.trim().startsWith("http://") || query.trim().startsWith("https://")
                      ? t("lib.playUrlBtn")
                      : t("lib.searchOnlineBtn", { q: query.trim() })}
                  </span>
                </button>
              </div>
            )}
          {!playing &&
            !shortsFeed &&
            view !== "extensions" &&
            view !== "settings" &&
            view !== "queue" &&
            (remoteSearching || remoteError || remoteResults.length > 0) && (
              <section className="remote-section">
                <div className="library-toolbar">
                  <h3 className="section-title">{t("lib.treeTitle")}</h3>
                  <div className="toolbar-controls">
                    <button
                      className={`btn ${kindFilter === "all" ? "accent" : ""}`}
                      onClick={() => setKindFilter("all")}
                    >
                      {t("lib.filterAll")}
                    </button>
                    <button
                      className={`btn ${kindFilter === "video" ? "accent" : ""}`}
                      onClick={() => setKindFilter("video")}
                    >
                      {t("lib.treeLong")}
                    </button>
                    <button
                      className={`btn ${kindFilter === "short" ? "accent" : ""}`}
                      onClick={() => setKindFilter("short")}
                    >
                      {t("lib.treeShorts")}
                    </button>
                  </div>
                </div>
                {kindFilter === "all" && searchColls.q === remoteQueryRef.current && (
                  <CollectionShelf
                    title={t("lib.collectionsTitle")}
                    items={searchColls.items.filter((r) => matchesSource(r.plugin_id))}
                    loading={searchColls.loading}
                    onOpen={(r) => openCollectionItem(r)}
                  />
                )}
                {remoteSearching && <div className="empty">...</div>}
                {remoteError && <div className="empty error">{remoteError}</div>}
                {!remoteSearching && treeResults.length > 0 && (
                  <>
                    {(() => {
                      const renderVideoCard = (item: UnifiedMediaItem) => (
                        <RemoteCard
                          key={`${item.sourceId}:${item.key}`}
                          title={item.title}
                          subtitle={`${item.sourceName} · ${item.subtitle}`}
                          thumbnail={item.thumbnail}
                          duration={item.duration}
                          details={item.details}
                          resolving={resolvingUrl === item.key}
                          canDownload={item.capabilities.canDownload}
                          customThumb={item.rawLocal ? <Thumb item={item.rawLocal} /> : undefined}
                          onPlay={() =>
                            item.rawLocal
                              ? setPlaying(item.rawLocal)
                              : void playRemoteUrl(item.key, item.title)
                          }
                          onDownload={() => void downloadRemote(item.key, item.title)}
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
                          canDownload={item.capabilities.canDownload}
                          customThumb={item.rawLocal ? <Thumb item={item.rawLocal} /> : undefined}
                          onPlay={() => setShortsFeed({ mode: "search", index: globalIdx })}
                          onDownload={() => void downloadRemote(item.key, item.title)}
                        />
                      );

                      if (kindFilter === "video") {
                        const listV =
                          remoteHasMore && treeVideos.length >= gridCols.video
                            ? treeVideos.slice(0, Math.floor(treeVideos.length / gridCols.video) * gridCols.video)
                            : treeVideos;
                        return (
                          <VirtualGrid
                            className="grid"
                            cols={gridCols.video}
                            items={listV}
                            render={renderVideoCard}
                          />
                        );
                      }
                      if (kindFilter === "short") {
                        const listS =
                          remoteHasMore && treeShorts.length >= gridCols.short
                            ? treeShorts.slice(0, Math.floor(treeShorts.length / gridCols.short) * gridCols.short)
                            : treeShorts;
                        return (
                          <VirtualGrid
                            className="grid shorts-grid"
                            cols={gridCols.short}
                            estimateRowHeight={330}
                            items={listS}
                            render={(it, i) => renderShortCard(it, i)}
                          />
                        );
                      }

                      // Responsive YouTube-style interleaved layout:
                      // 2 full rows of videos (videoCols * 2) -> 1 single full row of Shorts (shortCols) — zero blank holes!
                      const VIDEOS_PER_BLOCK = gridCols.video * 2;
                      const SHORTS_PER_SHELF = gridCols.short;
                      const sections: ReactNode[] = [];
                      let vCursor = 0;
                      let sCursor = 0;
                      let blockIdx = 0;
                      while (vCursor < treeVideos.length || sCursor < treeShorts.length) {
                        const remainingV = treeVideos.length - vCursor;
                        const fullV = Math.floor(remainingV / gridCols.video) * gridCols.video;
                        const takeV =
                          remainingV >= VIDEOS_PER_BLOCK
                            ? VIDEOS_PER_BLOCK
                            : !remoteHasMore
                              ? remainingV
                              : fullV > 0
                                ? fullV
                                : sections.length === 0 && treeShorts.length < SHORTS_PER_SHELF
                                  ? remainingV
                                  : 0;
                        const vSlice = takeV > 0 ? treeVideos.slice(vCursor, vCursor + takeV) : [];
                        if (vSlice.length > 0) {
                          sections.push(
                            <VirtualGrid
                              key={`vblk-${blockIdx}`}
                              className="grid"
                              cols={gridCols.video}
                              style={blockIdx > 0 ? { marginTop: 22 } : undefined}
                              items={vSlice}
                              render={renderVideoCard}
                            />,
                          );
                          vCursor += vSlice.length;
                        }
                        const remainingS = treeShorts.length - sCursor;
                        const takeS =
                          remainingS >= SHORTS_PER_SHELF
                            ? SHORTS_PER_SHELF
                            : !remoteHasMore
                              ? remainingS
                              : 0;
                        const sSlice = takeS > 0 ? treeShorts.slice(sCursor, sCursor + takeS) : [];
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
                                cols={gridCols.short}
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

                    {remoteLoadingMore && (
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
            )}
          {!playing &&
            !shortsFeed &&
            view === "home" &&
            !query.trim() &&
            !hasSearchPlugin && (
              <section className="remote-section">
                <div className="discover-empty-card">
                  <PuzzleIcon size={26} />
                  <h3>{t("lib.expandTitle")}</h3>
                  <p>
                    {t("lib.expandDesc")}
                  </p>
                  <button
                    className="btn accent"
                    onClick={() => setView("extensions")}
                  >
                    <PuzzleIcon size={14} />
                    <span>{t("lib.openMarketplace")}</span>
                  </button>
                </div>
              </section>
            )}
          {!playing &&
            !shortsFeed &&
            view === "home" &&
            !query.trim() &&
            hasSearchPlugin &&
            sourceFilter !== "local" &&
            (recsLoading || recs.length > 0 ? (
              <section
                className="remote-section"
                style={shown.length === 0 && continueList.length === 0 ? { marginTop: 0, paddingTop: 0, borderTop: "none" } : undefined}
              >
                <div className="library-toolbar">
                  <h3 className="section-title">{t("lib.recsTitle")}</h3>
                  <button
                    className="ghost-btn"
                    disabled={recsLoading}
                    onClick={() => void loadRecommendations(false, true)}
                  >
                    <RefreshIcon size={14} className={recsLoading ? "spin" : ""} />
                    <span>{recsLoading ? "..." : t("lib.refreshRecs")}</span>
                  </button>
                </div>
                {hasCollectionSearch && (
                  <CollectionShelf
                    title={t("lib.collectionsTitle")}
                    items={collRecs.items.filter((r) => matchesSource(r.plugin_id))}
                    loading={collRecs.loading}
                    onOpen={(r) => openCollectionItem(r)}
                  />
                )}
                {(() => {
                  const visibleRecs = recs.filter((r) => matchesSource(r.plugin_id));
                  const recVideos = visibleRecs.filter((r) => r.media_kind !== "short");
                  const recShorts = visibleRecs.filter((r) => r.media_kind === "short");
                  const sections: ReactNode[] = [];
                  const layoutKey = `${gridCols.video}|${gridCols.short}|${sourceFilter}`;
                  const shownBlocks = recLayoutRef.current?.key === layoutKey ? recLayoutRef.current.blocks : [];
                  const blocks = planRecBlocks(
                    recVideos.length,
                    recShorts.length,
                    gridCols.video,
                    gridCols.short,
                    recsHasMore,
                    3,
                    shownBlocks,
                  );
                  recLayoutRef.current = { key: layoutKey, blocks };
                  for (const b of blocks) {
                    if (b.kind === "videos") {
                      const vSlice = recVideos.slice(b.start, b.start + b.count);
                    sections.push(
                      <VirtualGrid
                        key={`rv-${b.start}`}
                        className="grid"
                        cols={gridCols.video}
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
                            onPlay={() => void playRemoteUrl(r.webpage_url, r.title)}
                            onDownload={() => void downloadRemote(r.webpage_url, r.title)}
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
                          cols={gridCols.short}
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
                                setShortsFeed({
                                  mode: "recs",
                                  index: baseIdx + i,
                                })
                              }
                              onDownload={() => void downloadRemote(r.webpage_url, r.title)}
                            />
                          )}
                        />
                      </div>,
                    );
                    }
                  }
                  return sections;
                })()}
                {recsLoadingMore && (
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
                    onClick={() => {
                      searchInputRef.current?.focus();
                      searchInputRef.current?.select();
                    }}
                  >
                    <SearchIcon size={14} />
                    <span>{t("lib.searchNow")}</span>
                  </button>
                </div>
              </section>
            ))}
        </main>
      </div>

      {ctxMenu && (
        <div
          className="ctx-menu"
          style={{
            left: Math.min(ctxMenu.x, window.innerWidth - 220),
            top: Math.min(ctxMenu.y, window.innerHeight - 160),
          }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            onClick={async () => {
              const item = ctxMenu.item;
              const key = item.mediaKey ?? item.path;
              setCtxMenu(null);
              if (item.watched) {
                await clearProgress(key);
              } else {
                await markWatched(key, item.duration);
              }
              setRefreshKey((k) => k + 1);
            }}
          >
            {ctxMenu.item.watched ? <RotateCcwIcon size={15} /> : <CheckIcon size={15} />}
            <span>{ctxMenu.item.watched ? t("ctx.markUnwatched") : t("ctx.markWatched")}</span>
          </button>
          {ctxMenu.item.progress > 0 && !ctxMenu.item.watched && (
            <button
              onClick={async () => {
                const item = ctxMenu.item;
                const key = item.mediaKey ?? item.path;
                setCtxMenu(null);
                await clearProgress(key);
                setRefreshKey((k) => k + 1);
              }}
            >
              <TrashIcon size={15} />
              <span>{t("ctx.clearProgress")}</span>
            </button>
          )}
          {ctxMenu.item.sourceId && ctxMenu.item.sourceId !== "local" ? (
            <button
              onClick={() => {
                const item = ctxMenu.item;
                setCtxMenu(null);
                void downloadRemote(item.mediaKey ?? item.path, item.name);
              }}
            >
              <DownloadIcon size={15} />
              <span>{t("ctx.download")}</span>
            </button>
          ) : (
            <>
              <button
                onClick={() => {
                  const item = ctxMenu.item;
                  setCtxMenu(null);
                  setImportModal({ editItem: item });
                }}
              >
                <PlusIcon size={15} />
                <span>{t("ctx.editMeta")}</span>
              </button>
              {caps.reveal_in_folder && (
              <button
                onClick={() => {
                  const path = ctxMenu.item.path;
                  setCtxMenu(null);
                  void revealInFolder(path);
                }}
              >
                <FolderIcon size={15} />
                <span>{t("ctx.reveal")}</span>
              </button>
              )}
              {caps.trash && (
              <button
                className="ctx-danger"
                onClick={() => {
                  const item = ctxMenu.item;
                  setCtxMenu(null);
                  void handleDeleteVideo(item);
                }}
              >
                <TrashIcon size={15} />
                <span>{t("ctx.delete")}</span>
              </button>
              )}
            </>
          )}
        </div>
      )}

      {draggingOver && (
        <div className="drop-overlay">
          <div className="drop-card">
            <UploadCloudIcon size={44} />
            <div className="drop-title">{t("app.dropTitle")}</div>
            <div className="drop-sub">{t("app.dropSub")}</div>
          </div>
        </div>
      )}

      {importModal && (
        <ImportModal
          defaultRoot={root}
          initialPaths={importModal.paths}
          editItem={importModal.editItem}
          onClose={() => setImportModal(null)}
          onCompleted={(msg, imported) => {
            setImportModal(null);
            showToast(msg);
            setRefreshKey((k) => k + 1);
            if (imported.length > 0) {
              // Show the new files where they always appear, whatever their length.
              setPlaying(null);
              setQuery("");
              setFilterBy("all");
              setSortBy("recent");
              setSourceFilter("all");
              setView("all");
            }
          }}
        />
      )}

      {toast && <div className="app-toast">{toast}</div>}
      <ProgressDock />
      {update?.available && (update.required || updateOpen) && (
        <UpdateModal info={update} onClose={update.required ? undefined : () => setUpdateOpen(false)} />
      )}
    </div>
  );
}

function Card({
  item,
  onPlay,
  onMenu,
}: {
  item: VideoItem;
  onPlay: () => void;
  onMenu: (x: number, y: number) => void;
}) {
  const { t } = useI18n();
  const pct = Math.round(item.progress * 100);
  const isRemote = !!item.sourceId && item.sourceId !== "local";
  const details = isRemote ? item.details : { width: item.width, height: item.height };
  const watchedPct = pct >= 1 && !item.watched ? ` · ${t("card.watchedPct", { n: pct })}` : "";
  return (
    <div
      className="card"
      onClick={onPlay}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu(e.clientX, e.clientY);
      }}
      title={item.description || item.path}
    >
      <div className="thumb-wrap">
        <Thumb item={item} />
        <div className="thumb-play-hover" aria-hidden="true">
          <PlaySolidIcon size={22} />
        </div>
        {item.duration > 0 && <span className="dur-badge">{fmtDuration(item.duration)}</span>}
        {item.watched && (
          <span className="watched-badge">
            <CheckIcon size={11} /> {t("card.watched")}
          </span>
        )}
        {item.path.toLowerCase().endsWith(".annntube.mp4") && <span className="compressed-badge">AV1</span>}
        <ThumbBadges details={details} />
        {item.progress > 0 && !item.watched && (
          <div className="progress-track">
            <div className="progress-fill" style={{ width: `${pct}%` }} />
          </div>
        )}
      </div>
      <div className="card-meta">
        <CardTitle text={item.name} />
        {isRemote ? (
          <>
            <div className="card-sub">
              {item.uploader ? `${sourceLabel(item.sourceId!)} · ${item.uploader}` : sourceLabel(item.sourceId!)}
              <VerifiedMark details={details} />
            </div>
            <StatsLine details={details} />
            <div className="card-sub">
              {t("card.lastWatched", { date: fmtDate(item.modified) })}
              {watchedPct}
            </div>
          </>
        ) : (
          <div className="card-sub">
            {`${item.ext.toUpperCase()} · ${fmtSize(item.size)} · ${fmtDate(item.modified)}`}
            {watchedPct}
          </div>
        )}
      </div>
    </div>
  );
}
