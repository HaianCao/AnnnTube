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
  audioSrc?: string;
  subtitles?: RemoteSubtitle[];
  description?: string;
  tagsText?: string;
  subtitlePath?: string;
  subtitle_path?: string | null; // auto-detected sibling .srt/.vtt from Rust scanner
  mediaKey?: string; // canonical key for progress/history (local path or remote webpage_url)
  sourceId?: string; // "local" | "youtube" | "facebook" | ...
}

export interface RemoteSubtitle {
  lang: string;
  label: string;
  url: string;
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
}

export type ExtensionKind = "source" | "theme" | "language";

export interface PluginInfo {
  schema_version?: number;
  min_app_version?: string;
  id: string;
  name: string;
  version: string;
  author: string;
  license?: string;
  homepage?: string | null;
  kind: ExtensionKind;
  description: string;
  tags?: string[];
  media_types?: string[];
  color_scheme?: "dark" | "light" | null;
  domains: string[];
  login_url?: string | null;
  icon_svg?: string | null;
  readme?: string | null;
  changelog?: string | null;
  theme_vars?: Record<string, string> | null;
  locale_code?: string | null;
  locale_name?: string | null;
  locale_dict?: Record<string, string> | null;
  enabled: boolean;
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
  tags?: string[];
  media_types?: string[];
  color_scheme?: "dark" | "light" | null;
  domains: string[];
  search_prefix?: string | null;
  login_url?: string | null;
  icon_svg?: string | null;
  readme?: string | null;
  changelog?: string | null;
  theme_vars?: Record<string, string> | null;
  locale_code?: string | null;
  locale_name?: string | null;
  locale_dict?: Record<string, string> | null;
}

export interface MarketplaceItem extends PluginManifest {
  installed: boolean;
  installed_version?: string | null;
  has_update: boolean;
}

export interface EngineStatus {
  installed: boolean;
  version: string | null;
  path: string;
}

export interface RemoteVideoItem {
  id: string;
  plugin_id: string;
  plugin_name: string;
  title: string;
  webpage_url: string;
  thumbnail: string | null;
  duration: number;
  uploader: string | null;
  media_kind: "video" | "short";
  tags: string[];
  score: number;
}

export interface RemoteStreamInfo {
  plugin_id: string;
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
}

export interface DownloadEvent {
  id: string;
  title: string;
  status: "running" | "done" | "error" | "cancelled";
  progress: number;
  path?: string;
}
