// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mockWindows } from "@tauri-apps/api/mocks";
import { act, fireEvent, waitFor } from "@testing-library/react";
import App from "../../App";
import type { VideoItem } from "../../types";
import { fakeBackend, renderApp } from "./harness";

// Presses the app's buttons in any order, faster than the sources answer, and
// looks at what is left once everything has: the last thing asked for counts.

/** Numbers that look random and are the same for the same seed. */
function dice(seed: number) {
  let s = seed;
  return (n: number) => {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    return Math.floor((s / 2 ** 32) * n);
  };
}

const url = (id: string) => `https://tube.test/${id}`;
const item = (id: string, kind = "video") => ({
  id, plugin_id: "tube", plugin_name: "Tube", title: `Title ${id}`, webpage_url: url(id),
  thumbnail: null, duration: 600, uploader: null, media_kind: kind, tags: [], score: 1,
});
const local: VideoItem = {
  path: "D:\\v\\film.mp4", name: "Film", ext: "mp4", size: 1000, modified: 1, duration: 600,
  thumbnail: null, progress: 0, watched: false,
};

function start(roll: (n: number) => number) {
  mockWindows("main");
  const soon = <T,>(value: T) => new Promise<T>((r) => setTimeout(() => r(value), roll(8)));
  const list = Array.from({ length: 24 }, (_, i) => item(`e${i}`, i % 5 === 4 ? "short" : "video"));
  fakeBackend({
    "plugin:window|is_maximized": () => false,
    get_setting: () => "D:\\v",
    set_setting: () => null,
    app_paths: () => ({ default_root: "D:\\v" }),
    scan_videos: () => soon([local]),
    list_plugins: () => [{
      id: "tube", name: "Tube", version: "1.0.0", author: "a", kind: "source", description: "", domains: ["tube.test"],
      enabled: true, media_types: ["video", "short"], card_thumbnail_rules: [],
      capabilities: { search: true, recommend: true, resolve: true, download: true, collections: true, collection_search: true },
    }],
    list_remote_media: () => [],
    list_history: () => [{ path: local.path, watched_at: 1 }],
    plugin_recommendations: () => soon([item("h1"), item("h2"), item("s1", "short")]),
    plugin_search: () => soon([item("r1"), item("r2")]),
    plugin_search_collections: () => soon([item("list", "collection")]),
    plugin_link_kind: ({ url: u }) => soon(u === url("list") ? "playlist" : null),
    plugin_collection: ({ offset }) =>
      soon({ kind: "playlist", title: "List", plugin_name: "Tube", items: offset === 0 ? list : [item("e24"), item("e25")], has_more: offset === 0 }),
    plugin_related: () => soon([item("n1"), item("n2")]),
    plugin_resolve: ({ url: u }) => {
      const id = String(u).split("/").pop()!;
      const kind = /^s|^e(4|9|14|19)$/.test(id) ? "short" : "video";
      if (roll(12) === 0) return soon(null).then(() => Promise.reject("gone"));
      return soon({ ...item(id, kind), stream_url: `http://127.0.0.1/${id}-${roll(1e6)}`, subtitles: [] });
    },
    remote_proxy_url: ({ url: u }) => soon(u),
    upsert_media_meta: () => null,
    stream_url: () => "http://127.0.0.1/film",
    add_history: () => null,
    save_progress: () => null,
    get_progress: () => 0,
    get_storage_stats: () => null,
    fetch_marketplace_extensions: () => [],
  });
  return renderApp(<App />).container;
}

const NEXT = ".player-controls [title^='Next']";

/** What is on screen, once nothing is being looked up. */
type Check = (root: HTMLElement, steps: string) => void;
const player = (root: HTMLElement) => root.querySelector(".player-wrap");
const docked = (root: HTMLElement) => !!root.querySelector(".player-wrap.docked");
const shorts = (root: HTMLElement) => root.querySelector(".shorts-viewer");

