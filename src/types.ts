import type { ThemeDecor } from "./decor";
import type { SubtitleStyle } from "./subtitleStyle";

export interface VideoItem {
  path: string;
  name: string;
  ext: string;
  size: number;
  duration: number;
  modified: number;
  thumbnail: string | null;
  progress: number; // 0..1
  watched: boolean;
  /** When its place was last saved (milliseconds since 1970), if it was played. */
  watched_at?: number | null;
  audioSrc?: string;
  subtitles?: RemoteSubtitle[];
  description?: string;
  tagsText?: string;
  subtitlePath?: string;
  subtitle_path?: string | null; // auto-detected sibling .srt/.vtt from Rust scanner
  mediaKey?: string; // canonical key for progress/history (local path or remote webpage_url)
  sourceId?: string; // "local", or the id of the extension it is from
  uploader?: string | null;
  uploadDate?: string | null;
  viewCount?: number | null;
  likeCount?: number | null;
  tagsList?: string[];
  /** Local files: read by ffmpeg during the scan. */
  width?: number | null;
  height?: number | null;
  video_codec?: string | null;
  audio_codec?: string | null;
  /** Online videos: optional details from the source. */
  details?: MediaDetails;
}

/** Optional details a source may provide; whatever is missing is simply not shown. */
export interface MediaDetails {
  description?: string | null;
  /** `YYYY`, `YYYY-MM` or `YYYY-MM-DD`. */
  upload_date?: string | null;
  view_count?: number | null;
  like_count?: number | null;
  comment_count?: number | null;
  channel_url?: string | null;
  channel_verified?: boolean;
  channel_followers?: number | null;
  live_status?: "is_live" | "is_upcoming" | "was_live" | "post_live" | null;
  concurrent_viewers?: number | null;
  width?: number | null;
  height?: number | null;
  categories?: string[];
  language?: string | null;
}

export interface RemoteSubtitle {
  lang: string;
  label: string;
  url: string;
}

/** One of the user's lists of videos, in the order they play. */
export interface Playlist {
  id: string;
  /** Empty for Watch Later, which the interface names. */
  name: string;
  /** `updated_at` is when it was added. */
  videos: RemoteMediaMeta[];
}

export interface RemoteMediaMeta {
  uri: string;
  source_id: string;
  title: string;
  description?: string | null;
  tags?: string | null;
  subtitle_path?: string | null;
  thumbnail: string | null;
  duration: number;
  progress: number;
  watched: boolean;
  updated_at: number;
  details?: (MediaDetails & { uploader?: string | null }) | null;
  /** "video" | "short", as the source's extension classified it. */
  media_kind?: string;
}

export interface AppPaths {
  default_root: string;
  db_dir: string;
}

export type JobStatus = "queued" | "running" | "paused" | "done" | "error" | "cancelled";

export interface JobItem {
  path: string;
  name: string;
  status: JobStatus;
  progress: number; // 0..100
  error: string | null;
}

export interface HistoryEntry {
  path: string;
  watched_at: number;
}

export interface StorageStats {
  raw_bytes: number;
  raw_count: number;
  compressed_bytes: number;
  compressed_count: number;
  work_bytes: number;
  thumbs_bytes: number;
  db_bytes: number;
}

export type CompressPreset = "light" | "balanced" | "quality";

export interface PluginCapabilities {
  search: boolean;
  recommend: boolean;
  resolve: boolean;
  download: boolean;
  /** Can search for Shorts on its own. */
  shorts?: boolean;
  /** Lists videos to watch next (its own list, or a search for the title). */
  related?: boolean;
  /** Opens channel, playlist and series pages. */
  collections?: boolean;
  /** Finds channels, playlists or series by name. */
  collection_search?: boolean;
  /** Has recommendations of its own, which Home takes when they can be had. */
  feed?: boolean;
  /** Its own recommendations need the user signed in (browser cookies). */
  feed_login?: boolean;
  /** Lists videos like one watched from its own data, not a title search. */
  own_related?: boolean;
  /** Offers words to search for while the user types. */
  suggest?: boolean;
}

export type ExtensionKind = "source" | "theme" | "language" | "captions";

export interface PluginInfo {
  schema_version?: number;
  /** The settings form the extension declares; empty when it has none. */
  settings?: import("./api").PluginSettingField[];
  min_app_version?: string;
  id: string;
  name: string;
  version: string;
  author: string;
  license?: string;
  homepage?: string | null;
  kind: ExtensionKind;
  description: string;
  /** The description in other languages, by language code. */
  description_i18n?: Record<string, string>;
  tags?: string[];
  media_types?: string[];
  color_scheme?: "dark" | "light" | null;
  domains: string[];
  login_url?: string | null;
  /** Set when the source can be signed in to in a window of the app. */
  login_cookie?: string | null;
  icon_svg?: string | null;
  readme?: string | null;
  changelog?: string | null;
  theme_vars?: Record<string, string> | null;
  /** What a theme adds besides colours. */
  decor?: ThemeDecor | null;
  /** How a theme has subtitles look; it may have only this. */
  subtitle_style?: SubtitleStyle | null;
  locale_code?: string | null;
  locale_name?: string | null;
  locale_dict?: Record<string, string> | null;
  enabled: boolean;
  /** "builtin" | "ytdlp" | "js" | "none" */
  runtime?: string;
  /** Needs the yt-dlp engine for playback/download. */
  needs_engine?: boolean;
  permissions?: string[];
  hosts?: string[];
  /** Smaller card thumbnails; see `setCardThumbnailRules`. */
  card_thumbnail_rules?: { pattern: string; replace: string; shorts?: boolean }[];
  short_search_suffix?: string | null;
  short_url_contains?: string[];
  short_title_contains?: string[];
  channel_url_contains?: string[];
  playlist_url_contains?: string[];
  series_url_contains?: string[];
  /** How long a Short may be on this source (default 62 s). */
  short_max_seconds?: number;
  capabilities: PluginCapabilities;
}

