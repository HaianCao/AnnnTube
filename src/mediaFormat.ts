/** Formatting for optional media details. Every helper returns null when there is nothing to show. */
import type { MediaDetails, RemoteMediaMeta, RemoteStreamInfo } from "./types";

function locale(lang: string): string {
  return lang === "vi" ? "vi-VN" : lang === "en" ? "en-US" : lang;
}

/** 455159 → "455 N" (vi) / "455K" (en). */
export function fmtCompact(n: number | null | undefined, lang: string): string | null {
  if (typeof n !== "number" || !Number.isFinite(n) || n < 0) return null;
  try {
    return new Intl.NumberFormat(locale(lang), { notation: "compact", maximumFractionDigits: 1 }).format(n);
  } catch {
    return String(n);
  }
}

/** 1234567 → "1.234.567" (vi) / "1,234,567" (en). */
export function fmtCount(n: number, lang: string): string {
  try {
    return n.toLocaleString(locale(lang));
  } catch {
    // An extension's language code the system does not know.
    return String(n);
  }
}

/** A card's second line: where it comes from and who made it, once when a
 * source gives no more than its own name. */
export function sourceLine(source: string, by: string | null | undefined): string {
  return by && by !== source ? `${source} · ${by}` : source;
}

/** A link as the interface compares it; the core also knows the sources' own
 * rules (`LinkKeys`). A library file's path stays as it is. */
export const sameLinkKey = (uri: string): string =>
  /^https?:\/\//i.test(uri) ? uri.toLowerCase().replace(/^https?:\/\/(www\.)?/, "").replace(/\/+$/, "") : uri;

export type DatePrecision = "day" | "month" | "year";

/** Parses the backend's `YYYY`, `YYYY-MM` or `YYYY-MM-DD` (UTC). */
export function parseUploadDate(raw: string | null | undefined): { date: Date; precision: DatePrecision } | null {
  const m = /^(\d{4})(?:-(\d{2})(?:-(\d{2}))?)?$/.exec((raw ?? "").trim());
  if (!m) return null;
  const y = Number(m[1]);
  const mo = m[2] ? Number(m[2]) : 1;
  const d = m[3] ? Number(m[3]) : 1;
  const date = new Date(Date.UTC(y, mo - 1, d));
  if (date.getUTCFullYear() !== y || date.getUTCMonth() !== mo - 1 || date.getUTCDate() !== d) return null;
  return { date, precision: m[3] ? "day" : m[2] ? "month" : "year" };
}

/** Full date, only as precise as the source: "08/12/2026", "tháng 12, 2026" or "1916". */
export function fmtUploadDate(raw: string | null | undefined, lang: string): string | null {
  const p = parseUploadDate(raw);
  if (!p) return null;
  if (p.precision === "year") return String(p.date.getUTCFullYear());
  const opts: Intl.DateTimeFormatOptions =
    p.precision === "month"
      ? { month: "long", year: "numeric", timeZone: "UTC" }
      : { day: "2-digit", month: "2-digit", year: "numeric", timeZone: "UTC" };
  try {
    return p.date.toLocaleDateString(locale(lang), opts);
  } catch {
    return raw ?? null;
  }
}

/** "1 tuần trước" / "1 week ago" for exact dates; falls back to the full date otherwise. */
export function fmtUploadAgo(raw: string | null | undefined, lang: string, now = Date.now()): string | null {
  const p = parseUploadDate(raw);
  if (!p) return null;
  if (p.precision !== "day") return fmtUploadDate(raw, lang);
  const days = Math.floor((now - p.date.getTime()) / 86_400_000);
  if (days < 0) return fmtUploadDate(raw, lang);
  const [value, unit]: [number, Intl.RelativeTimeFormatUnit] =
    days >= 365
      ? [Math.floor(days / 365), "year"]
      : days >= 30
        ? [Math.floor(days / 30), "month"]
        : days >= 7
          ? [Math.floor(days / 7), "week"]
          : [days, "day"];
  try {
    return new Intl.RelativeTimeFormat(locale(lang), { numeric: "auto" }).format(-value, unit);
  } catch {
    return fmtUploadDate(raw, lang);
  }
}

