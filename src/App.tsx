import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
// Use the plugin's `confirm` and await it: inside Tauri `window.confirm` is replaced
// by one that returns a Promise, which is always truthy, so `if (!confirm(...))`
// never stopped anything.
import { open } from "@tauri-apps/plugin-dialog";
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
import { CollectionPage } from "./components/CollectionPage";
import { ImportModal } from "./components/ImportModal";
import { RemoteCard } from "./components/RemoteCard";
import { detailsForStorage, pickDetails, setCardThumbnailRules, sourceLine, storedDetails } from "./mediaFormat";
import { ThemeDecor } from "./components/ThemeDecor";
import { askConfirm } from "./dialogs";
import { extensionThemes, recoverTheme, restoreTheme, syncExtensionTheme } from "./theme";
import { ONBOARDED_KEY, restorePrefs } from "./prefs";
import { NO_SUBTITLE } from "./subtitles";
import { syncSubtitleStyles } from "./subtitleStyle";
import { syncCaptionServices } from "./captions";
import { isErrorCode, LANG_KEY, useI18n } from "./i18n";
import { useCapabilities } from "./capabilities";
import {
  BookmarkIcon,
  EyeOffIcon,
  PuzzleIcon,
  RefreshIcon,
  SearchIcon,
  TrashIcon,
  UploadCloudIcon,
} from "./components/Icons";
import {
  autoUpdateExtensions,
  checkFfmpeg,
  clearHistory,
  deleteVideo,
  getAppPaths,
  getSetting,
  hideRecommendation,
  listHistory,
  listPlugins,
  listRemoteMedia,
  pluginDownload,
  pluginLinkKind,
  pluginRelated,
  pluginResolve,
  remoteProxyUrl,
  resetDatabase,
  scanVideos,
  setSetting,
  upsertMediaMeta,
  type LaterVideo,
} from "./api";
import {
  balancedSearchTree,
  fromLocalVideo,
  fromRemoteSearch,
  isShortLength,
  LONGEST_SHORT_SECONDS,
  setSourceNames,
  sourceLabel,
  searchText,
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
import { HomeFeed } from "./components/HomeFeed";
import type { CardMenuItem } from "./components/RemoteCard";
import { Card } from "./components/LibraryCard";
import { SearchResults } from "./components/SearchResults";
import { ShortsPage } from "./components/ShortsPage";
import { Tour } from "./components/Tour";
import { Welcome } from "./components/Welcome";
import { Sidebar, type View } from "./components/Sidebar";
import { TopBar } from "./components/TopBar";
import { VideoContextMenu } from "./components/VideoContextMenu";
import { useCollections } from "./hooks/useCollections";
import { useGridCols } from "./hooks/useGridCols";
import { useRecommendations, useShortRecommendations } from "./hooks/useRecommendations";
import { useRemoteSearch } from "./hooks/useRemoteSearch";
import { useSuggestions } from "./hooks/useSuggestions";
import { forgetSearches, rememberSearch } from "./recentSearches";
import { matcher } from "./textMatch";
import { useToast } from "./hooks/useToast";
import { useMiniWindow } from "./hooks/useMiniWindow";
import { useWindowFrame } from "./hooks/useWindowFrame";
import { useFollows } from "./hooks/useFollows";
import { useWatchLater } from "./hooks/useWatchLater";
import { FollowingPage } from "./components/FollowingPage";
import { PagedRow } from "./components/PagedRow";

/** A video as Watch later keeps it. */
const laterOf = (r: RemoteVideoItem): LaterVideo => ({
  uri: r.webpage_url,
  source_id: r.plugin_id,
  title: r.title,
  thumbnail: r.thumbnail,
  duration: r.duration,
  media_kind: r.media_kind,
  details: detailsForStorage(r),
});
const laterOfItem = (v: VideoItem): LaterVideo => ({
  uri: v.mediaKey ?? v.path,
  source_id: v.sourceId ?? "local",
  title: v.name,
  thumbnail: v.thumbnail,
  duration: v.duration,
  details: detailsForStorage({ ...v.details, uploader: v.uploader }),
});

/** A saved online video as the library's cards show one. */
const savedAsVideo = (m: RemoteMediaMeta): VideoItem => {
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
};

type SortBy = "recent" | "name" | "duration";
type FilterBy = "all" | "unwatched" | "compressed";

/** Names in the system's order, "Ep 2" before "Ep 10". */
const nameOrder = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
const byName = (a: { name: string }, b: { name: string }) => nameOrder.compare(a.name, b.name);

export default function App() {
  const { setLang, t, registerLocale, syncLocales } = useI18n();
  const update = useAppUpdate();
  const [updateOpen, setUpdateOpen] = useState(false);
  const caps = useCapabilities();
  const { toast, showToast } = useToast();
  /** A failure, shown long enough to read. */
  const showError = (msg: string) => showToast(msg, 7000);
  useEffect(() => {
    if (localStorage.getItem(LANG_KEY)) return;
    void getSetting(LANG_KEY)
      .then(async (v) => {
        if (v === "vi" || v === "en") {
          setLang(v);
        } else if (v) {
          // A language pack's texts went with the storage: take them again.
          const pack = (await listPlugins()).find((p) => p.locale_code === v);
          if (pack?.locale_name && pack.locale_dict) {
            registerLocale(v, pack.locale_name, pack.locale_dict);
            setLang(v);
          }
        }
      })
      .catch(() => undefined);
  }, [setLang, registerLocale]);
  const [root, setRoot] = useState<string>("");
  const [videos, setVideos] = useState<VideoItem[]>([]);
  const [loading, setLoading] = useState(true);
  const scannedRoot = useRef("");
  const [error, setError] = useState<string>("");
  const [query, setQuery] = useState("");
  const [view, setView] = useState<View>("home");
  const [sidebarOpen, setSidebarOpen] = useState(() =>
    typeof window !== "undefined" ? window.innerWidth > 720 : true,
  );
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
  /** The player is small in the corner while the user looks around the app. */
  const [docked, setDocked] = useState(false);
  const watching = !!playing && !docked;
  /** What plays right now, for work that outlasts the render it began in. */
  const nowRef = useRef({ playing, docked });
  nowRef.current = { playing, docked };
  /** A new user is welcomed, then shown around if they want to be. */
  const [intro, setIntro] = useState<"none" | "welcome" | "tour">("none");
  useEffect(() => {
    void Promise.all([getSetting(ONBOARDED_KEY), listPlugins(), listHistory()])
      .then(([seen, installed, watched]) => {
        if (seen) return;
        // Someone who used the app before it had a welcome knows it already.
        if (installed.some((p) => p.id !== "local") || watched.length > 0) {
          void setSetting(ONBOARDED_KEY, "1").catch(() => undefined);
        } else {
          setIntro("welcome");
        }
      })
      .catch(() => undefined);
  }, []);
  const leaveWelcome = (next: "none" | "tour") => {
    void setSetting(ONBOARDED_KEY, "1").catch(() => undefined);
    setIntro(next);
  };
  const miniWindow = useMiniWindow(!!playing || !!shortsFeed, showError);
  const mini = caps.window_controls ? miniWindow : undefined;
  const [importModal, setImportModal] = useState<{ paths?: string[]; editItem?: VideoItem | null } | null>(null);
  // The small window has no room to choose the title of files dropped on it.
  const leaveMini = miniWindow.leave;
  useEffect(() => {
    if (importModal) void leaveMini();
  }, [importModal, leaveMini]);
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
  const [ffmpegMissing, setFfmpegMissing] = useState(false);
  const [visibleLimit, setVisibleLimit] = useState(60);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const mainRef = useRef<HTMLElement>(null);
  const gridCols = useGridCols(mainRef);
  const resolveReqRef = useRef(0);
  /** Who the video being looked up is for: the user, who chose it, or the open
   * player, for its next video or a fresh link. */
  const resolveForRef = useRef<"user" | "player" | null>(null);
  const [refreshKey, setRefreshKey] = useState(0);
  const [plugins, setPlugins] = useState<PluginInfo[]>([]);
  /** The channel, playlist or series the video was opened from: it goes on to
   * the next one there even after that page is closed. */
  const playedFromRef = useRef<RemoteVideoItem[]>([]);
  /** Watch later as it was when a video was opened from there: one goes on to
   * the next. */
  const laterFromRef = useRef<VideoItem[]>([]);
  // Videos to watch after the online video playing, from its source.
  const [related, setRelated] = useState<{ key: string; items: RemoteVideoItem[]; loading: boolean } | null>(null);
  const [resolvingUrl, setResolvingUrl] = useState("");
  const [kindFilter, setKindFilter] = useState<"all" | MediaKind>("all");
  /** "all", "local" or a source plugin id. */
  const [sourceFilter, setSourceFilter] = useState<string>("all");
  const checkAutoLoadRef = useRef<() => void>(() => {});

  const [searchFocused, setSearchFocused] = useState(false);
  const { maximized, draggingOver } = useWindowFrame((paths) => setImportModal({ paths }));

  useEffect(() => {
    if (view === "queue" && !caps.compress) setView("home");
  }, [view, caps.compress]);

  // Set during render, before the cards below read them.
  useMemo(() => {
    setCardThumbnailRules(plugins.flatMap((p) => p.card_thumbnail_rules ?? []));
    setSourceNames(plugins);
  }, [plugins]);

  /** How many times each source's account was signed in or out in this run. */
  const [accountChanges, setAccountChanges] = useState<Record<string, number>>({});
  const reloadPlugins = useCallback(() => {
    void listPlugins()
      .then((list) => {
        setPlugins(list);
        syncExtensionTheme(list);
        syncSubtitleStyles(list);
        syncCaptionServices(list);
        syncLocales(list);
      })
      .catch(() => undefined);
  }, [syncLocales]);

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
  }, [reloadPlugins]);

  useEffect(() => {
    reloadPlugins();
    // Progress, completion and cancel are shown in the corner (ProgressDock);
    // errors by downloadRemote, with the reason.
    const unlisten = listen<DownloadEvent>("download://update", (ev) => {
      if (ev.payload.status === "done") setRefreshKey((k) => k + 1);
    });
    const unlistenAccounts = listen<{ id: string }>("account://changed", ({ payload: { id } }) =>
      setAccountChanges((prev) => ({ ...prev, [id]: (prev[id] ?? 0) + 1 })),
    );
    return () => {
      void unlisten.then((fn) => fn());
      void unlistenAccounts.then((fn) => fn());
    };
  }, [reloadPlugins]);

  const hasSearchPlugin = plugins.some((p) => p.id !== "local" && p.enabled && p.capabilities.search);
  const hasAnyPlugin = plugins.some((p) => p.id !== "local" && p.enabled);
  const hasCollectionSearch = plugins.some(
    (p) => p.id !== "local" && p.enabled && p.capabilities.collection_search,
  );
  const {
    collStack,
    setCollStack,
    collection,
    collRecs,
    searchColls,
    loadCollectionShelf,
    forgetHomeShelf,
    loadCollection,
    closeCollection,
  } = useCollections(hasCollectionSearch);
  const {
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
  } = useRemoteSearch(hasSearchPlugin, (q, source) => void loadCollectionShelf(q, 0, source));

  const sourceOptions = useMemo(
    () => plugins.filter((p) => p.id !== "local" && p.enabled && p.kind === "source"),
    [plugins],
  );
  const matchesSource = (id: string | undefined) =>
    sourceFilter === "all" || (id ?? "local") === sourceFilter;
  // The user's own videos have no feed: the one there was stays for later.
  const recSource = sourceFilter === "all" || sourceFilter === "local" ? null : sourceFilter;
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

  /** Drops a video still being looked up: it must not open over what the user
   * chose since. */
  const cancelResolve = () => {
    resolveReqRef.current += 1;
    resolveForRef.current = null;
    setResolvingUrl("");
  };
  /** Closes the player and the Shorts player. */
  const closeMedia = () => {
    cancelResolve();
    if (playing || shortsFeed) setRefreshKey((k) => k + 1);
    setPlaying(null);
    setShortsFeed(null);
  };
  /** Makes way for a page: Shorts close, a video goes on in the corner. */
  const leaveMedia = () => {
    if (!playing) {
      closeMedia();
      return;
    }
    if (resolveForRef.current !== "player") cancelResolve();
    setShortsFeed(null);
    if (docked) return;
    setRefreshKey((k) => k + 1);
    setDocked(true);
  };
  const playLocal = (v: VideoItem) => {
    laterFromRef.current = [];
    cancelResolve();
    setDocked(false);
    setPlaying(v);
  };
  const openShorts = (feed: NonNullable<typeof shortsFeed>) => {
    cancelResolve();
    setPlaying(null);
    setShortsFeed(feed);
  };

  const openVideoItem = (v: VideoItem) => {
    const isShort =
      (!!v.sourceId && shortOnlyPlugins.has(v.sourceId) && v.duration <= LONGEST_SHORT_SECONDS) ||
      isShortLength(v.sourceId, v.duration);
    if (isShort) {
      const idx = allShortsFeed.findIndex((s) => s.key === (v.mediaKey ?? v.path));
      if (idx >= 0) {
        openShorts({ mode: "feed", index: idx });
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
        openShorts({ mode: "single", custom: [single], index: 0 });
      }
      return;
    }
    if (v.sourceId && v.sourceId !== "local") {
      void playRemoteUrl(v.mediaKey ?? v.path, v.name);
    } else {
      playLocal(v);
    }
  };

  const {
    recs,
    dropRecommendations,
    recsLoading,
    recsLoadingMore,
    recsHasMore,
    recsBusyRef,
    recsHasMoreRef,
    recLayoutRef,
    loadRecommendations,
  } = useRecommendations(hasSearchPlugin, recSource, Math.max(9, Math.min(18, gridCols.video * 3)), (seed) =>
    void loadCollectionShelf(null, seed),
  );
  const {
    shortRecs,
    dropShortRecommendations,
    shortRecsLoading,
    shortRecsLoadingMore,
    shortRecsHasMore,
    shortRecsBusyRef,
    shortRecsHasMoreRef,
    loadShortRecommendations,
  } = useShortRecommendations(hasSearchPlugin);

  // A source was turned on or off, installed or removed: the feeds came from
  // the sources before, so they are made again, the page in view at once and
  // the other when it is next opened.
  // So are they when the user signs in or out of one with a feed of their own.
  const sourceKey = sourceOptions
    .map((p) => (p.capabilities.feed_login ? `${p.id}:${accountChanges[p.id] ?? 0}` : p.id))
    .sort()
    .join(",");
  const lastSourceKey = useRef(sourceKey);
  useEffect(() => {
    if (lastSourceKey.current === sourceKey) return;
    // Not when the list of sources has just been read, as the app opens.
    if (lastSourceKey.current) forgetHomeShelf();
    lastSourceKey.current = sourceKey;
    if (view === "home") void loadRecommendations(false, true);
    else dropRecommendations(() => true);
    if (view === "shorts") void loadShortRecommendations(false, true);
    else dropShortRecommendations(() => true);
    // Only when the sources change; a page opened later loads its own feed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sourceKey]);

  // Choosing a source asks only it: sorting its videos out of everybody's
  // took page after page.
  const lastRecSource = useRef(recSource);
  useEffect(() => {
    if (sourceFilter === "local" || lastRecSource.current === recSource) return;
    lastRecSource.current = recSource;
    if (view === "home") void loadRecommendations(false, true);
    else dropRecommendations(() => true);
    // Only when another source is chosen.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sourceFilter]);

  // A search goes on with the source chosen, without waiting for the others.
  useEffect(() => {
    if (sourceFilter !== "local") searchSource(recSource);
    // Only when another source is chosen.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sourceFilter]);

  const watchLater = useWatchLater(refreshKey, showToast, showError);
  const follows = useFollows(view === "following", sourceKey, showToast, showError);
  const laterMenu = (v: LaterVideo): CardMenuItem => {
    const on = watchLater.has(v.uri);
    return {
      label: t(on ? "later.remove" : "later.add"),
      icon: <BookmarkIcon size={15} filled={on} />,
      onClick: () => watchLater.toggle(v),
    };
  };
  const onlineMenu = (r: RemoteVideoItem) => (r.media_kind === "collection" ? [] : [laterMenu(laterOf(r))]);

  /** Not interested: leaves the video, or its channel, out of recommendations
   * from now on, and takes it off the feeds at once. */
  const notInterested = async (r: RemoteVideoItem, what: "video" | "channel") => {
    const channel = (r.uploader ?? "").trim();
    try {
      if (what === "video") {
        await hideRecommendation("video", r.plugin_id, r.webpage_url, r.title);
      } else {
        await hideRecommendation("channel", r.plugin_id, channel, channel);
      }
    } catch (e) {
      showError(String(e));
      return;
    }
    const drop = (x: RemoteVideoItem) =>
      what === "video"
        ? x.webpage_url === r.webpage_url
        : x.plugin_id === r.plugin_id && (x.uploader ?? "").trim().toLowerCase() === channel.toLowerCase();
    dropRecommendations(drop);
    dropShortRecommendations(drop);
    showToast(what === "video" ? t("rec.hiddenVideo") : t("rec.hiddenChannel", { name: channel }));
  };
  const recMenu = (r: RemoteVideoItem): CardMenuItem[] => [
    ...onlineMenu(r),
    { label: t("rec.notInterested"), icon: <EyeOffIcon size={15} />, onClick: () => void notInterested(r, "video") },
    ...(r.uploader?.trim()
      ? [
          {
            label: t("rec.hideChannel", { name: r.uploader.trim() }),
            icon: <EyeOffIcon size={15} />,
            onClick: () => void notInterested(r, "channel"),
          },
        ]
      : []),
  ];

  useEffect(() => {
    if (view === "home" && hasSearchPlugin && recs.length === 0 && !recsLoading) {
      void loadRecommendations();
    }
    if (view === "shorts" && hasSearchPlugin && shortRecs.length === 0 && !shortRecsLoading) {
      void loadShortRecommendations();
    }
    // Only on opening the page: an empty answer must not be asked again at once.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view, hasSearchPlugin]);

  const openCollection = (url: string, kind: CollectionKind | null, title = "", inside = false) => {
    leaveMedia();
    void loadCollection(url, kind, inside ? "push" : "replace", title);
  };
  const openCollectionItem = (r: RemoteVideoItem, inside = false) =>
    openCollection(r.webpage_url, r.collection_kind ?? null, r.title, inside);

  /** Plays an online video; false when it could not be opened. One the player
   * asks for itself (`forPlayer`) leaves it at the size it has. */
  const playRemoteUrl = async (url: string, fallbackTitle?: string, forPlayer = false): Promise<boolean> => {
    if (!forPlayer) laterFromRef.current = [];
    // What plays in the corner does not get in the way of the user's choice.
    if (forPlayer && resolveForRef.current === "user") return false;
    if (!forPlayer && docked && playing?.mediaKey === url) {
      // It is in the corner already.
      cancelResolve();
      setDocked(false);
      return true;
    }
    // A channel or playlist link opens as a list, when its extension says so.
    const reqId = ++resolveReqRef.current;
    resolveForRef.current = forPlayer ? "player" : "user";
    // What the player goes on to is a video.
    const linkKind = forPlayer ? null : await pluginLinkKind(url).catch(() => null);
    if (reqId !== resolveReqRef.current) return true;
    if (linkKind) {
      resolveForRef.current = null;
      openCollection(url, linkKind);
      return true;
    }
    setResolvingUrl(url);
    showToast(t("app.toastResolving"));
    try {
      // pluginResolve installs the engine first when it is missing, with its
      // progress in the corner.
      const info = await pluginResolve(url);
      if (reqId !== resolveReqRef.current) return true;
      // Decided by the backend from the source's extension (see classify_media_kind).
      const isShort = info.media_kind
        ? info.media_kind === "short"
        : shortOnlyPlugins.has(info.plugin_id) || isShortLength(info.plugin_id, info.duration);
      // From the corner a short one does not take the page over either.
      if (isShort && !(forPlayer && nowRef.current.docked)) {
        // Hand the resolved streams over, so the Shorts player starts at once.
        const src = await remoteProxyUrl(info.stream_url, info.referer, info.user_agent, info.stream_session);
        const audioSrc = info.audio_url
          ? await remoteProxyUrl(info.audio_url, info.referer, info.user_agent, info.stream_session)
          : undefined;
        if (reqId !== resolveReqRef.current) return true;
        void upsertMediaMeta(
          info.webpage_url,
          info.plugin_id,
          info.title || fallbackTitle || t("shorts.one"),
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
          title: info.title || fallbackTitle || t("shorts.one"),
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
        return true;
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
      if (reqId !== resolveReqRef.current) return true;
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
      if (!forPlayer) {
        setDocked(false);
        // A link can be pasted while Shorts are open.
        setShortsFeed(null);
        // Its own list, if it is in the one open, is noted when it shows.
        playedFromRef.current = [];
      }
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
      return true;
    } catch (e) {
      if (reqId !== resolveReqRef.current) return true;
      showError(t("app.toastPlayErr", { err: String(e) }));
      return false;
    } finally {
      if (reqId === resolveReqRef.current) {
        setResolvingUrl("");
        resolveForRef.current = null;
      }
    }
  };

  const downloadRemote = async (url: string, title?: string) => {
    if (!root) {
      showError(t("app.toastNoRoot"));
      return;
    }
    try {
      await pluginDownload(url, root, title);
    } catch (e) {
      // A cancel already has its own toast.
      if (!isErrorCode(e, "download.cancelled")) showError(String(e));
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
    rememberSearch(q);
    // Results show on the page behind what plays or is open; from a page
    // without them, go Home.
    leaveMedia();
    setCollStack([]);
    if (view === "extensions" || view === "settings" || view === "queue") setView("home");
    // The user's own videos are found as the query is typed.
    if (sourceFilter === "local") clearRemoteSearch();
    else if (hasSearchPlugin) await searchOnline(q, recSource);
  };

  // A link pasted anywhere but into a text box opens, as from the search box.
  const pasteRef = useRef<(link: string) => void>(() => {});
  pasteRef.current = (link) => void handleSearchEnter(link);
  useEffect(() => {
    const onPaste = (e: ClipboardEvent) => {
      if ((e.target as Element | null)?.closest?.("input, textarea, [contenteditable]")) return;
      // Not behind a dialog that waits for an answer.
      if (document.querySelector("[aria-modal='true']")) return;
      const link = e.clipboardData?.getData("text").trim() ?? "";
      if (/^https?:\/\/\S+$/.test(link)) pasteRef.current(link);
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, []);

  // A page opens at its top, and is where it was left after a video or a list
  // opened from it.
  const pageKey = watching ? `watch:${playing.mediaKey ?? playing.path}` : shortsFeed ? "shorts-player" : (collection?.url ?? view);
  const placesRef = useRef({ page: pageKey, tops: new Map<string, number>() });
  useLayoutEffect(() => {
    const places = placesRef.current;
    if (places.page === pageKey) return;
    places.page = pageKey;
    mainRef.current?.scrollTo({ top: places.tops.get(pageKey) ?? 0 });
  }, [pageKey]);

  useEffect(() => {
    setVisibleLimit(60);
  }, [view, query, sortBy, filterBy, root]);

  useEffect(restoreTheme, []);

  useEffect(() => {
    void checkFfmpeg().then((ok) => setFfmpegMissing(!ok)).catch(() => undefined);
    restorePrefs();
    void recoverTheme().then((found) => found && reloadPlugins()).catch(() => undefined);
    (async () => {
      try {
        const saved = await getSetting("library_root");
        const paths = await getAppPaths();
        setRoot(saved || paths.default_root);
      } catch (e) {
        setError(String(e));
        setLoading(false);
      }
    })();
  }, [reloadPlugins]);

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
      // Looking through the same folder again keeps its videos on screen.
      if (scannedRoot.current !== root) {
        scannedRoot.current = root;
        setVideos([]);
        setLoading(true);
      }
      setError("");
      try {
        const list = await scanVideos(root);
        if (alive) setVideos(list);
      } catch (e) {
        if (!alive) return;
        setError(String(e));
        setVideos([]);
      } finally {
        if (alive) setLoading(false);
      }
    })();
    return () => {
      alive = false;
    };
  }, [root, refreshKey]);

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
        subtitlePath: m.subtitle_path === NO_SUBTITLE ? undefined : (m.subtitle_path ?? autoSub),
      };
    });
  }, [videos, remoteMedia]);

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
    const fits = matcher(query);
    const list = localWithMeta.filter((v) => {
      if (!fits(searchText(v))) return false;
      if (filterBy === "unwatched" && v.watched) return false;
      if (filterBy === "compressed" && !v.path.toLowerCase().endsWith(".annntube.mp4")) return false;
      return true;
    });
    const sorted = [...list];
    if (sortBy === "name") {
      sorted.sort(byName);
    } else if (sortBy === "duration") {
      sorted.sort((a, b) => b.duration - a.duration);
    } else {
      sorted.sort((a, b) => b.modified - a.modified);
    }
    return sorted;
  }, [localWithMeta, query, sortBy, filterBy]);

  const localShorts = useMemo(
    () => filtered.filter((v) => isShortLength("local", v.duration)),
    [filtered],
  );
  const localLongVideos = useMemo(
    () => filtered.filter((v) => !isShortLength("local", v.duration)),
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
    // From the whole library: a search or a filter only changes what is listed.
    const ordered = localWithMeta.filter((v) => !isShortLength("local", v.duration)).sort(byName);
    const idx = ordered.findIndex((v) => v.path === playing.path);
    return idx >= 0 && idx + 1 < ordered.length ? ordered[idx + 1] : null;
  }, [playing, localWithMeta]);

  const remoteAsVideos = useMemo<VideoItem[]>(
    () =>
      remoteMedia
        .filter((m) => m.source_id !== "local")
        .map(savedAsVideo),
    [remoteMedia],
  );

  const suggestedVideos = useMemo(
    () => [...localWithMeta, ...remoteAsVideos].filter((v) => sourceFilter === "all" || (v.sourceId ?? "local") === sourceFilter),
    [localWithMeta, remoteAsVideos, sourceFilter],
  );
  const suggesting = plugins.some(
    (p) => p.enabled && p.capabilities.suggest && (recSource === null || p.id === recSource),
  );
  const suggestions = useSuggestions(
    searchFocused,
    query,
    suggesting && sourceFilter !== "local" ? recSource : undefined,
    suggestedVideos,
  );

  const continueList = useMemo(() => {
    const fits = matcher(query);
    const remoteCont = remoteAsVideos.filter((v) => v.progress > 0 && !v.watched && fits(v.name));
    const localCont = filtered.filter((v) => v.progress > 0 && !v.watched);
    // Watched last first; a library video's `modified` is when its file was made.
    const at = (v: VideoItem) => v.watched_at ?? v.modified;
    return [...localCont, ...remoteCont]
      .filter((v) => sourceFilter === "all" || (v.sourceId ?? "local") === sourceFilter)
      .sort((a, b) => at(b) - at(a));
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

  // A pasted link is there to be opened, not to look for in these lists.
  const listQuery = /^https?:\/\//i.test(query.trim()) ? "" : query.trim().toLowerCase();
  const laterList = useMemo(() => {
    const byPath = new Map(localWithMeta.map((v) => [v.path, v]));
    return watchLater.videos
      .map((m) => (m.source_id === "local" ? byPath.get(m.uri) : savedAsVideo(m)))
      .filter((v): v is VideoItem => !!v && (!listQuery || v.name.toLowerCase().includes(listQuery)))
      .filter((v) => sourceFilter === "all" || (v.sourceId ?? "local") === sourceFilter);
  }, [watchLater.videos, localWithMeta, listQuery, sourceFilter]);

  // Home with sources: online videos fill it, not the library.
  const onlineHome = view === "home" && !query.trim() && hasSearchPlugin;

  // "All Videos" lists the whole local library, short clips included; Home keeps
  // shorts in their own shelf.
  const shown =
    view === "continue"
      ? continueList
      : view === "history"
        ? historyList
        : view === "later"
          ? laterList
          : view === "shorts"
          ? localShorts
          : view === "all"
            ? filtered
            : showLocal
              ? localLongVideos
              : [];

  checkAutoLoadRef.current = () => {
    const el = mainRef.current;
    if (!el || watching || shortsFeed) return;
    if (view === "extensions" || view === "settings" || view === "queue") return;
    const distToBottom = el.scrollHeight - (el.scrollTop + el.clientHeight);
    if (distToBottom > 1100) return;

    // 1) Active online search results
    if (sourceFilter !== "local" && remoteResults.length > 0 && !remoteSearching && remoteHasMoreRef.current && !remoteBusyRef.current) {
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
    const onScroll = () => {
      placesRef.current.tops.set(placesRef.current.page, el.scrollTop);
      checkAutoLoadRef.current();
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => el.removeEventListener("scroll", onScroll);
  }, []);

  useEffect(() => {
    const id = window.requestAnimationFrame(() => checkAutoLoadRef.current());
    return () => window.cancelAnimationFrame(id);
  }, [
    view,
    watching,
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

  const focusSearch = () => {
    searchInputRef.current?.focus();
    searchInputRef.current?.select();
  };

  /** Opens one of the sidebar's pages, closing what is open; a video goes on
   * in the corner. */
  const navigate = (v: View) => {
    placesRef.current.tops.clear();
    leaveMedia();
    setCollStack([]);
    // A finished search would go on covering the page.
    if (remoteQueryRef.current) {
      setQuery("");
      clearRemoteSearch();
    }
    setFilterBy("all");
    setView(v);
  };

  const isFiltered = !!query.trim() || filterBy !== "all" || sourceFilter !== "all";
  const clearFilters = () => {
    setQuery("");
    clearRemoteSearch();
    setFilterBy("all");
    setSourceFilter("all");
  };

  /** Closes the player and waits until it has let go of its file and saved the
   * place reached. */
  const closePlayer = async () => {
    setPlaying(null);
    await new Promise((r) => setTimeout(r, 400));
  };

  const handleDeleteVideo = async (item: VideoItem) => {
    if (!(await askConfirm(t("app.confirmDelete", { name: item.name })))) return;
    try {
      // Asked now: another may have started while the question was open.
      if (nowRef.current.playing?.path === item.path) {
        // Windows cannot move a file that is still open.
        await closePlayer();
      }
      await deleteVideo(item.path);
      if (watchLater.has(item.path)) await watchLater.remove([item.path]);
      setRefreshKey((k) => k + 1);
      showToast(t("app.toastDeleted", { name: item.name }));
    } catch (e) {
      showError(String(e));
    }
  };

  const chooseFolder = async () => {
    try {
      const picked = await open({ directory: true, multiple: false });
      if (typeof picked !== "string" || !picked) return;
      await setSetting("library_root", picked);
      closeMedia();
      setRoot(picked);
    } catch (e) {
      showError(String(e));
    }
  };

  const resetFolder = async () => {
    try {
      const paths = await getAppPaths();
      await setSetting("library_root", paths.default_root);
      closeMedia();
      setRoot(paths.default_root);
    } catch (e) {
      showError(String(e));
    }
  };

  const doReset = async () => {
    if (!(await askConfirm(t("app.confirmReset")))) return;
    try {
      // First, or it would save its place into the emptied database.
      cancelResolve();
      if (nowRef.current.playing) await closePlayer();
      await resetDatabase();
      forgetSearches();
      setRefreshKey((k) => k + 1);
    } catch (e) {
      showError(t("app.resetFailed", { err: String(e) }));
    }
  };

  return (
    <div className={`app${maximized ? " is-max" : ""}`}>
      <ThemeDecor paused={watching || !!shortsFeed} />
      <TopBar
        sidebarOpen={sidebarOpen}
        onToggleSidebar={() => setSidebarOpen((o) => !o)}
        onHome={() => navigate("home")}
        search={{
          query,
          onQueryChange: setQuery,
          onClearResults: clearRemoteSearch,
          onSearch: (q) => void handleSearchEnter(q),
          onOpenVideo: openVideoItem,
          open: searchFocused,
          onOpen: setSearchFocused,
          suggestions,
          inputRef: searchInputRef,
          searchesOnline: hasAnyPlugin,
        }}
        windowControls={caps.window_controls}
        maximized={maximized}
      />

      <div className="body">
        <Sidebar
          open={sidebarOpen}
          onClose={() => setSidebarOpen(false)}
          view={view}
          onNavigate={navigate}
          showQueue={caps.compress}
          update={update}
          onOpenUpdate={() => setUpdateOpen(true)}
          onAddVideos={() => setImportModal({ paths: [] })}
          onRescan={() => setRefreshKey((k) => k + 1)}
          scanning={loading}
          newVideos={follows.waiting}
        />

        <main ref={mainRef} className={playing && docked ? "main has-dock" : "main"}>
          {ffmpegMissing && caps.desktop && (
            <div className="warn-banner">
              <span>{t("app.ffmpegMissing")}</span>
              <button onClick={() => setFfmpegMissing(false)}>{t("app.close")}</button>
            </div>
          )}
          {!watching &&
            !shortsFeed &&
            ["home", "following", "continue", "later", "history"].includes(view) &&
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
          {/* One place for both sizes, so going between them does not stop it. */}
          {playing && !shortsFeed && (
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
                  ? () => playRemoteUrl(playing.mediaKey!, playing.name, true)
                  : undefined
              }
              title={playing.name}
              {...(() => {
                // Inside a playlist or series: its next entry (the next episode).
                // Otherwise online videos go on with their source's related videos.
                const key = playing.mediaKey ?? playing.path;
                const saved = laterFromRef.current;
                const place = saved.findIndex((v) => (v.mediaKey ?? v.path) === key);
                const nextSaved = place >= 0 ? saved[place + 1] : undefined;
                if (nextSaved) {
                  const { sourceId, mediaKey, path, name } = nextSaved;
                  const online = !!sourceId && sourceId !== "local";
                  return {
                    onNext: () => (online ? void playRemoteUrl(mediaKey ?? path, name, true) : setPlaying(nextSaved)),
                    nextTitle: name,
                  };
                }
                const isPlaying = (i: RemoteVideoItem) => i.webpage_url === playing.mediaKey;
                const open = collection?.items.some(isPlaying) ? collection : null;
                if (open) playedFromRef.current = open.items;
                const inList = playedFromRef.current;
                const at = inList.findIndex(isPlaying);
                const next =
                  at >= 0
                    ? inList.slice(at + 1).find((i) => i.media_kind !== "collection")
                    : playing.sourceId && playing.sourceId !== "local" && related?.key === playing.mediaKey
                      ? related?.items.find((i) => i.media_kind === "video")
                      : undefined;
                if (next) {
                  const label = next.episode ? `${t("coll.episode", { n: next.episode })} · ${next.title}` : next.title;
                  return { onNext: () => void playRemoteUrl(next.webpage_url, next.title, true), nextTitle: label };
                }
                // The last entry loaded of a list that goes on: its next page.
                if (open?.hasMore && !open.loading) {
                  const { url, kind } = open;
                  const loaded = new Set(inList.map((i) => i.webpage_url));
                  return {
                    onNext: () =>
                      void loadCollection(url, kind, "append").then((page) => {
                        // Closed, or another one chosen, while the page loaded.
                        if (nowRef.current.playing?.mediaKey !== playing.mediaKey) return;
                        const n = page.find((i) => i.media_kind !== "collection" && !loaded.has(i.webpage_url));
                        if (n) void playRemoteUrl(n.webpage_url, n.title, true);
                      }),
                    nextTitle: t("coll.nextOnNextPage"),
                  };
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
              later={{
                on: watchLater.has(playing.mediaKey ?? playing.path),
                toggle: () => watchLater.toggle(laterOfItem(playing)),
              }}
              follow={(() => {
                const url = playing.details?.channel_url;
                const source = plugins.find((p) => p.id === playing.sourceId);
                if (!url || !playing.uploader || !source?.enabled || !source.capabilities.collections) return undefined;
                return {
                  on: follows.has(url),
                  toggle: () => follows.toggle(url, "channel", playing.uploader ?? ""),
                };
              })()}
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
                            subtitle={sourceLine(r.plugin_name, r.uploader)}
                            thumbnail={r.thumbnail}
                            duration={r.duration}
                            isShort={r.media_kind === "short"}
                            details={r}
                            resolving={resolvingUrl === r.webpage_url}
                            onPlay={() =>
                              r.media_kind === "collection"
                                ? openCollectionItem(r)
                                : void playRemoteUrl(r.webpage_url, r.title)
                            }
                            menu={onlineMenu(r)}
                          />
                        )}
                      />
                    )}
                  </section>
                ) : undefined
              }
              mini={mini}
              docked={docked}
              onExpand={() => setDocked(false)}
              onBack={leaveMedia}
              onClose={closeMedia}
            />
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
              mini={mini}
              onClose={closeMedia}
              onDownload={(url, title) => void downloadRemote(url, title)}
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
          ) : view === "extensions" && !watching ? (
            <ExtensionsPanel
              onPluginsChanged={reloadPlugins}
              onOpenSettings={() => navigate("settings")}
            />
          ) : view === "settings" && !watching ? (
            <SettingsPanel
              themes={extensionThemes(plugins)}
              sources={plugins.filter((p) => p.kind === "source" && p.id !== "local")}
              onSourcesChanged={reloadPlugins}
              root={root}
              videos={videos}
              onChooseFolder={() => void chooseFolder()}
              onResetFolder={() => void resetFolder()}
              onRescan={() => setRefreshKey((k) => k + 1)}
              onDeleteVideo={(v) => void handleDeleteVideo(v)}
              onResetAll={() => void doReset()}
              onShowGuide={() => {
                navigate("home");
                closeMedia();
                setIntro("welcome");
              }}
              onError={showError}
            />
          ) : view === "queue" && !watching ? (
            <QueuePanel videos={localWithMeta} onChanged={() => setRefreshKey((k) => k + 1)} onError={showError} />
          ) : watching ? null : collection ? (
            <CollectionPage
              key={collection.url}
              view={collection}
              trail={collStack.slice(0, -1).map((c) => c.title).filter(Boolean)}
              cols={gridCols.video}
              resolvingUrl={resolvingUrl}
              onBack={() => {
                cancelResolve();
                closeCollection();
              }}
              onLoadMore={() => void loadCollection(collection.url, collection.kind, "append")}
              onPlay={(r) => void playRemoteUrl(r.webpage_url, r.title)}
              onOpen={(r) => openCollectionItem(r, true)}
              following={follows.has(collection.url)}
              onFollow={() => follows.toggle(collection.url, collection.kind, collection.title, collection.thumbnail)}
              menuFor={onlineMenu}
            />
          ) : remoteSearching || remoteError || remoteResults.length > 0 ? (
            null
          ) : view === "following" ? (
            <FollowingPage
              follows={follows}
              source={sourceFilter}
              query={listQuery}
              cols={gridCols.video}
              resolvingUrl={resolvingUrl}
              onOpen={(f) => openCollection(f.url, f.kind, f.title)}
              onPlay={(r) => void playRemoteUrl(r.webpage_url, r.title)}
              menuFor={onlineMenu}
            />
          ) : view === "shorts" ? (
            <ShortsPage
              localShorts={localShorts}
              hasSources={hasSearchPlugin}
              recs={shortRecs}
              loading={shortRecsLoading}
              loadingMore={shortRecsLoadingMore}
              hasMore={shortRecsHasMore}
              cols={gridCols}
              resolvingUrl={resolvingUrl}
              onRefresh={() => void loadShortRecommendations(false, true)}
              onOpenShort={(index) => openShorts({ mode: "feed", index })}
              onMenu={(x, y, item) => setCtxMenu({ x, y, item })}
              onOpenExtensions={() => navigate("extensions")}
              onSearchNow={focusSearch}
              menuFor={recMenu}
            />
          ) : loading ? (
            <div className="empty">{t("lib.scanning")}</div>
          ) : error && shown.length === 0 && !(onlineHome && continueList.length > 0) ? (
            <div className="empty error">{t("err.prefix", { err: error })}</div>
          ) : shown.length === 0 ? (
            onlineHome ? (
              continueList.length > 0 ? (
                <section className="continue-row">
                  <h3>{t("lib.continue")}</h3>
                  {continueRow}
                </section>
              ) : null
            ) : (
              <div className="empty">
                {isFiltered ? (
                  <>
                    <p>{t("lib.emptyFiltered")}</p>
                    <button className="btn" onClick={clearFilters}>{t("lib.clearFilters")}</button>
                  </>
                ) : view === "continue"
                  ? t("lib.emptyContinue")
                  : view === "history"
                    ? t("lib.emptyHistory")
                    : view === "later"
                      ? t("later.empty")
                    : view === "home" && !query.trim() && localShorts.length > 0
                      ? t("lib.emptyHomeShorts")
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
                        : view === "later"
                          ? t("nav.later")
                        : t("lib.recent")}
                </h3>
                {view === "history" ? (
                  <button
                    className="ghost-btn danger-btn-top"
                    onClick={async () => {
                      if (!(await askConfirm(t("app.confirmClearHistory")))) return;
                      try {
                        await clearHistory();
                        setHistory([]);
                      } catch (e) {
                        showError(String(e));
                      }
                    }}
                  >
                    <TrashIcon size={14} />
                    <span>{t("lib.clearHistory")}</span>
                  </button>
                ) : view === "later" ? (
                  laterList.some((v) => v.watched) && (
                    <button
                      className="ghost-btn"
                      onClick={() =>
                        void watchLater.remove(laterList.filter((v) => v.watched).map((v) => v.mediaKey ?? v.path))
                      }
                    >
                      <TrashIcon size={14} />
                      <span>{t("later.removeWatched")}</span>
                    </button>
                  )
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
                    saved={view === "later"}
                    onPlay={() => {
                      openVideoItem(v);
                      if (view === "later") laterFromRef.current = laterList;
                    }}
                    onMenu={(x, y) => setCtxMenu({ x, y, item: v })}
                  />
                )}
              />
            </>
          )}
          {!watching &&
            !shortsFeed &&
            view !== "extensions" &&
            view !== "settings" &&
            view !== "queue" &&
            query.trim() &&
            ((hasSearchPlugin && sourceFilter !== "local") ||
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
          {!watching &&
            !shortsFeed &&
            view !== "extensions" &&
            view !== "settings" &&
            view !== "queue" &&
            (remoteSearching || remoteError || remoteAnswered) && (
              <SearchResults
                kindFilter={kindFilter}
                onKindFilter={setKindFilter}
                collections={
                  searchColls.q === remoteQueryRef.current
                    ? { items: searchColls.items.filter((r) => matchesSource(r.plugin_id)), loading: searchColls.loading }
                    : null
                }
                searching={remoteSearching}
                error={remoteError}
                results={treeResults}
                videos={treeVideos}
                shorts={treeShorts}
                hasMore={remoteHasMore}
                loadingMore={remoteLoadingMore}
                cols={gridCols}
                resolvingUrl={resolvingUrl}
                onOpenCollection={(r) => openCollectionItem(r)}
                onPlayLocal={playLocal}
                onPlayUrl={(url, title) => void playRemoteUrl(url, title)}
                onOpenShort={(index) => openShorts({ mode: "search", index })}
                menuFor={(m) => [
                  laterMenu(
                    m.rawLocal
                      ? laterOfItem(m.rawLocal)
                      : {
                          uri: m.key,
                          source_id: m.sourceId,
                          title: m.title,
                          thumbnail: m.thumbnail,
                          duration: m.duration,
                          media_kind: m.mediaKind,
                          details: detailsForStorage({ ...m.details, uploader: m.subtitle }),
                        },
                  ),
                ]}
              />
            )}
          {!watching &&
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
                    onClick={() => navigate("extensions")}
                  >
                    <PuzzleIcon size={14} />
                    <span>{t("lib.openMarketplace")}</span>
                  </button>
                </div>
              </section>
            )}
          {!watching &&
            !shortsFeed &&
            view === "home" &&
            !query.trim() &&
            hasSearchPlugin &&
            sourceFilter !== "local" &&
            (
              <HomeFeed
                items={recs.filter((r) => matchesSource(r.plugin_id))}
                loading={recsLoading}
                loadingMore={recsLoadingMore}
                hasMore={recsHasMore}
                flush={shown.length === 0 && continueList.length === 0}
                collections={hasCollectionSearch ? { items: collRecs.items.filter((r) => matchesSource(r.plugin_id)), loading: collRecs.loading } : null}
                layoutKey={sourceFilter}
                layoutRef={recLayoutRef}
                cols={gridCols}
                resolvingUrl={resolvingUrl}
                onRefresh={() => void loadRecommendations(false, true)}
                onOpenCollection={(r) => openCollectionItem(r)}
                onPlayUrl={(url, title) => void playRemoteUrl(url, title)}
                onOpenShort={(index) => openShorts({ mode: "recs", index })}
                onSearchNow={focusSearch}
                menuFor={recMenu}
              />
            )}
        </main>
      </div>
      {ctxMenu && (
        <VideoContextMenu
          menu={ctxMenu}
          onClose={() => setCtxMenu(null)}
          onChanged={() => setRefreshKey((k) => k + 1)}
          onError={showError}
          onDownload={(item) => void downloadRemote(item.mediaKey ?? item.path, item.name)}
          onEdit={(item) => setImportModal({ editItem: item })}
          onDelete={(item) => void handleDeleteVideo(item)}
          canReveal={caps.reveal_in_folder}
          canTrash={caps.trash}
          isLater={watchLater.has(ctxMenu.item.mediaKey ?? ctxMenu.item.path)}
          onLater={(item) => watchLater.toggle(laterOfItem(item))}
        />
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
          onCompleted={(msg, imported, withFailures) => {
            setImportModal(null);
            if (withFailures) showError(msg);
            else showToast(msg);
            setRefreshKey((k) => k + 1);
            if (imported.length > 0) {
              // Show the new files where they always appear, whatever their length.
              navigate("all");
              clearFilters();
              setSortBy("recent");
            }
          }}
        />
      )}

      {toast && <div className="app-toast" role="status" aria-live="polite">{toast}</div>}
      <ProgressDock />
      {!updateRequired && intro === "welcome" && (
        <Welcome onGuide={() => leaveWelcome("tour")} onSkip={() => leaveWelcome("none")} />
      )}
      {!updateRequired && intro === "tour" && (
        <Tour
          state={{
            view,
            hasSource: sourceOptions.length > 0,
            playing: !!watching,
            online: !!playing?.sourceId && playing.sourceId !== "local",
            shortsOpen: !!shortsFeed,
            mini: miniWindow.on,
          }}
          onEnd={() => setIntro("none")}
        />
      )}
      {update?.available && (update.required || updateOpen) && (
        <UpdateModal info={update} onClose={update.required ? undefined : () => setUpdateOpen(false)} />
      )}
    </div>
  );
}
