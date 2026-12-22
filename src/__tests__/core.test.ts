/// <reference types="vite/client" />
import { describe, expect, it } from "vitest";
import { DICTS, translate, type I18nKey } from "../i18n";
import {
  balancedSearchTree,
  fromLocalVideo,
  rankMediaItems,
  sourceLabel,
  suggestQueries,
  isShortLength,
  setSourceNames,
} from "../media/adapter";
import { fmtDuration, fmtSize, type UpdateInfo } from "../api";
import { parseVolume } from "../prefs";
import { downloadAmount, formatBytes, pickNotes, progressPercent, usableCachedUpdate } from "../updates";
import { chunkRows } from "../components/VirtualGrid";
import { domainsOverlap, sharedDomains } from "../extensionDomains";
import { pressable } from "../a11y";
import { isInsideLibrary } from "../paths";
import { fmtCount, sourceLine } from "../mediaFormat";
import { menuOffset } from "../components/ContextMenu";
import { outputSize } from "../webglCas";
import type { RemoteMediaMeta, RemoteVideoItem, VideoItem } from "../types";

describe("i18n dictionary integrity", () => {
  const viKeys = Object.keys(DICTS.vi) as I18nKey[];
  const enKeys = Object.keys(DICTS.en) as I18nKey[];

  it("has identical keys across VI and EN", () => {
    expect(enKeys.sort()).toEqual(viKeys.sort());
  });

  it("has non-empty strings and matching interpolation placeholders", () => {
    const extractVars = (s: string) => [...s.matchAll(/\{([a-zA-Z0-9_]+)\}/g)].map((m) => m[1]).sort();
    for (const k of viKeys) {
      expect(DICTS.vi[k].trim().length, `vi:${k}`).toBeGreaterThan(0);
      expect(DICTS.en[k].trim().length, `en:${k}`).toBeGreaterThan(0);
      expect(extractVars(DICTS.en[k]), `placeholders mismatch for ${k}`).toEqual(
        extractVars(DICTS.vi[k]),
      );
    }
  });
});

