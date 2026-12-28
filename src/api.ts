import { Channel, invoke as tauriInvoke, type InvokeArgs } from "@tauri-apps/api/core";
import { errorText } from "./i18n";
import type { SubtitleCue } from "./subtitles";
import type {
  AppPaths,
  Capabilities,
  ImportReport,
  CompressPreset,
  EngineStatus,
  HiddenRecommendation,
  FollowFeed,
  HistoryEntry,
  JobItem,
  MarketplaceItem,
  PluginInfo,
  Playlist,
  RemoteMediaMeta,
  RemoteStreamInfo,
  RemoteVideoItem,
  StorageStats,
  VideoItem,
  RemoteCollection,
  CollectionKind,
} from "./types";

/** Calls a command of the app's core. A failure is rejected as the text the
 * user should read, in the language in use (see `errorText`). */
function invoke<T>(cmd: string, args?: InvokeArgs): Promise<T> {
  return tauriInvoke<T>(cmd, args).catch((e: unknown) => {
    throw errorText(e);
  });
}

export type CaptionEvent =
  | { type: "all"; text: SubtitleCue[]; source: SubtitleCue[] }
  | { type: "lines"; from: number; to: number; text: SubtitleCue[]; source: SubtitleCue[] }
  | { type: "voice"; at: number; rate: number; pcm: string }
  | { type: "working"; from: number | null; to?: number | null }
  /** To stay behind a live stream, the player should pause this long. */
  | { type: "hold"; secs: number }
  | { type: "failed"; error: string };

/** Has an extension make captions for what plays; the id is for those below. */
export function startCaptions(
  wanted: { service: string; input: string; uri: string; at: number; lang: string; live: boolean; voice: boolean },
  onEvent: (e: CaptionEvent) => void,
): Promise<number> {
  const channel = new Channel<CaptionEvent>();
  channel.onmessage = (e) => onEvent(e.type === "failed" ? { ...e, error: errorText(e.error) } : e);
  return invoke<number>("start_captions", { wanted, onEvent: channel });
}
export const captionsAt = (id: number, at: number, length: number) =>
  invoke("captions_at", { id, at, length: Number.isFinite(length) ? length : null });
/** What the player plays of a live stream, to find its place there. */
export const captionsSound = (id: number, at: number, pcm: string) => invoke("captions_sound", { id, at, pcm });
export const stopCaptions = (id: number) => invoke("stop_captions", { id });

export const listJobs = () => invoke<JobItem[]>("list_jobs");
export const resetDatabase = () => invoke("reset_database");
export const startCompress = (path: string, preset: CompressPreset) =>
  invoke("start_compress", { path, preset });
export const cancelCompress = (path: string) =>
  invoke("cancel_compress", { path });
export const pauseCompress = (path: string) =>
  invoke("pause_compress", { path });
export const resumeCompress = (path: string) =>
  invoke("resume_compress", { path });

export const scanVideos = (root: string) =>
  invoke<VideoItem[]>("scan_videos", { root });
export const saveProgress = (path: string, pos: number, dur: number) =>
  invoke("save_progress", { path, pos, dur });
export const clearProgress = (path: string) =>
  invoke("clear_progress", { path });
export const markWatched = (path: string, dur: number) =>
  invoke("mark_watched", { path, dur });
export const revealInFolder = (path: string) =>
  invoke("reveal_in_folder", { path });
/** `short`: watched in the Shorts player, so recommendations leave it out once seen. */
export const addHistory = (path: string, short = false) =>
  invoke("add_history", { path, short });
export const listHistory = () => invoke<HistoryEntry[]>("list_history");
export const upsertMediaMeta = (
  uri: string,
  sourceId: string,
  title: string,
  thumbnail: string | null,
  duration: number,
  description?: string | null,
  tags?: string | null,
  subtitlePath?: string | null,
  details?: string | null,
  /** "video" | "short", from the source's extension. */
  mediaKind?: string | null,
) =>
  invoke("upsert_media_meta", {
    details: details ?? null,
    mediaKind: mediaKind ?? null,
    uri,
    sourceId,
    title,
    thumbnail,
    duration,
    description: description ?? null,
    tags: tags ?? null,
    subtitlePath: subtitlePath ?? null,
  });
export const listRemoteMedia = () => invoke<RemoteMediaMeta[]>("list_remote_media");
export const clearHistory = () => invoke("clear_history");
/** Leaves a video (by its link) or a channel (by its name) out of recommendations. */
export const hideRecommendation = (kind: "video" | "channel", sourceId: string, value: string, label: string) =>
  invoke("hide_recommendation", { kind, sourceId, value, label });
export const unhideRecommendation = (kind: string, sourceId: string, value: string) =>
  invoke("unhide_recommendation", { kind, sourceId, value });
