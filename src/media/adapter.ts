import { translate } from "../i18n";
import { pickDetails, storedDetails } from "../mediaFormat";
import type { MediaDetails, RemoteMediaMeta, RemoteVideoItem, VideoItem } from "../types";

export interface MediaCapabilities {
  canProgress: boolean;
  canDownload: boolean;
  canCompress: boolean;
  canReveal: boolean;
  canDelete: boolean;
}

export type MediaKind = "video" | "short";

/** Unified representation for any video (local file, plugin result, or saved remote history). */
export interface UnifiedMediaItem {
  key: string;
  sourceId: string;
  sourceName: string;
  mediaKind: MediaKind;
  title: string;
  subtitle: string;
  thumbnail: string | null;
  isRemoteThumb: boolean;
  duration: number;
  progress: number;
  watched: boolean;
  modified: number;
  score: number;
  tags: string[];
  /** Optional details from the source (or resolution for local files). */
  details?: MediaDetails;
  capabilities: MediaCapabilities;
  rawLocal?: VideoItem;
  rawRemote?: RemoteVideoItem;
}

/** Display names of the installed sources, from their extensions. */
let sourceNames: Record<string, string> = { local: "Local" };

/** How long a Short may be, per source; mirrors the backend's `short_max_seconds`. */
let shortLimits: Record<string, number> = {};
export const DEFAULT_SHORT_MAX_SECONDS = 62;

export function setSourceNames(
  plugins: { id: string; name: string; media_types?: string[]; short_max_seconds?: number }[],
): void {
  const next: Record<string, string> = { local: "Local" };
  const limits: Record<string, number> = {};
  for (const p of plugins) {
    if (p.id !== "local" && p.name) next[p.id] = p.name;
    const types = p.media_types ?? [];
    // A source that lists its media without Shorts has none by length.
    limits[p.id] =
      types.length > 0 && !types.includes("short") ? 0 : (p.short_max_seconds ?? DEFAULT_SHORT_MAX_SECONDS);
  }
  sourceNames = next;
  shortLimits = limits;
}

/** Whether `duration` makes a Short on this source, when nothing else says. */
export function isShortLength(sourceId: string | undefined, duration: number): boolean {
  const max = sourceId && sourceId in shortLimits ? shortLimits[sourceId] : DEFAULT_SHORT_MAX_SECONDS;
  return duration > 0 && duration <= max;
}

export function sourceLabel(sourceId: string): string {
  return sourceNames[sourceId] ?? (sourceId ? sourceId[0].toUpperCase() + sourceId.slice(1) : sourceId);
}

export function fromLocalVideo(v: VideoItem): UnifiedMediaItem {
  const mediaKind: MediaKind = isShortLength("local", v.duration) ? "short" : "video";
  return {
    key: v.path,
    sourceId: "local",
    sourceName: translate("source.local"),
    mediaKind,
    title: v.name,
    subtitle: v.ext.toUpperCase(),
    thumbnail: v.thumbnail,
    isRemoteThumb: false,
    duration: v.duration,
    progress: v.progress,
    watched: v.watched,
    modified: v.modified,
    score: 1.0,
    tags: ["local", v.ext.toLowerCase()],
    details: { width: v.width, height: v.height },
    capabilities: {
      canProgress: true,
      canDownload: false,
      canCompress: !v.name.toLowerCase().endsWith(".annntube"),
      canReveal: true,
      canDelete: true,
    },
    rawLocal: v,
  };
}

export function fromRemoteSearch(r: RemoteVideoItem): UnifiedMediaItem {
  return {
    key: r.webpage_url,
    sourceId: r.plugin_id,
    sourceName: r.plugin_name,
    mediaKind: r.media_kind === "short" ? "short" : "video",
    title: r.title,
    subtitle: r.uploader ?? r.plugin_name,
    thumbnail: r.thumbnail,
    isRemoteThumb: true,
    duration: r.duration,
    progress: 0,
    watched: false,
    modified: Date.now(),
    score: r.score,
    tags: r.tags,
    details: pickDetails(r),
    capabilities: {
      canProgress: true,
      canDownload: true,
      canCompress: false,
      canReveal: false,
      canDelete: false,
    },
    rawRemote: r,
  };
}