describe("media adapter & balanced search tree", () => {
  const mkLocal = (name: string, duration: number, extra?: Partial<VideoItem>): VideoItem => ({
    path: `D:\\Videos\\${name}.mp4`,
    name,
    ext: "mp4",
    size: 1024 * 1024,
    duration,
    modified: 1700000000000,
    thumbnail: null,
    progress: 0,
    watched: false,
    ...extra,
  });

  const mkRemote = (pluginId: string, title: string, url: string, kind: "video" | "short" = "video"): RemoteVideoItem => ({
    id: url,
    plugin_id: pluginId,
    plugin_name: sourceLabel(pluginId),
    title,
    webpage_url: url,
    thumbnail: null,
    duration: kind === "short" ? 30 : 600,
    uploader: "Creator",
    media_kind: kind,
    tags: [pluginId],
    score: 1,
  });

  it("classifies local videos <= 62s as shorts and > 62s as video", () => {
    expect(fromLocalVideo(mkLocal("clip", 45)).mediaKind).toBe("short");
    expect(fromLocalVideo(mkLocal("clip62", 62)).mediaKind).toBe("short");
    expect(fromLocalVideo(mkLocal("episode", 1200)).mediaKind).toBe("video");
    expect(fromLocalVideo(mkLocal("unknown", 0)).mediaKind).toBe("video");
  });

  it("interleaves local and multiple remote sources fairly in balancedSearchTree", () => {
    const locals = [
      mkLocal("Anime Ep 1", 1400, { tagsText: "anime, action" }),
      mkLocal("Anime Ep 2", 1400),
    ];
    const remotes = [
      mkRemote("youtube", "Anime OP 1", "https://youtu.be/1"),
      mkRemote("youtube", "Anime OP 2", "https://youtu.be/2"),
      mkRemote("bilibili", "Anime PV 1", "https://bilibili.com/1"),
    ];
    const merged = balancedSearchTree("anime", locals, remotes);
    expect(merged.slice(0, 3).map((x) => x.sourceId)).toEqual(["local", "youtube", "bilibili"]);
    expect(merged).toHaveLength(5);
  });

  it("matches local description and tags in balancedSearchTree", () => {
    const locals = [mkLocal("IMG_001", 100, { description: "Chuyến đi Đà Lạt", tagsText: "travel, vlog" })];
    expect(balancedSearchTree("đà lạt", locals, [])).toHaveLength(1);
    expect(balancedSearchTree("vlog", locals, [])).toHaveLength(1);
    expect(balancedSearchTree("cooking", locals, [])).toHaveLength(0);
  });

  it("suggests deduplicated titles and strips .annntube suffix", () => {
    const locals = [mkLocal("Naruto Ep 1.annntube", 1200), mkLocal("Naruto Ep 1", 1200)];
    const metas: RemoteMediaMeta[] = [
      {
        uri: "https://youtu.be/x",
        source_id: "youtube",
        title: "Naruto OST",
        thumbnail: null,
        duration: 240,
        progress: 0,
        watched: false,
        updated_at: 1,
      },
    ];
    expect(suggestQueries("naruto", locals, metas)).toEqual(["Naruto Ep 1", "Naruto OST"]);
    expect(suggestQueries("n", locals, metas)).toEqual([]);
  });

  it("names sources after their installed extension and capitalizes unknown ones", async () => {
    const { setSourceNames } = await import("../media/adapter");
    setSourceNames([{ id: "soundcloud", name: "SoundCloud" }, { id: "twitch", name: "Twitch" }]);
    expect(sourceLabel("soundcloud")).toBe("SoundCloud");
    expect(sourceLabel("twitch")).toBe("Twitch");
    expect(sourceLabel("customsource")).toBe("Customsource");
    expect(sourceLabel("local")).toBe(translate("lib.sourceLocal"));
    setSourceNames([]);
  });

  it("ranks prefix matches above substring matches", () => {
    const items = [
      fromLocalVideo(mkLocal("Best Rust Tutorial", 600)),
      fromLocalVideo(mkLocal("Rust Crash Course", 600)),
    ];
    const ranked = rankMediaItems(items, "rust");
    expect(ranked[0].title).toBe("Rust Crash Course");
  });
});

describe("formatting utilities", () => {
  it("formats durations cleanly across edge cases", () => {
    expect(fmtDuration(0)).toBe("");
    expect(fmtDuration(-5)).toBe("");
    expect(fmtDuration(NaN)).toBe("");
    expect(fmtDuration(65)).toBe("1:05");
    expect(fmtDuration(3661)).toBe("1:01:01");
  });

  it("formats byte sizes cleanly", () => {
    expect(fmtSize(512)).toBe("512 B");
    expect(fmtSize(1024 * 1024)).toBe("1.0 MB");
    expect(fmtSize(2.5 * 1024 ** 3)).toBe("2.5 GB");
  });
});

describe("capabilities fallback", () => {
  it("assumes a full desktop on desktop user agents", async () => {
    const { guessCapabilities } = await import("../capabilities");
    const c = guessCapabilities("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130 Safari/537.36");
    expect(c.desktop).toBe(true);
    expect(c.compress).toBe(true);
    expect(c.window_controls).toBe(true);
  });

  it("hides desktop-only features on Android phones and TV boxes", async () => {
    const { guessCapabilities } = await import("../capabilities");
    const c = guessCapabilities("Mozilla/5.0 (Linux; Android 12; BRAVIA 4K) AppleWebKit/537.36 Chrome/120 Safari/537.36");
    expect(c.os).toBe("android");
    expect(c.desktop).toBe(false);
    expect(c.compress).toBe(false);
    expect(c.browser_cookies).toBe(false);
    expect(c.window_controls).toBe(false);
    expect(c.trash).toBe(false);
  });
});

describe("library destination check", () => {
  it("accepts the library folder and its subfolders only", async () => {
    const { isInsideLibrary } = await import("../paths");
    const root = "D:\\AnnnTube\\AnnnTube\\videos";
    expect(isInsideLibrary("D:\\AnnnTube\\AnnnTube\\videos", root)).toBe(true);
    expect(isInsideLibrary("d:/annntube/annntube/videos/Anime/", root)).toBe(true);
    expect(isInsideLibrary("D:\\AnnnTube\\AnnnTube\\videos-old", root)).toBe(false);
    expect(isInsideLibrary("C:\\Users\\me\\Desktop", root)).toBe(false);
    expect(isInsideLibrary("C:\\anything", "")).toBe(true);
  });
});