export const listHiddenRecommendations = () => invoke<HiddenRecommendation[]>("list_hidden_recommendations");
/** A video to put in a list: what a card shows of it, and where it is. */
export interface SavedVideo {
  /** A library file's path, or a video's link. */
  uri: string;
  source_id: string;
  title: string;
  thumbnail: string | null;
  duration: number;
  media_kind?: string;
  /** JSON, as for `upsertMediaMeta`. */
  details?: string;
}
export const listPlaylists = () => invoke<Playlist[]>("list_playlists");
export const createPlaylist = (name: string, video: SavedVideo | null) =>
  invoke<string>("create_playlist", { name, video });
export const renamePlaylist = (id: string, name: string) => invoke<void>("rename_playlist", { id, name });
export const deletePlaylist = (id: string) => invoke<void>("delete_playlist", { id });
export const addToPlaylist = (id: string, video: SavedVideo) => invoke<void>("add_to_playlist", { id, video });
/** Out of one list, or out of all of them (null). */
export const removeFromPlaylist = (id: string | null, uris: string[]) =>
  invoke<void>("remove_from_playlist", { id, uris });
/** Puts one of the user's own lists before another, or last (null). */
export const movePlaylist = (id: string, before: string | null) => invoke<void>("move_playlist", { id, before });
/** Puts a video before another of the list, or last (null). */
export const moveInPlaylist = (id: string, uri: string, before: string | null) =>
  invoke<void>("move_in_playlist", { id, uri, before });
export interface BackupInfo {
  made_at: number;
  follows: number;
  playlists: number;
  watched: number;
  extensions: { id: string; name: string; installed: boolean; sign_in: boolean }[];
}
export interface BackupSchedule {
  dir: string;
  every: "" | "day" | "week";
  last_at: number | null;
  /** Why the last one could not be made, a message of the core (`errorText`). */
  error: string | null;
}
export const exportBackup = (path: string) => invoke<void>("export_backup", { path });
/** What a backup holds, before it is restored. */
export const readBackup = (path: string) => invoke<BackupInfo>("read_backup", { path });
/** Adds what a backup, or (null) another computer, holds to what is here; how
 * much of it is new. */
export const restoreBackup = (path: string | null, settings: boolean) =>
  invoke<{ follows: number; playlists: number; watched: number; settings: Record<string, string> }>("restore_backup", { path, settings });
export type PairEvent =
  | { type: "ask"; name: string; digits: string }
  | { type: "waiting"; digits: string }
  | { type: "exchanging" }
  | { type: "received"; name: string; info: BackupInfo }
  | { type: "failed"; error: string };
const pairChannel = (onEvent: (e: PairEvent) => void) => {
  const channel = new Channel<PairEvent>();
  channel.onmessage = (e) => onEvent(e.type === "failed" ? { ...e, error: errorText(e.error) } : e);
  return channel;
};
/** One after the other: ending the last must not end the one begun after it. */
let pairTurn: Promise<unknown> = Promise.resolve();
const inPairTurn = <T>(work: () => Promise<T>): Promise<T> => {
  const done = pairTurn.then(work, work);
  pairTurn = done;
  return done;
};
/** Has another computer connect to this one; `squares` is the QR code to show
 * it, row by row, '1' for a dark one. */
export const showPairingCode = (onEvent: (e: PairEvent) => void) =>
  inPairTurn(() =>
    invoke<{ side: number; squares: string; minutes: number }>("show_pairing_code", { onEvent: pairChannel(onEvent) }),
  );
/** The code in a picture: its width in four bytes, then how light each point is. */
export const readPairingCode = (picture: Uint8Array) => invoke<string>("read_pairing_code", picture);
/** `keys`: sends the API keys here too. */
export const joinPairing = (code: string, keys: boolean, onEvent: (e: PairEvent) => void) =>
  inPairTurn(() => invoke<void>("join_pairing", { code, keys, onEvent: pairChannel(onEvent) }));
export const acceptPairing = (keys: boolean) => invoke<void>("accept_pairing", { keys });
export const stopPairing = () => inPairTurn(() => invoke<void>("stop_pairing"));
export const backupSchedule = () => invoke<BackupSchedule>("backup_schedule");
export const setBackupSchedule = (dir: string, every: BackupSchedule["every"]) =>
  invoke<BackupSchedule>("set_backup_schedule", { dir, every });
export const importVideos = (paths: string[], root: string) =>
  invoke<ImportReport>("import_videos", { paths, root });
export const importSubtitle = (subPath: string, videoPath: string) =>
  invoke<string>("import_subtitle", { subPath, videoPath });
export const deleteVideo = (path: string) => invoke("delete_video", { path });
export const getStorageStats = (root: string) =>
  invoke<StorageStats>("storage_stats", { root });
