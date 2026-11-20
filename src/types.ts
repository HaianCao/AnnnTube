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