describe("media detail formatting", () => {
  it("formats upload dates only as precisely as the source", async () => {
    const { fmtUploadDate, fmtUploadAgo, parseUploadDate } = await import("../mediaFormat");
    expect(fmtUploadDate("2026-12-08", "vi")).toBe("08/12/2026");
    expect(fmtUploadDate("1916", "en")).toBe("1916");
    expect(fmtUploadDate("2026-12", "en")).toBe("December 2026");
    expect(fmtUploadDate("2026-02-30", "vi")).toBeNull();
    expect(fmtUploadDate(null, "vi")).toBeNull();
    expect(parseUploadDate("12/08/2026")).toBeNull();
    const now = Date.UTC(2026, 11, 15, 12);
    expect(fmtUploadAgo("2026-12-08", "en", now)).toBe("last week");
    expect(fmtUploadAgo("2026-12-15", "en", now)).toBe("today");
    expect(fmtUploadAgo("2023-01-01", "en", now)).toBe("3 years ago");
    expect(fmtUploadAgo("2006", "en", now)).toBe("2006");
  });

  it("labels resolution and compacts counts", async () => {
    const { qualityLabel, fmtCompact } = await import("../mediaFormat");
    expect(qualityLabel(3840, 2160)).toBe("4K");
    expect(qualityLabel(720, 1280)).toBe("720p");
    expect(qualityLabel(1920, 800)).toBe("1080p");
    expect(qualityLabel(640, 360)).toBeNull();
    expect(qualityLabel(null, 1080)).toBeNull();
    expect(fmtCompact(455159, "en")).toBe("455.2K");
    expect(fmtCompact(-1, "en")).toBeNull();
    expect(fmtCompact(undefined, "vi")).toBeNull();
  });

  it("stores history details without the description and reads old rows", async () => {
    const { detailsForStorage, storedDetails } = await import("../mediaFormat");
    const json = detailsForStorage({
      plugin_id: "youtube", title: "t", stream_url: "https://x", webpage_url: "https://y",
      thumbnail: null, duration: 10, uploader: "Kênh", description: "long text",
      view_count: 5, channel_verified: true, upload_date: "2026-12-08",
    });
    const parsed = JSON.parse(json);
    expect(parsed.description).toBeUndefined();
    expect(parsed).toMatchObject({ uploader: "Kênh", view_count: 5, channel_verified: true });
    const base = { uri: "u", source_id: "youtube", title: "t", thumbnail: null, duration: 1, progress: 0, watched: false, updated_at: 1 };
    expect(storedDetails({ ...base, details: null })).toEqual({});
    expect(storedDetails({ ...base, details: { uploader: "A", view_count: 2 } })).toEqual({ uploader: "A", view_count: 2 });
  });

  it("uses the extension's smaller thumbnail for 16:9 cards only", async () => {
    const { cardThumbnail, setCardThumbnailRules } = await import("../mediaFormat");
    const big = "https://i.ytimg.com/vi/6LaF9SWQkyE/maxresdefault.jpg";
    setCardThumbnailRules([]);
    expect(cardThumbnail(big)).toBe(big);
    // The rule the YouTube extension ships (extensions/youtube/manifest.json).
    setCardThumbnailRules([
      { pattern: "[", replace: "https://bad" },
      {
        pattern:
          "^https?://i\\.ytimg\\.com/(?:vi|vi_webp)/([\\w-]{11})/(?:maxresdefault|sddefault|hq720|hqdefault)\\.(?:jpg|webp)(?:\\?.*)?$",
        replace: "https://i.ytimg.com/vi/$1/mqdefault.jpg",
      },
    ]);
    const mq = "https://i.ytimg.com/vi/6LaF9SWQkyE/mqdefault.jpg";
    expect(cardThumbnail("https://i.ytimg.com/vi/6LaF9SWQkyE/maxresdefault.jpg")).toBe(mq);
    expect(cardThumbnail("https://i.ytimg.com/vi_webp/6LaF9SWQkyE/maxresdefault.webp")).toBe(mq);
    expect(cardThumbnail("https://i.ytimg.com/vi/6LaF9SWQkyE/hq720.jpg?sqp=-oaymwEc&rs=AOn4")).toBe(mq);
    expect(cardThumbnail("https://i.ytimg.com/vi/6LaF9SWQkyE/hqdefault.jpg?sqp=x")).toBe(mq);
    expect(cardThumbnail("https://i.ytimg.com/vi/6LaF9SWQkyE/maxresdefault.jpg", true)).toContain("maxresdefault");
    expect(cardThumbnail(mq)).toBe(mq);
    expect(cardThumbnail("http://i0.hdslb.com/bfs/archive/a.jpg")).toBe("http://i0.hdslb.com/bfs/archive/a.jpg");
    expect(cardThumbnail(null)).toBeNull();
    setCardThumbnailRules([]);
  });

  it("never stacks Shorts shelves without videos between them", async () => {
    const { planRecBlocks } = await import("../homeLayout");
    const kinds = (b: { kind: string }[]) => b.map((x) => x.kind[0]).join("");
    // Many more Shorts than videos: one shelf per video block, the rest wait.
    const many = planRecBlocks(20, 60, 3, 5, true);
    expect(kinds(many)).toBe("vsvs");
    expect(many[2]).toEqual({ kind: "videos", start: 9, count: 9 });
    // End of the feed: the last partial block is shown, then one shelf.
    expect(kinds(planRecBlocks(20, 60, 3, 5, false))).toBe("vsvsvs");
    expect(planRecBlocks(20, 60, 3, 5, false)[4]).toEqual({ kind: "videos", start: 18, count: 2 });
    // While more can load, only full rows and full shelves.
    expect(planRecBlocks(10, 3, 3, 5, true)).toEqual([{ kind: "videos", start: 0, count: 9 }]);
    // A first load smaller than a row still shows; a feed of Shorts only shows one shelf.
    expect(planRecBlocks(2, 0, 3, 5, true)).toEqual([{ kind: "videos", start: 0, count: 2 }]);
    expect(planRecBlocks(0, 12, 3, 5, true)).toEqual([{ kind: "shorts", start: 0, count: 5 }]);
    expect(planRecBlocks(0, 0, 3, 5, true)).toEqual([]);
  });

  it("only adds Home rows below what is already shown", async () => {
    const { planRecBlocks } = await import("../homeLayout");
    const kinds = (b: { kind: string }[]) => b.map((x) => x.kind[0]).join("");
    // Two rows of videos and plenty of Shorts: no shelf until the block is full,
    // otherwise the third row would later appear above the shelf.
    const first = planRecBlocks(6, 10, 3, 5, true);
    expect(first).toEqual([{ kind: "videos", start: 0, count: 6 }]);
    const second = planRecBlocks(15, 10, 3, 5, true, 3, first);
    expect(kinds(second)).toBe("vsv");
    expect(second[2]).toEqual({ kind: "videos", start: 9, count: 6 });
    // A shelf that could not be filled is not pushed in later above newer rows.
    expect(kinds(planRecBlocks(12, 2, 3, 5, true))).toBe("vv");
    const thin2 = planRecBlocks(21, 12, 3, 5, true, 3, planRecBlocks(18, 2, 3, 5, true));
    expect(kinds(thin2)).toBe("vvsv");
    expect(thin2.slice(0, 2)).toEqual(planRecBlocks(18, 2, 3, 5, true));
    // Nor above a block that is still growing: Shorts often come after the videos.
    const late = planRecBlocks(15, 0, 3, 5, true);
    expect(kinds(late)).toBe("vv");
    expect(kinds(planRecBlocks(17, 14, 3, 5, true, 3, late))).toBe("vv");
    expect(kinds(planRecBlocks(24, 14, 3, 5, true, 3, late))).toBe("vvsv");
    // Every earlier block stays the same as the feed grows.
    let shown = planRecBlocks(9, 0, 3, 5, true);
    for (const [v, s] of [[12, 3], [20, 9], [27, 14], [40, 30]]) {
      const next = planRecBlocks(v, s, 3, 5, true, 3, shown);
      const kept = shown.filter((b, i) => !(i === shown.length - 1 && b.kind === "videos" && b.count < 9));
      expect(next.slice(0, kept.length)).toEqual(kept);
      shown = next;
    }
    // Planning again from its own result changes nothing.
    expect(planRecBlocks(40, 30, 3, 5, true, 3, shown)).toEqual(shown);
  });

  it("pages Continue Watching one row at a time", async () => {
    const { pageInfo } = await import("../components/PagedRow");
    expect(pageInfo(7, 3, 0)).toEqual({ pages: 3, page: 0 });
    expect(pageInfo(7, 3, 5)).toEqual({ pages: 3, page: 2 });
    expect(pageInfo(3, 3, 1)).toEqual({ pages: 1, page: 0 });
    expect(pageInfo(0, 3, 0)).toEqual({ pages: 1, page: 0 });
  });
});

