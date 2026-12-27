import { translate } from "../i18n";
import { pickDetails } from "../mediaFormat";
import { fold, matcher } from "../textMatch";
import type { MediaDetails, PluginInfo, RemoteVideoItem, VideoItem } from "../types";

export type MediaKind = "video" | "short";

/** Unified representation for any video in a list (local file or plugin result). */
export interface UnifiedMediaItem {
  key: string;
  sourceId: string;
  sourceName: string;
  mediaKind: MediaKind;
  title: string;
  subtitle: string;
  thumbnail: string | null;
  duration: number;
  score: number;
  tags: string[];
  /** Optional details from the source (or resolution for local files). */
  details?: MediaDetails;
  canDownload: boolean;
  rawLocal?: VideoItem;
}

/** Whether a video is from an extension's source, not the library. */
export function isOnline<T extends { sourceId?: string }>(v: T | null | undefined): v is T & { sourceId: string } {
  return !!v?.sourceId && v.sourceId !== "local";
}

/** Whether the app can show the channel at `url` of `source`: it lists
 * channels, and when it says which links are channels, this is one. */
export function listsChannel(source: PluginInfo | undefined, url: string): boolean {
  if (!source?.enabled || !source.capabilities.collections) return false;
  const marks = source.channel_url_contains ?? [];
  return marks.length === 0 || marks.some((m) => url.toLowerCase().includes(m.toLowerCase()));
}

/** The source of a video; the library's have none written down. */
export const sourceOf = (v: { sourceId?: string }): string => v.sourceId ?? "local";

/** Display names of the installed sources, from their extensions. */
let sourceNames: Record<string, string> = {};

/** How long a Short may be, per source; mirrors the backend's `short_max_seconds`. */
let shortLimits: Record<string, number> = {};
export const DEFAULT_SHORT_MAX_SECONDS = 62;
/** Past this nothing is a Short, whatever its source; mirrors the backend. */
export const LONGEST_SHORT_SECONDS = 600;

export function setSourceNames(
  plugins: { id: string; name: string; media_types?: string[]; short_max_seconds?: number }[],
): void {
  const next: Record<string, string> = {};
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
  if (sourceId === "local") return translate("lib.sourceLocal");
  return sourceNames[sourceId] ?? (sourceId ? sourceId[0].toUpperCase() + sourceId.slice(1) : sourceId);
}

export function fromLocalVideo(v: VideoItem): UnifiedMediaItem {
  const mediaKind: MediaKind = isShortLength("local", v.duration) ? "short" : "video";
  return {
    key: v.path,
    sourceId: "local",
    sourceName: translate("lib.sourceLocal"),
    mediaKind,
    title: v.name,
    subtitle: v.ext.toUpperCase(),
    thumbnail: v.thumbnail,
    duration: v.duration,
    score: 1.0,
    tags: ["local", v.ext.toLowerCase()],
    details: { width: v.width, height: v.height },
    canDownload: false,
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
    duration: r.duration,
    score: r.score,
    tags: r.tags,
    details: pickDetails(r),
    canDownload: true,
  };
}

/** A Short known by little more than its link. */
export function shortOf(v: {
  url: string;
  sourceId: string;
  title: string;
  thumbnail: string | null;
  duration: number;
  uploader?: string | null;
  channel_url?: string | null;
}): UnifiedMediaItem {
  return fromRemoteSearch({
    id: v.url,
    plugin_id: v.sourceId,
    plugin_name: sourceLabel(v.sourceId),
    title: v.title,
    webpage_url: v.url,
    thumbnail: v.thumbnail,
    duration: v.duration,
    uploader: v.uploader ?? null,
    channel_url: v.channel_url,
    media_kind: "short",
    tags: [v.sourceId],
    score: 1,
  });
}

/** What a search in the library looks through. */
export const searchText = (v: VideoItem) => `${v.name} ${v.description ?? ""} ${v.tagsText ?? ""}`;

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
  const fits = matcher(query);
  const localMatches = rankMediaItems(localVideos.filter((v) => fits(searchText(v))).map(fromLocalVideo), query);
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

export function rankMediaItems(items: UnifiedMediaItem[], query: string): UnifiedMediaItem[] {
  const q = fold(query.trim());
  if (!q) return items;
  return [...items].sort((a, b) => {
    const aExact = fold(a.title).startsWith(q) ? 0.3 : 0;
    const bExact = fold(b.title).startsWith(q) ? 0.3 : 0;
    return b.score + bExact - (a.score + aExact);
  });
}