/** One press, and what must be so afterwards; undefined when there is nothing to press. */
function press(root: HTMLElement, roll: (n: number) => number): [string, Check | null] | undefined {
  const pick = (selector: string) => {
    const all = root.querySelectorAll<HTMLElement>(selector);
    return all.length > 0 ? all[roll(all.length)] : null;
  };
  const search = (text: string) => {
    const box = root.querySelector<HTMLInputElement>(".search-box input")!;
    fireEvent.change(box, { target: { value: text } });
    fireEvent.keyDown(box, { key: "Enter" });
  };
  const click = (selector: string, check: Check | null): [string, Check | null] | undefined => {
    const el = pick(selector);
    if (!el) return undefined;
    fireEvent.click(el);
    return [selector, check];
  };
  const aPage: Check = (r, steps) => {
    expect(shorts(r), steps).toBeNull();
    if (player(r)) expect(docked(r), steps).toBe(true);
  };
  const nothing: Check = (r, steps) => {
    expect(shorts(r), steps).toBeNull();
    expect(player(r), steps).toBeNull();
  };
  switch (roll(13)) {
    case 0:
    case 1:
      return click("[data-tour^='nav-']", aPage);
    case 2:
      return click(".main .card .thumb-wrap", null);
    case 3: {
      const id = ["h1", "r2", "e0", "e3", "e23"][roll(5)];
      search(url(id));
      return [`link ${id}`, (r, steps) => {
        // A video that cannot be opened leaves things as they were.
        if (r.querySelector(".app-toast")?.textContent?.includes("gone")) return;
        expect(shorts(r), steps).toBeNull();
        expect(docked(r), steps).toBe(false);
        expect(r.querySelector(".player-title")?.textContent, steps).toBe(`Title ${id}`);
      }];
    }
    case 4:
      search("cats");
      return ["search", aPage];
    case 5:
      return click(".dock-btn:last-child", nothing) ?? click(".shorts-topbar .ghost-btn", nothing);
    case 6:
      return click(".dock-title", (r, steps) => expect(docked(r), steps).toBe(false));
    case 7:
      return click(".player-wrap:not(.docked) .player-back", aPage);
    case 8: {
      const video = root.querySelector(".player-box video");
      if (!video) return undefined;
      fireEvent(video, new Event(roll(3) === 0 ? "error" : "ended"));
      return ["ended", null];
    }
    case 9:
    case 10:
    case 11: {
      const was = docked(root);
      // The player's own next video keeps the size it has.
      return click(NEXT, (r, steps) => {
        if (was) expect(docked(r), steps).toBe(true);
      });
    }
    default:
      search(url("list"));
      return ["list", null];
  }
}

describe("pressing things in any order", () => {
  beforeEach(() => {
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => undefined);
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => undefined);
  });
  afterEach(() => vi.restoreAllMocks());

  it("an open list has the page to itself, and Home is back after it", async () => {
    const root = start(dice(1));
    const card = await waitFor(() => {
      const found = root.querySelector<HTMLElement>(".collection-card .thumb-wrap");
      expect(found && root.querySelector(".remote-section")).toBeTruthy();
      return found!;
    });
    fireEvent.click(card);
    await waitFor(() => expect(root.querySelector(".collection-page .card:not(.skeleton)")).toBeTruthy());
    expect(root.querySelector(".remote-section")).toBeNull();
    expect(root.querySelector(".collection-shelf")).toBeNull();
    fireEvent.click(root.querySelector(".collection-back button")!);
    await waitFor(() => expect(root.querySelector(".remote-section")).toBeTruthy());
  });

  const SEEDS = 5;
  it.each(Array.from({ length: SEEDS }, (_, i) => i + 1))("leaves what was asked for last (%i)", async (seed) => {
    const roll = dice(seed);
    const root = start(roll);
    await waitFor(() => expect(root.querySelector(".main .card")).toBeTruthy());
    const done: string[] = [];
    for (let round = 0; round < 6; round++) {
      let check: Check | null = null;
      // A video the user chose this round, which comes before the player's next.
      let chosen = false;
      for (let n = 1 + roll(5); n > 0; n--) {
        const pressed = press(root, roll);
        if (pressed) {
          done.push(pressed[0]);
          const own = pressed[0] === NEXT;
          check = own && chosen ? null : pressed[1];
          chosen ||= /^link|^list|card/.test(pressed[0]);
        }
        await act(() => new Promise((r) => setTimeout(r, roll(6))));
      }
      await act(() => new Promise((r) => setTimeout(r, 60)));
      // Said with a failure, so that it can be pressed again by hand.
      const steps = done.join(" > ");
      expect(!!player(root) && !!shorts(root), steps).toBe(false);
      expect(root.querySelector(".main")!.childElementCount, steps).toBeGreaterThan(0);
      check?.(root, steps);
      done.push("|");
    }
  });

  it("does not go on with a list once its video was closed", async () => {
    // Every die shows one: nothing fails, and answers take a moment.
    const root = start(() => 1);
    await waitFor(() => expect(root.querySelector(".main .card")).toBeTruthy());
    const open = (id: string) => {
      const box = root.querySelector<HTMLInputElement>(".search-box input")!;
      fireEvent.change(box, { target: { value: url(id) } });
      fireEvent.keyDown(box, { key: "Enter" });
    };
    open("list");
    await waitFor(() => expect(root.textContent).toContain("Title e23"));
    open("e23");
    await waitFor(() => expect(root.querySelector(".player-title")?.textContent).toBe("Title e23"));
    const wait = () => act(() => new Promise((r) => setTimeout(r, 60)));

    // Its next is on a page not loaded yet; the video is closed meanwhile.
    fireEvent.click(root.querySelector(".player-back")!);
    fireEvent.click(root.querySelector(NEXT)!);
    fireEvent.click(root.querySelector(".dock-btn:last-child")!);
    await wait();
    expect(player(root)).toBeNull();
    expect(root.textContent).toContain("Title e24");
  });
});