describe("app updates", () => {
  const info = (over: Partial<UpdateInfo> = {}): UpdateInfo => ({
    current: "0.1.0",
    available: true,
    required: true,
    version: "0.2.0",
    date: null,
    notes: {},
    size: null,
    ...over,
  });

  it("picks notes in the UI language with fallbacks", () => {
    const notes = { vi: ["a"], en: ["b"], ja: ["c"] };
    expect(pickNotes(notes, "vi")).toEqual(["a"]);
    expect(pickNotes(notes, "fr")).toEqual(["b"]);
    expect(pickNotes({ ja: ["c"] }, "vi")).toEqual(["c"]);
    expect(pickNotes(undefined, "vi")).toEqual([]);
  });

  it("keeps a cached update only for the version it was checked from", () => {
    expect(usableCachedUpdate(info(), "0.1.0")?.version).toBe("0.2.0");
    expect(usableCachedUpdate(info(), "0.2.0")).toBeNull();
    expect(usableCachedUpdate(info({ available: false }), "0.1.0")).toBeNull();
    expect(usableCachedUpdate(null, "0.1.0")).toBeNull();
  });

  it("formats progress", () => {
    expect(progressPercent(50, 200)).toBe(25);
    expect(progressPercent(10, null)).toBeNull();
    expect(progressPercent(300, 200)).toBe(100);
    expect(formatBytes(23_676_803)).toBe("22.6 MB");
    expect(formatBytes(0)).toBe("");
    expect(formatBytes(3 * 1024 ** 3)).toBe("3.00 GB");
    const left = (c: string) => `${c} left`;
    expect(downloadAmount({ downloaded: 50 * 1024 ** 2, total: 200 * 1024 ** 2, speed: 2 * 1024 ** 2, eta: 75 }, left)).toBe(
      "50.0 MB / 200.0 MB · 2.0 MB/s · 1:15 left",
    );
    expect(downloadAmount({ downloaded: 5 * 1024 ** 2, total: null, speed: null, eta: null }, left)).toBe("5.0 MB");
    expect(downloadAmount({}, left)).toBe("");
  });
});

