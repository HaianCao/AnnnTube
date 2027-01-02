import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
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
import { ChannelOpenerContext } from "./components/ChannelLink";
import { CollectionPage, isPageOf, type CollectionView } from "./components/CollectionPage";
import { ImportModal } from "./components/ImportModal";
import { OnlineCard } from "./components/OnlineCard";
import { detailsForStorage, pickDetails, sameLinkKey, setCardThumbnailRules, storedDetails } from "./mediaFormat";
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
  PlaylistIcon,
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
  resetDatabase,
  scanVideos,
  setSetting,
  type SavedVideo,
} from "./api";
import {
  balancedSearchTree,
  fromLocalVideo,
  fromRemoteSearch,
  isOnline,
  isShortLength,
  LONGEST_SHORT_SECONDS,
  setSourceNames,
  shortOf,
  sourceLabel,
  sourceOf,
  searchText,
  type MediaKind,
  type UnifiedMediaItem,
  listsChannel,
} from "./media/adapter";
import { proxied, rememberOnline, streamsOf } from "./media/online";
import { isCompressed, isWebLink } from "./paths";
import type {
  CollectionKind,
  DownloadEvent,
  HistoryEntry,
  Playlist,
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
import { reordered } from "./hooks/useDragOrder";
import { LATER, usePlaylists } from "./hooks/usePlaylists";
import { SaveDialog } from "./components/PlaylistDialogs";
import { PlaylistPage } from "./components/PlaylistPage";
import { PlaylistsPage } from "./components/PlaylistsPage";
import { FollowingPage } from "./components/FollowingPage";
import { PagedRow } from "./components/PagedRow";

/** A video as the user's lists keep it. */
const savedOf = (r: RemoteVideoItem): SavedVideo => ({
  uri: r.webpage_url,
  source_id: r.plugin_id,
  title: r.title,
  thumbnail: r.thumbnail,
  duration: r.duration,
  media_kind: r.media_kind,
  details: detailsForStorage(r),
});
const savedOfItem = (v: VideoItem): SavedVideo => ({
  uri: v.mediaKey ?? v.path,
  source_id: sourceOf(v),
  title: v.name,
  thumbnail: v.thumbnail,
  duration: v.duration,
  details: detailsForStorage({ ...v.details, uploader: v.uploader }),
});

/** How many videos of a list are tried, one after another, when they cannot be
 * opened. */
const LIST_TRIES = 5;

/** What plays one after another: the videos of the user's list `listId`, in its
 * order or `mixed`. */
interface PlayQueue {
  listId: string;
  videos: VideoItem[];
  mixed: boolean;
}

/** Where a video is: its file, or its link. */
const uriOf = (v: VideoItem) => v.mediaKey ?? v.path;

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

/** The pages with no videos of their own to look through. */
const isToolPage = (view: View) => view === "extensions" || view === "settings" || view === "queue";

/** Names in the system's order, "Ep 2" before "Ep 10". */
const nameOrder = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
const byName = (a: { name: string }, b: { name: string }) => nameOrder.compare(a.name, b.name);

export default function App() {
  const { setLang, t, registerLocale, syncLocales } = useI18n();
  const update = useAppUpdate();
  const [updateOpen, setUpdateOpen] = useState(false);
  const caps = useCapabilities();
  const { toast, showToast, showError, showWork } = useToast();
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
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number; item: VideoItem; listId?: string } | null>(null);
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
  /** Nothing covers the page. */
  const onPage = !watching && !shortsFeed;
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
  /** The user's list the video playing was opened from. */
  const queueRef = useRef<PlayQueue | null>(null);
  /** The list open on the page of the lists. */
  const [playlistId, setPlaylistId] = useState<string | null>(null);
  /** The video whose lists are being chosen. */
  const [saving, setSaving] = useState<SavedVideo | null>(null);
  // Videos to watch after the online video playing, from its source.
  const [related, setRelated] = useState<{ key: string; items: RemoteVideoItem[]; loading: boolean } | null>(null);
  const [resolvingUrl, setResolvingUrl] = useState("");
  const [kindFilter, setKindFilter] = useState<"all" | MediaKind>("all");
  /** "all", "local" or a source plugin id. */
  const [sourceFilter, setSourceFilter] = useState<string>("all");
  const checkAutoLoadRef = useRef<() => void>(() => {});

  const [searchFocused, setSearchFocused] = useState(false);
  const { maximized, draggingOver } = useWindowFrame((paths) => {
    // Not on top of a dialog that is about something else.
    if (importModal || !document.querySelector("[aria-modal='true']")) setImportModal({ paths });
  });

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
  const matchesSource = useCallback((id: string) => sourceFilter === "all" || id === sourceFilter, [sourceFilter]);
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
    queueRef.current = null;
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
          isOnline(v)
            ? shortOf({
                url: v.mediaKey ?? v.path,
                sourceId: v.sourceId,
                title: v.name,
                thumbnail: v.thumbnail,
                duration: v.duration,
              })
            : fromLocalVideo(v);
        openShorts({ mode: "single", custom: [single], index: 0 });
      }
      return;
    }
    if (isOnline(v)) {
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

  const playlists = usePlaylists(refreshKey, showError);
  const follows = useFollows(view === "following", sourceKey, showToast, showError);
  const toggleLater = async (v: SavedVideo) => {
    const on = playlists.has(v.uri, LATER);
    if (await playlists.toggle(LATER, v)) showToast(t(on ? "later.removed" : "later.added"));
  };
  const saveMenu = (v: SavedVideo): CardMenuItem[] => {
    const on = playlists.has(v.uri, LATER);
    return [
      {
        label: t(on ? "later.remove" : "later.add"),
        icon: <BookmarkIcon size={15} filled={on} />,
        onClick: () => void toggleLater(v),
      },
      { label: t("playlist.saveMenu"), icon: <PlaylistIcon size={15} />, onClick: () => setSaving(v) },
    ];
  };
  const onlineMenu = (r: RemoteVideoItem) => (r.media_kind === "collection" ? [] : saveMenu(savedOf(r)));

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
  /** The link a list is followed by: for a channel the one its videos give, the
   * same as under the player, unless it is followed by another already. */
  const followedAs = (c: CollectionView) => (c.channelUrl && !follows.has(c.url) ? c.channelUrl : c.url);
  /** Channels their source lists open over the list they were found in. */
  const openChannel = (url: string, name: string) => {
    // From a video of the channel's own page: back to it, as it was left.
    if (collection && isPageOf(collection, url)) leaveMedia();
    else openCollection(url, "channel", name, !!collection);
  };
  const channelOpener = (sourceId: string, url: string) =>
    listsChannel(plugins.find((p) => p.id === sourceId), url) ? openChannel : null;
  const openCollectionItem = (r: RemoteVideoItem, inside = false) =>
    openCollection(r.webpage_url, r.collection_kind ?? null, r.title, inside);

  /** Plays an online video; false when it could not be opened. One the player
   * asks for itself (`forPlayer`) leaves it at the size it has. */
  const playRemoteUrl = async (url: string, fallbackTitle?: string, forPlayer = false): Promise<boolean> => {
    if (!forPlayer) queueRef.current = null;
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
    showWork(t("app.toastResolving"), !forPlayer);
    try {
      // pluginResolve installs the engine first when it is missing, with its
      // progress in the corner.
      const info = await pluginResolve(url);
      if (reqId !== resolveReqRef.current) return true;
      // Decided by the backend from the source's extension (see classify_media_kind).
      const isShort = info.media_kind
        ? info.media_kind === "short"
        : shortOnlyPlugins.has(info.plugin_id) || isShortLength(info.plugin_id, info.duration);
      // From the corner a short one does not take the page over either, and
      // one of a list goes on to the next there.
      const listed = queueRef.current?.videos.some((v) => sameLinkKey(uriOf(v)) === sameLinkKey(url));
      if (isShort && !listed && !(forPlayer && nowRef.current.docked)) {
        // Hand the resolved streams over, so the Shorts player starts at once.
        const streams = await streamsOf(info);
        if (reqId !== resolveReqRef.current) return true;
        const title = info.title || fallbackTitle || t("shorts.one");
        rememberOnline(info, info.webpage_url, title, "short");
        const single = shortOf({ ...info, url: info.webpage_url, sourceId: info.plugin_id, title });
        setPlaying(null);
        setShortsFeed({
          mode: "single",
          custom: [single],
          index: 0,
          preloaded: { key: single.key, ...streams },
        });
        return true;
      }
      const streams = await streamsOf(info);
      const subtitles = await Promise.all(
        (info.subtitles ?? []).map(async (s) => ({ ...s, url: await proxied(info, s.url) })),
      );
      if (reqId !== resolveReqRef.current) return true;
      const finalTitle = info.title || fallbackTitle || t("app.onlineVideo");
      rememberOnline(info, info.webpage_url, finalTitle, info.media_kind);
      if (!forPlayer) {
        setDocked(false);
        // A link can be pasted while Shorts are open.
        setShortsFeed(null);
        // Its own list, if it is in the one open, is noted when it shows.
        playedFromRef.current = [];
      }
      setPlaying({
        path: streams.src,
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
        audioSrc: streams.audioSrc,
        subtitles,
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
    if (isWebLink(q)) {
      await playRemoteUrl(q);
      return;
    }
    rememberSearch(q);
    // Results show on the page behind what plays or is open; from a page
    // without them, go Home.
    leaveMedia();
    setCollStack([]);
    if (isToolPage(view)) setView("home");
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
  const pageKey = watching ? `watch:${playing.mediaKey ?? playing.path}` : shortsFeed ? "shorts-player" : (collection?.url ?? (view === "playlists" && playlistId ? `list:${playlistId}` : view));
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
    const merged = balancedSearchTree(query, localWithMeta, remoteResults).filter((m) =>
      matchesSource(m.sourceId),
    );
    return kindFilter === "all" ? merged : merged.filter((m) => m.mediaKind === kindFilter);
  }, [query, localWithMeta, remoteResults, kindFilter, matchesSource]);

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
      if (filterBy === "compressed" && !isCompressed(v.path)) return false;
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
        .filter((r) => r.media_kind === "short" && matchesSource(r.plugin_id))
        .map(fromRemoteSearch),
    [recs, matchesSource],
  );
  const allShortsFeed = useMemo<UnifiedMediaItem[]>(
    () => [...localShorts.map(fromLocalVideo), ...shortRecs.map(fromRemoteSearch)],
    [localShorts, shortRecs],
  );
  const relatedKey = isOnline(playing) ? (playing.mediaKey ?? null) : null;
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
    if (!playing || isOnline(playing)) return null;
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
    () => [...localWithMeta, ...remoteAsVideos].filter((v) => matchesSource(sourceOf(v))),
    [localWithMeta, remoteAsVideos, matchesSource],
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
      .filter((v) => matchesSource(sourceOf(v)))
      .sort((a, b) => at(b) - at(a));
  }, [filtered, remoteAsVideos, query, matchesSource]);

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

  // A pasted link is there to be opened, not to look for in these lists.
  const listQuery = isWebLink(query) ? "" : query.trim();
  const historyList = useMemo(() => {
    const byPath = new Map(localWithMeta.map((v) => [v.path, v]));
    const byRemote = new Map(remoteAsVideos.map((v) => [v.path, v]));
    const fits = matcher(listQuery);
    return history
      .map((h) => byPath.get(h.path) ?? byRemote.get(h.path))
      .filter((v): v is VideoItem => !!v && fits(v.name) && matchesSource(sourceOf(v)));
  }, [history, localWithMeta, remoteAsVideos, listQuery, matchesSource]);

  /** The videos of the user's lists; a file that is not there now is left out. */
  const listVideos = useMemo(() => {
    const byPath = new Map(localWithMeta.map((v) => [v.path, v]));
    const found = (m: RemoteMediaMeta) => (m.source_id === "local" ? byPath.get(m.uri) : savedAsVideo(m));
    return new Map(playlists.lists.map((l) => [l.id, l.videos.map(found).filter((v): v is VideoItem => !!v)]));
  }, [playlists.lists, localWithMeta]);
  const openPlaylistId = view === "later" ? LATER : view === "playlists" ? playlistId : null;
  const playlist = playlists.lists.find((l) => l.id === openPlaylistId);
  /** What the videos on the page can be narrowed to: on a list's page only what
   * the list has videos of, and nothing when that is one source. */
  const sourceTabs = useMemo(() => {
    const all = [
      { id: "all", name: t("lib.sourceAll") },
      { id: "local", name: t("lib.sourceLocal") },
      ...sourceOptions.map((p) => ({ id: p.id, name: p.name })),
    ];
    const own = openPlaylistId === null ? null : new Set(listVideos.get(openPlaylistId)?.map(sourceOf));
    if (!own) return sourceOptions.length > 0 ? all : [];
    const some = all.filter((o) => o.id === "all" || o.id === sourceFilter || own.has(o.id));
    return some.length > 2 || sourceFilter !== "all" ? some : [];
  }, [sourceOptions, openPlaylistId, listVideos, sourceFilter, t]);
  const playlistVideos = useMemo(() => {
    const fits = matcher(listQuery);
    return (listVideos.get(openPlaylistId ?? "") ?? []).filter((v) => fits(v.name) && matchesSource(sourceOf(v)));
  }, [listVideos, openPlaylistId, listQuery, matchesSource]);

  // Home with sources: online videos fill it, not the library, unless only the
  // library is asked for.
  const onlineHome = view === "home" && !query.trim() && hasSearchPlugin && sourceFilter !== "local";

  // "All Videos" lists the whole local library, short clips included; Home keeps
  // shorts in their own shelf.
  const shown =
    view === "continue"
      ? continueList
      : view === "history"
        ? historyList
        : view === "shorts"
          ? localShorts
          : view === "later" || view === "playlists"
            ? []
            : view === "all"
              ? filtered
              : showLocal
                ? localLongVideos
                : [];

  checkAutoLoadRef.current = () => {
    const el = mainRef.current;
    if (!el || !onPage || isToolPage(view)) return;
    const distToBottom = el.scrollHeight - (el.scrollTop + el.clientHeight);
    if (distToBottom > 1100) return;

    // Over any other page: that one waits.
    if (collection) {
      if (collection.hasMore && !collection.loading && !collection.error && !collection.dry) {
        void loadCollection(collection.url, collection.kind, "append");
      }
      return;
    }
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
    collection,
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
    setPlaylistId(null);
    setView(v);
  };

  /** The page of the menu itself shows, with no channel or playlist open over it. */
  const onList = onPage && !collection;
  // On Home the user's own videos alone are the library, not a search of it.
  const isFiltered =
    !!query.trim() || filterBy !== "all" || (sourceFilter !== "all" && !(view === "home" && sourceFilter === "local"));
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
      if (playlists.has(item.path)) await playlists.remove(null, [item.path]);
      setRefreshKey((k) => k + 1);
      showToast(t("app.toastDeleted", { name: item.name }));
    } catch (e) {
      showError(String(e));
    }
  };

  const handleDeletePlaylist = async (list: Playlist) => {
    if (!(await askConfirm(t("playlist.confirmDelete", { name: list.name })))) return;
    if (await playlists.drop(list.id)) setPlaylistId((id) => (id === list.id ? null : id));
  };

  /** Plays a video of one of the user's lists, and after it the others. */
  const playFromList = (v: VideoItem, queue: PlayQueue): Promise<boolean> => {
    let opened = Promise.resolve(true);
    if (isOnline(v)) opened = playRemoteUrl(uriOf(v), v.name);
    else playLocal(v);
    queueRef.current = queue;
    return opened;
  };

  /** Plays a list from its first video that can be opened. */
  const playList = async (queue: PlayQueue) => {
    for (const v of queue.videos.slice(0, LIST_TRIES)) {
      if (await playFromList(v, queue)) return;
      // The user chose another meanwhile.
      if (queueRef.current !== queue) return;
    }
  };

  const moveInList = (id: string, uri: string, before: string | null) => {
    const queue = queueRef.current;
    if (queue?.listId === id && !queue.mixed) {
      queueRef.current = { ...queue, videos: reordered(queue.videos, uriOf, uri, before) };
    }
    void playlists.move(id, uri, before);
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
      void follows.reload();
      setRefreshKey((k) => k + 1);
    } catch (e) {
      showError(t("app.resetFailed", { err: String(e) }));
    }
  };

  const listsPlaying = (list: RemoteVideoItem[]) =>
    !!playing?.mediaKey && list.some((i) => i.webpage_url === playing.mediaKey);
  /** The open list, when what plays is in it. */
  const openList = collection && listsPlaying(collection.items) ? collection : null;
  const openItems = openList?.items;
  useEffect(() => {
    if (openItems) playedFromRef.current = openItems;
    // Choosing another video, of the same list too, forgets the one before.
  }, [openItems, playing]);

  /** Goes on with `rest` of the user's list. What cannot be opened is passed
   * over, but not all of a long list. */
  const goOn = async (rest: VideoItem[]) => {
    for (const v of rest.slice(0, LIST_TRIES)) {
      if (!isOnline(v)) {
        setPlaying(v);
        return;
      }
      if (await playRemoteUrl(uriOf(v), v.name, true)) return;
      // The user chose another meanwhile.
      if (resolveForRef.current === "user") return;
    }
  };

  /** What the player goes on to after `now`: the next of the user's list it was
   * opened from; inside a playlist or series its next entry (the
   * next episode); else an online video like it, or the library's next. */
  const nextUp = (now: VideoItem): { onNext?: () => void; nextTitle?: string; passesOver?: boolean } => {
    const key = sameLinkKey(uriOf(now));
    const queue = queueRef.current;
    const place = queue ? queue.videos.findIndex((v) => sameLinkKey(uriOf(v)) === key) : -1;
    if (queue && place >= 0) {
      // Without those taken out of the list since.
      const rest = queue.videos.slice(place + 1).filter((v) => playlists.has(uriOf(v), queue.listId));
      if (rest.length > 0) return { onNext: () => void goOn(rest), nextTitle: rest[0].name, passesOver: true };
    }
    const list = openItems ?? playedFromRef.current;
    const at = list.findIndex((i) => i.webpage_url === now.mediaKey);
    const next =
      at >= 0
        ? list.slice(at + 1).find((i) => i.media_kind !== "collection")
        : isOnline(now) && related?.key === now.mediaKey
          ? related?.items.find((i) => i.media_kind === "video")
          : undefined;
    if (next) {
      return {
        onNext: () => void playRemoteUrl(next.webpage_url, next.title, true),
        nextTitle: next.episode ? `${t("coll.episode", { n: next.episode })} · ${next.title}` : next.title,
      };
    }
    // The last entry loaded of a list that goes on: its next page.
    if (openList?.hasMore && !openList.loading) {
      const { url, kind } = openList;
      const loaded = new Set(list.map((i) => i.webpage_url));
      return {
        onNext: () =>
          void loadCollection(url, kind, "append").then((page) => {
            // Closed, or another one chosen, while the page loaded.
            if (nowRef.current.playing?.mediaKey !== now.mediaKey) return;
            const n = page.find((i) => i.media_kind !== "collection" && !loaded.has(i.webpage_url));
            if (n) void playRemoteUrl(n.webpage_url, n.title, true);
          }),
        nextTitle: t("coll.nextOnNextPage"),
      };
    }
    return { onNext: nextVideo ? () => setPlaying(nextVideo) : undefined, nextTitle: nextVideo?.name };
  };

  const app = (
    <div className={`app${maximized ? " is-max" : ""}`}>
      <ThemeDecor paused={!onPage} />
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
          {onList &&
            (["home", "following", "continue", "history"].includes(view) || playlist) &&
            sourceTabs.length > 0 && (
              <div className="source-filter-bar" role="tablist">
                {sourceTabs.map((o) => (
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
              sourceName={sourceLabel(sourceOf(playing))}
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
                isOnline(playing)
                  ? playing.details
                  : { width: playing.width, height: playing.height }
              }
              videoCodec={isOnline(playing) ? null : playing.video_codec}
              fileSize={playing.size}
              fileExt={playing.ext}
              modifiedAt={playing.modified}
              audioSrc={playing.audioSrc}
              subtitles={playing.subtitles}
              subtitlePath={playing.subtitlePath}
              thumbnail={playing.thumbnail}
              onDownload={
                isOnline(playing) && playing.mediaKey
                  ? () => void downloadRemote(playing.mediaKey!, playing.name)
                  : undefined
              }
              onReloadStream={
                isOnline(playing) && playing.mediaKey
                  ? () => playRemoteUrl(playing.mediaKey!, playing.name, true)
                  : undefined
              }
              title={playing.name}
              {...nextUp(playing)}
              sourceId={sourceOf(playing)}
              save={{ on: playlists.has(uriOf(playing)), open: () => setSaving(savedOfItem(playing)) }}
              follow={(() => {
                const url = playing.details?.channel_url;
                if (!url || !playing.uploader || !channelOpener(sourceOf(playing), url)) return undefined;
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
                          <OnlineCard
                            key={r.webpage_url}
                            item={r}
                            resolvingUrl={resolvingUrl}
                            onPlay={() =>
                              r.media_kind === "collection"
                                ? openCollectionItem(r)
                                : void playRemoteUrl(r.webpage_url, r.title)
                            }
                            menuFor={onlineMenu}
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
              // A link pasted over the Short being played starts a column of its own.
              key={`${shortsFeed.mode} ${shortsFeed.preloaded?.key ?? shortsFeed.index}`}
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
              following={follows.has(followedAs(collection))}
              onFollow={() => follows.toggle(followedAs(collection), collection.kind, collection.title, collection.thumbnail)}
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
          ) : playlist && !(loading && playlistVideos.length === 0) ? (
            <PlaylistPage
              key={playlist.id}
              name={playlists.nameOf(playlist)}
              videos={playlistVideos}
              isFiltered={!!listQuery || sourceFilter !== "all"}
              isLater={playlist.id === LATER}
              resolvingUrl={resolvingUrl}
              playingKey={playing ? uriOf(playing) : null}
              onBack={view === "playlists" ? () => setPlaylistId(null) : undefined}
              onPlay={(v, videos) => void playFromList(v, { listId: playlist.id, videos, mixed: false })}
              onPlayAll={(videos, mixed) => void playList({ listId: playlist.id, videos, mixed })}
              onMove={(uri, before) => moveInList(playlist.id, uri, before)}
              onMenu={(x, y, item) => setCtxMenu({ x, y, item, listId: playlist.id })}
              onRename={(name) => void playlists.rename(playlist.id, name)}
              onDelete={() => void handleDeletePlaylist(playlist)}
              onRemoveWatched={() =>
                void playlists.remove(playlist.id, playlistVideos.filter((v) => v.watched).map(uriOf))
              }
            />
          ) : view === "playlists" && !playlist ? (
            <PlaylistsPage
              playlists={playlists}
              videosOf={(l) => listVideos.get(l.id) ?? []}
              query={listQuery}
              cols={gridCols.video}
              onOpen={(id) => {
                // The name looked for is not one of its videos.
                if (listQuery) setQuery("");
                setPlaylistId(id);
              }}
              onDelete={(l) => void handleDeletePlaylist(l)}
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
            <>
              {view === "home" && continueList.length > 0 && (
                <section className="continue-row">
                  <h3>{t("lib.continue")}</h3>
                  {continueRow}
                </section>
              )}
              {!onlineHome && (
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
                      : view === "home" && !query.trim() && localShorts.length > 0
                        ? t("lib.emptyHomeShorts")
                        : t("lib.emptyAll")}
                </div>
              )}
            </>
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
          {onList &&
            !isToolPage(view) &&
            query.trim() &&
            ((hasSearchPlugin && sourceFilter !== "local") ||
              (hasAnyPlugin && isWebLink(query))) &&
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
                    {isWebLink(query)
                      ? t("lib.playUrlBtn")
                      : t("lib.searchOnlineBtn", { q: query.trim() })}
                  </span>
                </button>
              </div>
            )}
          {onList &&
            !isToolPage(view) &&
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
                layoutKey={`${remoteQueryRef.current}|${sourceFilter}`}
                cols={gridCols}
                resolvingUrl={resolvingUrl}
                onOpenCollection={(r) => openCollectionItem(r)}
                onPlayLocal={playLocal}
                onPlayUrl={(url, title) => void playRemoteUrl(url, title)}
                onOpenShort={(index) => openShorts({ mode: "search", index })}
                menuFor={(m) =>
                  saveMenu(
                    m.rawLocal
                      ? savedOfItem(m.rawLocal)
                      : {
                          uri: m.key,
                          source_id: m.sourceId,
                          title: m.title,
                          thumbnail: m.thumbnail,
                          duration: m.duration,
                          media_kind: m.mediaKind,
                          details: detailsForStorage({ ...m.details, uploader: m.subtitle }),
                        },
                  )
                }
              />
            )}
          {onList &&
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
          {onList &&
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
          isLater={playlists.has(uriOf(ctxMenu.item), LATER)}
          onLater={(item) => void toggleLater(savedOfItem(item))}
          onSaveTo={(item) => setSaving(savedOfItem(item))}
          onRemoveFromList={
            ctxMenu.listId && ctxMenu.listId !== LATER
              ? (item) => void playlists.remove(ctxMenu.listId!, [uriOf(item)])
              : undefined
          }
        />
      )}

      {saving && (
        <SaveDialog
          video={saving}
          playlists={playlists}
          countOf={(l) => listVideos.get(l.id)?.length ?? 0}
          onClose={() => setSaving(null)}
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
            online: isOnline(playing),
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
  return <ChannelOpenerContext value={channelOpener}>{app}</ChannelOpenerContext>;
}