export const clearThumbsCache = () => invoke("clear_thumbs_cache");
export const clearWorkCache = (root: string) => invoke("clear_work_cache", { root });
export const getProgress = (path: string) =>
  invoke<number>("get_progress", { path });
export const getSetting = (key: string) =>
  invoke<string>("get_setting", { key });
export const setSetting = (key: string, value: string) =>
  invoke("set_setting", { key, value });

export const getAppPaths = () => invoke<AppPaths>("app_paths");
/** Makes the window small and keeps it above the others, for a picture of this
 * width to height; null puts it back as it was. */
export const setMiniWindow = (aspect: number | null) => invoke<void>("set_mini_window", { aspect });
/** A picture at a corner of the window, reaching out of it (Windows only; see
 * `cornerBytes`). */
export const setWindowCorner = (bytes: Uint8Array) => invoke<void>("set_window_corner", bytes);
export const getCapabilities = () => invoke<Capabilities>("get_capabilities");
export const checkFfmpeg = () => invoke<boolean>("check_ffmpeg");
export const streamUrl = (path: string) =>
  invoke<string>("stream_url", { path });
export const thumbUrl = (path: string) =>
  invoke<string>("thumb_url", { path });
export const remoteProxyUrl = (
  url: string,
  referer?: string | null,
  userAgent?: string | null,
  /** `RemoteStreamInfo.stream_session`: extra headers the stream needs. */
  session?: string | null,
) =>
  invoke<string>("remote_proxy_url", {
    url,
    referer: referer ?? null,
    userAgent: userAgent ?? null,
    session: session ?? null,
  });
export const subtitleUrl = (path: string) =>
  invoke<string>("subtitle_url", { path });

export const listPlugins = () => invoke<PluginInfo[]>("list_plugins");
export const setPluginEnabled = (id: string, enabled: boolean) =>
  invoke("set_plugin_enabled", { id, enabled });
export const fetchMarketplaceExtensions = () =>
  invoke<MarketplaceItem[]>("fetch_marketplace_extensions");
/** Installs the extension the configured registry lists under `id`. */
export const installMarketplaceExtension = (id: string) =>
  invoke("install_marketplace_extension", { id });
/**
 * Points the extension list at another registry ("" for the default). The app
 * asks the user in a system dialog first; resolves to whether they agreed.
 */
export const setRegistryUrl = (url: string) => invoke<boolean>("set_registry_url", { url });
export const uninstallMarketplaceExtension = (id: string) =>
  invoke("uninstall_marketplace_extension", { id });
export const getEngineStatus = () => invoke<EngineStatus>("plugin_engine_status");
export const installYtdlpEngine = () => invoke<EngineStatus>("install_ytdlp_engine");
export const updateYtdlpEngine = () => invoke<EngineStatus>("update_ytdlp_engine");

/** A release announced by the update manifest (see src-tauri/src/updater.rs). */
export interface UpdateInfo {
  current: string;
  available: boolean;
  /** The app must not be used until this update is installed. */
  required: boolean;
  version: string;
  date: string | null;
  /** Release notes by language code. */
  notes: Record<string, string[]>;
  size: number | null;
}
/** Payload of the `engine-download`, `engine-update`, `extension-download` and `update-download` events. */
export interface DownloadProgress {
  phase: "progress" | "done" | "error";
  received: number;
  total: number | null;
  error: string | null;
  /** What is downloaded, when the event is shared (an extension's name). */
  label: string | null;
}
export const checkAppUpdate = () => invoke<UpdateInfo>("check_app_update");
/** Downloads and starts the installer; the app closes itself on success. */
export const installAppUpdate = () => invoke<void>("install_app_update");
/** Videos found for `query` by one source, or by all of them when it is null. */
export const pluginSearch = (query: string, limit = 18, offset = 0, source: string | null = null) =>
  invoke<RemoteVideoItem[]>("plugin_search", { query, limit, offset, source });
/** Words to search for that go on from `query`, from one source, or from
 * those the user watches most when it is null. */
export const searchSuggestions = (query: string, source: string | null) =>
  invoke<string[]>("search_suggestions", { query, source });
/** Updates installed extensions that have a newer version; returns their names. */
export const autoUpdateExtensions = () => invoke<string[]>("auto_update_extensions");
export const pluginRecommendations = (
  limit = 12,
  kind: "all" | "video" | "short" = "all",
  offset = 0,
  seed = 0,
  /** The one source to ask, or all of them. */
  source: string | null = null,
) => invoke<RemoteVideoItem[]>("plugin_recommendations", { limit, kind, offset, seed, source });
/** A random seed for a recommendation feed: a new one gives a different mix. */
export const newFeedSeed = () => 1 + Math.floor(Math.random() * 2_000_000_000);
export const pluginRelated = (url: string, title: string, limit = 12) =>
  invoke<RemoteVideoItem[]>("plugin_related", { url, title, limit });