describe("windowed card grids", () => {
  it("splits cards into rows of the column count", () => {
    expect(chunkRows([1, 2, 3, 4, 5], 2)).toEqual([[1, 2], [3, 4], [5]]);
    expect(chunkRows([1, 2, 3], 4)).toEqual([[1, 2, 3]]);
    expect(chunkRows([], 3)).toEqual([]);
    expect(chunkRows([1, 2], 0)).toEqual([[1], [2]]);
  });
});

describe("Shorts by length", () => {
  it("follows each source's own rule", () => {
    setSourceNames([
      { id: "tube", name: "Tube", media_types: ["video", "short"] },
      { id: "films", name: "Films", media_types: ["video"] },
      { id: "clips", name: "Clips", media_types: ["short"], short_max_seconds: 180 },
    ]);
    expect(isShortLength("tube", 50)).toBe(true);
    expect(isShortLength("tube", 70)).toBe(false);
    // A film site without Shorts: a trailer stays a video.
    expect(isShortLength("films", 50)).toBe(false);
    expect(isShortLength("clips", 170)).toBe(true);
    expect(isShortLength("unknown", 50)).toBe(true);
    expect(isShortLength("tube", 0)).toBe(false);
    setSourceNames([]);
  });
});

describe("theme values", () => {
  it("keep colours and gradients but nothing that loads", async () => {
    const { isSafeThemeValue } = await import("../theme");
    for (const ok of ["#1a1a2e", "rgba(0, 0, 0, 0.5)", "linear-gradient(90deg, #000, var(--accent))", "'Inter', sans-serif"]) {
      expect(isSafeThemeValue(ok), ok).toBe(true);
    }
    for (const bad of ["url(https://evil.com/x.png)", "URL (x)", "-webkit-image-set(url(a) 1x)", "\\75 rl(x)", "red; x: y", ""]) {
      expect(isSafeThemeValue(bad), bad).toBe(false);
    }
  });
});