/** Resolution badge from the long and short side, so portrait video counts too. */
export function qualityLabel(width?: number | null, height?: number | null): string | null {
  if (!width || !height) return null;
  const long = Math.max(width, height);
  const short = Math.min(width, height);
  const tiers: [number, number, string][] = [
    [7680, 4320, "8K"],
    [3840, 2160, "4K"],
    [2560, 1440, "1440p"],
    [1920, 1080, "1080p"],
    [1280, 720, "720p"],
  ];
  for (const [l, s, label] of tiers) {
    if (long >= l || short >= s) return label;
  }
  return null;
}

/** Details worth keeping in history; the description is fetched again when played. */
export type StoredDetails = Omit<MediaDetails, "description"> & { uploader?: string | null };

export function detailsForStorage(info: RemoteStreamInfo | (MediaDetails & { uploader?: string | null })): string {
  const { description: _description, ...rest } = pickDetails(info);
  const stored: StoredDetails = { ...rest, uploader: info.uploader ?? null };
  return JSON.stringify(stored);
}

const DETAIL_KEYS = [
  "description",
  "upload_date",
  "view_count",
  "like_count",
  "comment_count",
  "channel_url",
  "channel_verified",
  "channel_followers",
  "live_status",
  "concurrent_viewers",
  "width",
  "height",
  "categories",
  "language",
] as const satisfies readonly (keyof MediaDetails)[];

/** On air now: it has no end, so downloading it would fill the disk. */
export const isLive = (details: MediaDetails | null | undefined) => details?.live_status === "is_live";

/** Copies only the MediaDetails fields out of a larger object. */
export function pickDetails(src: MediaDetails | null | undefined): MediaDetails {
  const out: MediaDetails = {};
  if (!src) return out;
  for (const k of DETAIL_KEYS) {
    if (src[k] !== undefined && src[k] !== null) (out as Record<string, unknown>)[k] = src[k];
  }
  return out;
}

/** Details saved with a history entry, tolerating rows written before details existed. */
export function storedDetails(m: RemoteMediaMeta): StoredDetails {
  const d = m.details;
  if (!d || typeof d !== "object") return {};
  return { ...pickDetails(d), uploader: typeof d.uploader === "string" ? d.uploader : null };
}

/** A source extension's rule for smaller card thumbnails (manifest `card_thumbnail_rules`). */
export interface ThumbnailRule {
  pattern: string;
  replace: string;
  /** Also rewrite Shorts thumbnails (portrait images). */
  shorts?: boolean;
}

let cardRules: { re: RegExp; replace: string; shorts: boolean }[] = [];

/**
 * Takes the card thumbnail rules of the installed extensions. A rule whose
 * pattern does not compile is skipped.
 */
export function setCardThumbnailRules(rules: ThumbnailRule[]): void {
  const next: typeof cardRules = [];
  for (const r of rules) {
    if (!r?.pattern || !r.replace?.startsWith("https://")) continue;
    try {
      next.push({ re: new RegExp(r.pattern), replace: r.replace, shorts: !!r.shorts });
    } catch {
      /* invalid pattern: ignore the rule */
    }
  }
  cardRules = next;
}

/**
 * Smaller thumbnail for a card, from the source extension's rules. Every
 * image on screen is kept decoded as raw pixels, and fast scrolling decodes
 * many at once: a 1280x720 image costs 3.7 MB, 480x360 0.7 MB and 320x180
 * 0.23 MB. Shorts keep the original unless a rule says otherwise, since a
 * site's small images are usually landscape.
 */
export function cardThumbnail(url: string | null | undefined, isShort = false): string | null {
  if (!url) return null;
  for (const r of cardRules) {
    if (isShort && !r.shorts) continue;
    if (r.re.test(url)) {
      const out = url.replace(r.re, r.replace);
      if (out.startsWith("https://")) return out;
    }
  }
  return url;
}

/** The day of a moment (milliseconds since 1970), as people of `lang` write it. */
export function fmtDate(ms: number, lang: string): string {
  if (!ms) return "";
  const opts: Intl.DateTimeFormatOptions = { day: "2-digit", month: "2-digit", year: "numeric" };
  try {
    return new Date(ms).toLocaleDateString(locale(lang), opts);
  } catch {
    // An extension's language code the system does not know.
    return new Date(ms).toLocaleDateString(undefined, opts);
  }
}
