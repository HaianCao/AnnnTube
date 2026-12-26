// @vitest-environment jsdom
import { beforeEach, expect, it } from "vitest";
import { mockIPC } from "@tauri-apps/api/mocks";
import { KEEP_SEARCHES_KEY } from "../prefs";
import { forgetSearch, recentSearches, rememberSearch } from "../recentSearches";
import { isEnough, isLink, suggestionsFor } from "../suggestions";
import type { VideoItem } from "../types";

const video = (name: string, more: Partial<VideoItem> = {}) => ({ name, path: `D:\\v\\${name}`, ...more }) as VideoItem;
const shown = (...args: Parameters<typeof suggestionsFor>) => suggestionsFor(...args).map((s) => `${s.kind}: ${s.text}`);

beforeEach(() => {
  localStorage.clear();
  mockIPC(() => undefined);
});

it("shows the last searches when nothing is typed", () => {
  const recent = Array.from({ length: 12 }, (_, i) => `search ${i}`);
  const got = shown("", recent, ["not this"], [video("nor this")]);
  expect(got).toHaveLength(8);
  expect(got[0]).toBe("recent: search 0");
});

it("mixes searches, offered words and videos, without repeats", () => {
  const videos = [video("Best lofi"), video("Lofi Girl"), video("Rock"), video("lofi girl", { sourceId: "tube" })];
  expect(shown("lofi", ["lofi rain", "rock", "LOFI"], ["lofi", "Lofi Rain", "lofi study"], videos)).toEqual([
    "recent: lofi rain",
    "online: lofi study",
    // One that starts with it first; the one in the library stands for both.
    "video: Lofi Girl",
    "video: Best lofi",
  ]);
  const many = Array.from({ length: 20 }, (_, i) => `lofi ${i}`);
  expect(suggestionsFor("lofi", many, many.map((m) => `${m} mix`), videos)).toHaveLength(10);
});

it("suggests nothing for a link, and no videos for one letter", () => {
  expect(shown("https://a.test/lofi", ["https://a.test/lofi 2"], [], [])).toEqual([]);
  expect(shown("l", ["lofi"], [], [video("lofi")])).toEqual(["recent: lofi"]);
  expect(isLink(" www.a.test")).toBe(true);
  expect(isLink("www")).toBe(false);
  expect(["a", "đ", "7", "音", "가", "lo"].map(isEnough)).toEqual([false, false, false, true, true, true]);
});

it("keeps searches, newest first, while the user lets it", () => {
  rememberSearch(" lofi ");
  rememberSearch("rock");
  rememberSearch("LOFI");
  expect(recentSearches()).toEqual(["LOFI", "rock"]);
  forgetSearch("LOFI");
  localStorage.setItem(KEEP_SEARCHES_KEY, "off");
  rememberSearch("jazz");
  expect(recentSearches()).toEqual(["rock"]);
  localStorage.setItem("annntube_recent_searches", "{broken");
  expect(recentSearches()).toEqual([]);
});