describe("messages from the core", () => {
  // Every err!("key") and capability name in the Rust code, read from its source.
  const rust = import.meta.glob("../../src-tauri/src/**/*.rs", { query: "?raw", import: "default", eager: true }) as Record<string, string>;
  const codes = new Set<string>();
  for (const src of Object.values(rust)) {
    const code = src.split("#[cfg(test)]")[0];
    for (const m of code.matchAll(/err!\(\s*"([\w.]+)"/g)) codes.add(m[1]);
    for (const m of code.matchAll(/require\([^;]*?,\s*"(\w+)",?\s*\)/g)) codes.add(`feature.${m[1]}`);
  }

  it("all have a text in Vietnamese and English", () => {
    expect(codes.size).toBeGreaterThan(40);
    for (const code of codes) {
      expect(DICTS.vi[`err.${code}` as I18nKey], code).toBeTruthy();
      expect(DICTS.en[`err.${code}` as I18nKey], code).toBeTruthy();
    }
  });

  it("are shown in the language in use, with what they wrap", async () => {
    const { errorText, isErrorCode } = await import("../i18n");
    const inner = JSON.stringify({ err: "process.start", p: { e: "not found" } });
    const outer = JSON.stringify({ err: "search.failed", p: { source: "YouTube", e: inner } });
    expect(errorText(outer)).toBe("Searching YouTube failed (Could not start the process: not found)");
    expect(errorText("plain text from an extension")).toBe("plain text from an extension");
    expect(errorText(JSON.stringify({ err: "no.such.code", p: { e: "x" } }))).toBe("no.such.code: x");
    const cancelled = JSON.stringify({ err: "download.cancelled", p: {} });
    expect(isErrorCode(cancelled, "download.cancelled")).toBe(true);
    expect(isErrorCode(errorText(cancelled), "download.cancelled")).toBe(true);
    expect(isErrorCode("Download failed", "download.cancelled")).toBe(false);
  });
});

describe("extensions sharing sites", () => {
  const ext = (id: string, name: string, domains: string[], enabled = true) => ({ id, name, domains, enabled });

  it("matches a domain and its subdomains, as links are matched", () => {
    expect(domainsOverlap("youtube.com", "youtube.com")).toBe(true);
    expect(domainsOverlap("m.youtube.com", "YouTube.com")).toBe(true);
    expect(domainsOverlap("youtube.com", "notyoutube.com")).toBe(false);
    expect(domainsOverlap("", "youtube.com")).toBe(false);
  });

  it("names the others and which one a pasted link opens with", () => {
    const self = ext("z-tube", "Z Tube", ["youtube.com", "z.test"]);
    const installed = [
      self,
      ext("youtube", "YouTube", ["youtube.com", "youtu.be"]),
      ext("vimeo", "Vimeo", ["vimeo.com"]),
    ];
    expect(sharedDomains(self, installed)).toEqual({
      others: [{ name: "YouTube", domains: ["youtube.com"] }],
      pastedOpensWith: "YouTube",
    });
    // Turned off, it no longer takes pasted links.
    const off = installed.map((p) => (p.id === "youtube" ? { ...p, enabled: false } : p));
    expect(sharedDomains(self, off)?.pastedOpensWith).toBe("Z Tube");
    expect(sharedDomains(ext("vimeo", "Vimeo", ["vimeo.com"]), installed)).toBeNull();
  });
});

describe("elements that work as buttons", () => {
  it("are reached with Tab and pressed with Enter or Space, not from inside", () => {
    let pressed = 0;
    const p = pressable(() => pressed++, "Play x");
    expect(p).toMatchObject({ role: "button", tabIndex: 0, "aria-label": "Play x" });
    const key = (key: string, inside = false) => {
      const el = {};
      let prevented = false;
      p.onKeyDown({ key, target: inside ? {} : el, currentTarget: el, preventDefault: () => (prevented = true) } as never);
      return prevented;
    };
    expect(key("Enter")).toBe(true);
    expect(key(" ")).toBe(true);
    expect(key("a")).toBe(false);
    expect(key("Enter", true)).toBe(false);
    expect(pressed).toBe(2);
  });
});

describe("parseVolume", () => {
  it("plays at 0.8 until a volume was saved", () => {
    expect(parseVolume(null)).toBe(0.8);
    expect(parseVolume(undefined)).toBe(0.8);
    expect(parseVolume("")).toBe(0.8);
  });
  it("keeps a saved volume, silence included", () => {
    expect(parseVolume("0.35")).toBe(0.35);
    expect(parseVolume("0")).toBe(0);
    expect(parseVolume("1")).toBe(1);
  });
  it("ignores what is not a volume", () => {
    expect(parseVolume("loud")).toBe(0.8);
    expect(parseVolume("1.5")).toBe(0.8);
    expect(parseVolume("-0.1")).toBe(0.8);
  });
});

describe("isInsideLibrary on each system", () => {
  it("ignores case and slashes only on Windows paths", () => {
    expect(isInsideLibrary("d:/videos/Anime", "D:\\Videos")).toBe(true);
    expect(isInsideLibrary("D:\\Videos2", "D:\\Videos")).toBe(false);
    expect(isInsideLibrary("/home/me/videos/a", "/home/me/videos/")).toBe(true);
    expect(isInsideLibrary("/home/me/Videos", "/home/me/videos")).toBe(false);
    expect(isInsideLibrary("/home/me/videos2", "/home/me/videos")).toBe(false);
  });
});

describe("the enhanced picture's size", () => {
  it("fills the box in the video's proportions, within the limits", () => {
    expect(outputSize(1280, 720, 1920, 1080)).toEqual({ width: 1920, height: 1080 });
    // Not below the video's own size.
    expect(outputSize(1920, 1080, 640, 360)).toEqual({ width: 1920, height: 1080 });
    expect(outputSize(3840, 2160, 3840, 2160)).toEqual({ width: 2560, height: 1440 });
    // Portrait and 4:3 keep their shape past the limits too.
    expect(outputSize(1080, 1920, 1920, 1080)).toEqual({ width: 1080, height: 1920 });
    expect(outputSize(2880, 2160, 1920, 1080)).toEqual({ width: 1920, height: 1440 });
    // A box not laid out yet.
    expect(outputSize(640, 360, 0, 0)).toEqual({ width: 640, height: 360 });
  });
});

describe("context menus", () => {
  it("stay inside the window", () => {
    expect(menuOffset(100, 200, 800)).toBe(100);
    expect(menuOffset(700, 200, 800)).toBe(592);
    expect(menuOffset(700, 900, 800)).toBe(8);
  });
});

describe("card and counter texts", () => {
  it("names a source once", () => {
    expect(sourceLine("Niconico", "Niconico")).toBe("Niconico");
    expect(sourceLine("Niconico", null)).toBe("Niconico");
    expect(sourceLine("Niconico", "Someone")).toBe("Niconico · Someone");
  });
  it("counts in any language code, also one the system refuses", () => {
    expect(fmtCount(1234567, "vi")).toBe("1.234.567");
    expect(fmtCount(1234567, "en")).toBe("1,234,567");
    expect(fmtCount(1234, "not a code")).toBe("1234");
  });
});