/** "channel" / "playlist" when a link is such a page of an enabled source. */
export const pluginLinkKind = (url: string) =>
  invoke<CollectionKind | null>("plugin_link_kind", { url });
/** Channels, playlists and series for `query`, or for the feed's topics
 * (picked by `seed`) when it is null. */
export const pluginSearchCollections = (
  query: string | null,
  limit = 12,
  offset = 0,
  seed = 0,
  /** The one source to ask, or all of them. */
  source: string | null = null,
) => invoke<RemoteVideoItem[]>("plugin_search_collections", { query, limit, offset, seed, source });
export const pluginCollection = (
  url: string,
  kind: CollectionKind | null,
  limit = 24,
  offset = 0,
) => invoke<RemoteCollection>("plugin_collection", { url, kind, limit, offset });
/** Payload of the `follows://update` event. */
export interface FollowProgress {
  done: number;
  total: number;
  changed: boolean;
}
export const followCollection = (url: string, kind: CollectionKind | null, title: string, thumbnail: string | null) =>
  invoke<void>("follow_collection", { url, kind, title, thumbnail });
export const unfollowCollection = (url: string) => invoke<void>("unfollow_collection", { url });
export const listFollows = () => invoke<FollowFeed>("list_follows");
export const markFollowsSeen = (asOf: number) => invoke<void>("mark_follows_seen", { asOf });
/** Looks for new videos in what is followed and due, or in all of it; false
 * when a look is under way already. */
export const checkFollows = (byHand: boolean) => invoke<boolean>("check_follows", { byHand });
export const pluginResolve = (url: string) =>
  invoke<RemoteStreamInfo>("plugin_resolve", { url });
export const pluginDownload = (url: string, destDir: string, title?: string) =>
  invoke<string>("plugin_download", { url, destDir, title });
export interface PluginLogLine {
  /** Milliseconds since 1970. */
  at: number;
  level: "log" | "error";
  text: string;
}
/** What an extension logged and the errors it ran into since the app started. */
export const pluginLogs = (id: string) => invoke<PluginLogLine[]>("plugin_logs", { id });
export const clearPluginLogs = (id: string) => invoke<void>("clear_plugin_logs", { id });

/** Text an extension shows: one string, or one per language code. */
export type SettingText = string | Record<string, string>;

/** One field of the settings form an extension's manifest declares. */
export interface PluginSettingField {
  key: string;
  type: "text" | "secret" | "number" | "toggle" | "select";
  label: SettingText;
  description?: SettingText;
  placeholder?: string;
  default?: string | number | boolean;
  options?: { value: string; label: SettingText }[];
  min?: number;
  max?: number;
}

export interface PluginSettings {
  fields: PluginSettingField[];
  /** Saved values and defaults; saved secrets are left out. */
  values: Record<string, string | number | boolean>;
  /** Secrets that have a saved value. */
  secrets_set: string[];
}

export const pluginSettings = (id: string) => invoke<PluginSettings>("plugin_settings", { id });
/** A secret sent as null keeps the saved one; null elsewhere resets to the default. */
export const setPluginSettings = (id: string, values: Record<string, string | number | boolean | null>) =>
  invoke<void>("set_plugin_settings", { id, values });
/** Stops the download `id`, running or still waiting its turn. */
export const cancelDownload = (id: string) => invoke("cancel_download", { id });
/** Where a source's account stands; `waiting` for the user, or `checking` what they did. */
export type AccountState = "signed_out" | "waiting" | "checking" | "signed_in";
/** Sent as `account://update` whenever that changes. */
export interface AccountUpdate {
  id: string;
  state: AccountState;
  error?: string | null;
}
export const getAccount = (id: string) => invoke<AccountState>("plugin_account", { id });
export const signIn = (id: string, title: string) => invoke<void>("plugin_sign_in", { id, title });
export const cancelSignIn = (id: string) => invoke<void>("plugin_cancel_sign_in", { id });
export const signOut = (id: string) => invoke<void>("plugin_sign_out", { id });

/** Whether yt-dlp can read a browser's cookies, or why not. */
export type BrowserCheck = "ok" | "locked" | "encrypted" | "missing" | "unknown";
export const checkBrowserCookies = (browser: string) =>
  invoke<BrowserCheck>("plugin_check_browser", { browser });

export const openExternalUrl = (url: string) => invoke<void>("open_external_url", { url });

export function fmtDuration(sec: number): string {
  if (!sec || !isFinite(sec) || sec <= 0) return "";
  const s = Math.floor(sec);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  const mm = h > 0 ? String(m).padStart(2, "0") : String(m);
  const ss = String(r).padStart(2, "0");
  return h > 0 ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
}

export function fmtSize(bytes: number): string {
  if (!bytes || !isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let v = bytes;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}