export function fromRemoteMeta(m: RemoteMediaMeta): UnifiedMediaItem {
  const mediaKind: MediaKind =
    m.media_kind === "short" || m.media_kind === "video"
      ? m.media_kind
      : isShortLength(m.source_id, m.duration)
        ? "short"
        : "video";
  const details = storedDetails(m);
  return {
    key: m.uri,
    sourceId: m.source_id,
    sourceName: sourceLabel(m.source_id),
    mediaKind,
    title: m.title,
    subtitle: details.uploader ?? sourceLabel(m.source_id),
    thumbnail: m.thumbnail,
    isRemoteThumb: true,
    duration: m.duration,
    progress: m.progress,
    watched: m.watched,
    modified: m.updated_at,
    score: 1.0,
    tags: [m.source_id],
    details,
    capabilities: {
      canProgress: true,
      canDownload: true,
      canCompress: false,
      canReveal: false,
      canDelete: false,
    },
  };
}

/**
 * Balanced Tree Search merger:
 * Groups matches by source branch (local + each active plugin) and interleaves them fairly
 * so no single source dominates results, while preserving per-branch relevance score.
 */
export function balancedSearchTree(
  query: string,
  localVideos: VideoItem[],
  remoteResults: RemoteVideoItem[],
): UnifiedMediaItem[] {
  const q = query.trim().toLowerCase();
  const localMatches = rankMediaItems(
    localVideos
      .filter((v) => {
        if (!q) return true;
        const hay = `${v.name} ${v.description ?? ""} ${v.tagsText ?? ""}`.toLowerCase();
        return hay.includes(q);
      })
      .map(fromLocalVideo),
    query,
  );
  const byBranch = new Map<string, UnifiedMediaItem[]>();
  if (localMatches.length > 0) byBranch.set("local", localMatches);

  for (const r of remoteResults) {
    const item = fromRemoteSearch(r);
    const list = byBranch.get(item.sourceId) ?? [];
    list.push(item);
    byBranch.set(item.sourceId, list);
  }

  const branches = [...byBranch.values()];
  const out: UnifiedMediaItem[] = [];
  let idx = 0;
  while (true) {
    let pushed = false;
    for (const b of branches) {
      if (idx < b.length) {
        out.push(b[idx]);
        pushed = true;
      }
    }
    if (!pushed) break;
    idx++;
  }
  return out;
}

/** Auto-suggest matching titles from local library + watched remote media while typing. */
export function suggestQueries(
  query: string,
  localVideos: VideoItem[],
  remoteMeta: RemoteMediaMeta[],
  limit = 6,
): string[] {
  const q = query.trim().toLowerCase();
  if (q.length < 2) return [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const title of [...localVideos.map((v) => v.name), ...remoteMeta.map((m) => m.title)]) {
    const clean = title.replace(/\.annntube$/i, "").trim();
    if (!clean.toLowerCase().includes(q)) continue;
    if (seen.has(clean.toLowerCase())) continue;
    seen.add(clean.toLowerCase());
    out.push(clean);
    if (out.length >= limit) break;
  }
  return out;
}
export function rankMediaItems(items: UnifiedMediaItem[], query: string): UnifiedMediaItem[] {
  const q = query.trim().toLowerCase();
  if (!q) return items;
  return [...items].sort((a, b) => {
    const aExact = a.title.toLowerCase().startsWith(q) ? 0.3 : 0;
    const bExact = b.title.toLowerCase().startsWith(q) ? 0.3 : 0;
    return b.score + bExact - (a.score + aExact);
  });
}
