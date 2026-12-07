import { describe, expect, it } from "vitest";
import { DICTS, type I18nKey } from "../i18n";
import {
  balancedSearchTree,
  fromLocalVideo,
  rankMediaItems,
  sourceLabel,
  suggestQueries,
} from "../media/adapter";
import { fmtDuration, fmtSize } from "../api";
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

  it("maps known extension IDs and capitalizes unknown ones", () => {
    expect(sourceLabel("soundcloud")).toBe("SoundCloud");
    expect(sourceLabel("twitch")).toBe("Twitch");
    expect(sourceLabel("customsource")).toBe("Customsource");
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