export interface PluginManifest {
  schema_version?: number;
  min_app_version?: string;
  id: string;
  name: string;
  version: string;
  author: string;
  license?: string;
  homepage?: string | null;
  kind?: ExtensionKind;
  description: string;
  /** The description in other languages, by language code. */
  description_i18n?: Record<string, string>;
  tags?: string[];
  media_types?: string[];
  color_scheme?: "dark" | "light" | null;
  domains: string[];
  search_prefix?: string | null;
  login_url?: string | null;
  /** Set when the source can be signed in to in a window of the app. */
  login_cookie?: string | null;
  icon_svg?: string | null;
  readme?: string | null;
  changelog?: string | null;
  theme_vars?: Record<string, string> | null;
  /** What a theme adds besides colours. */
  decor?: ThemeDecor | null;
  /** How a theme has subtitles look; it may have only this. */
  subtitle_style?: SubtitleStyle | null;
  locale_code?: string | null;
  locale_name?: string | null;
  locale_dict?: Record<string, string> | null;
  /** JS plugins: script URL and its SHA-256. */
  main_url?: string | null;
  main_sha256?: string | null;
  /** JS plugins: "network" | "storage" */
  permissions?: string[];
  hosts?: string[];
  /** "desktop" | "mobile"; empty = all */
  platforms?: string[];
}

export interface MarketplaceItem extends PluginManifest {
  installed: boolean;
  installed_version?: string | null;
  has_update: boolean;
  /** The update asks for more access, so it waits to be installed by hand. */
  update_needs_review?: boolean;
  compatible?: boolean;
}

export interface EngineStatus {
  installed: boolean;
  version: string | null;
  path: string;
}

/** A video or channel left out of recommendations (Not interested). */
export interface HiddenRecommendation {
  kind: "video" | "channel";
  source_id: string;
  /** The video's link, or the channel's lowercase name. */
  value: string;
  /** The video's title, or the channel's name as shown. */
  label: string;
  created_at: number;
}

export interface RemoteVideoItem extends MediaDetails {
  id: string;
  plugin_id: string;
  plugin_name: string;
  title: string;
  webpage_url: string;
  thumbnail: string | null;
  duration: number;
  uploader: string | null;
  /** "collection" is a channel, playlist or series that opens as a list. */
  media_kind: "video" | "short" | "collection";
  tags: string[];
  score: number;
  collection_kind?: CollectionKind;
  /** A collection's number of entries, when the source knows. */
  item_count?: number;
  /** An episode's number in its series or season. */
  episode?: number;
}

/** A channel, playlist or series the user follows. */
export interface Follow {
  url: string;
  source_id: string;
  kind: CollectionKind;
  title: string;
  thumbnail: string | null;
  /** Its source is installed and on. */
  available: boolean;
  /** The last look at it failed. */
  failed: boolean;
  /** How many of its videos are new to the user. */
  fresh: number;
}

/** What is followed and its videos, the newest first. */
export interface FollowFeed {
  as_of: number;
  follows: Follow[];
  items: (RemoteVideoItem & { is_new?: boolean })[];
}

/** What a list of media is; its entries and their order are the source's. */
export type CollectionKind = "channel" | "playlist" | "series";

export interface RemoteStreamInfo extends MediaDetails {
  plugin_id: string;
  /** "video" or "short", from the source's extension. */
  media_kind?: "video" | "short";
  /** Proxy session holding extra headers for the streams; pass to remoteProxyUrl. */
  stream_session?: string | null;
  title: string;
  stream_url: string;
  audio_url?: string | null;
  referer?: string | null;
  user_agent?: string | null;
  subtitles?: RemoteSubtitle[];
  webpage_url: string;
  thumbnail: string | null;
  duration: number;
  uploader: string | null;
  tags?: string[];
}

/** Result of importing files/folders into the library. */
export interface ImportReport {
  /** Library paths of imported videos (files already in the library included). */
  imported: string[];
  /** File names left out (unsupported type or missing). */
  skipped: string[];
  /** Why each file that could not be copied failed, as coded messages. */
  failed: string[];
}

/** What the current device supports (from the Rust `get_capabilities` command). */
export interface Capabilities {
  os: string;
  desktop: boolean;
  media_tools: boolean;
  compress: boolean;
  external_engine: boolean;
  browser_cookies: boolean;
  sign_in_window: boolean;
  reveal_in_folder: boolean;
  trash: boolean;
  folder_picker: boolean;
  drag_drop: boolean;
  window_controls: boolean;
}

export interface DownloadEvent {
  id: string;
  title: string;
  /** "queued": waiting for the downloads before it to end. */
  status: "queued" | "preparing" | "running" | "done" | "error" | "cancelled";
  progress: number;
  path?: string;
  /** Bytes written so far, over every file of the download. */
  downloaded?: number;
  /** Bytes the whole download is estimated to take, when known. */
  total?: number | null;
  /** Bytes per second. */
  speed?: number | null;
  /** Seconds left. */
  eta?: number | null;
}

/** One page of a channel's or playlist's videos (Rust `RemoteCollection`). */
export interface RemoteCollection {
  plugin_id: string;
  plugin_name: string;
  kind: CollectionKind;
  url: string;
  /** A channel's link as its videos give it, when `url` is another to it. */
  channel_url?: string;
  title: string;
  description?: string;
  thumbnail?: string;
  item_count?: number;
  /** Videos, or collections themselves (a series' seasons). */
  items: RemoteVideoItem[];
  /** Another page follows, however many entries this one shows. */
  has_more: boolean;
}
