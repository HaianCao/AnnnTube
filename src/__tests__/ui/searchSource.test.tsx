// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from "vitest";
import { mockWindows } from "@tauri-apps/api/mocks";
import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import App from "../../App";
import type { RemoteVideoItem, VideoItem } from "../../types";
import { fakeBackend, renderApp } from "./harness";

const NAMES: Record<string, string> = { tube: "Tube", clips: "Clips", waves: "Waves" };
const found = (id: string) =>
  ({
    id, title: `Cats on ${NAMES[id]}`, webpage_url: `https://${id}.test/cats`, duration: 60, thumbnail: null,
    uploader: "a", media_kind: "video", plugin_id: id, plugin_name: NAMES[id],
  }) as unknown as RemoteVideoItem;

/** The app with three sources; "waves" finds nothing when all are asked. */
async function start(library: VideoItem[] = []) {
  mockWindows("main");
  const backend = fakeBackend({
    "plugin:window|is_maximized": () => false,
    get_setting: () => "D:\\v",
    app_paths: () => ({ default_root: "D:\\v" }),
    scan_videos: () => library,
    list_plugins: () =>
      Object.entries(NAMES).map(([id, name]) => ({
        id, name, version: "1.0.0", author: "a", kind: "source", description: "", domains: [`${id}.test`],
        enabled: true, media_types: ["video"], card_thumbnail_rules: [],
        capabilities: { search: true, recommend: true, resolve: true, download: true, collections: true, collection_search: true },
      })),
    list_remote_media: () => [],
    list_history: () => [],
    plugin_recommendations: () => [],
    plugin_search: ({ source }) => (source ? [found(String(source))] : [found("tube"), found("clips")]),
    plugin_search_collections: () => [],
  });
  const { container } = renderApp(<App />);
  await screen.findByRole("tab", { name: "Tube" });
  const search = () => {
    const box = container.querySelector<HTMLInputElement>(".search-box input")!;
    fireEvent.change(box, { target: { value: "cats" } });
    fireEvent.keyDown(box, { key: "Enter" });
  };
  const choose = (name: string) => fireEvent.click(screen.getByRole("tab", { name }));
  const asked = () => backend.of("plugin_search").map((a) => a.source);
  return { backend, search, choose, asked };
}
const settle = () => act(() => new Promise((r) => setTimeout(r, 30)));

describe("searching with a source chosen", () => {
  beforeEach(() => localStorage.clear());

  it("asks only that source, for its lists too", async () => {
    const { backend, search, choose, asked } = await start();
    choose("Tube");
    search();
    await screen.findByText("Cats on Tube");
    expect(asked()).toEqual(["tube"]);
    expect(backend.of("plugin_search_collections").filter((a) => a.query === "cats").map((a) => a.source)).toEqual(["tube"]);

    // Another one, then everybody: each is asked in turn.
    choose("Clips");
    await screen.findByText("Cats on Clips");
    expect(screen.queryByText("Cats on Tube")).toBeNull();
    choose("All sources");
    await screen.findByText("Cats on Tube");
    expect(asked()).toEqual(["tube", "clips", null]);
  });

  it("does not ask again for what all of them already gave", async () => {
    const { search, choose, asked } = await start();
    search();
    await screen.findByText("Cats on Tube");
    choose("Clips");
    await waitFor(() => expect(screen.queryByText("Cats on Tube")).toBeNull());
    await settle();
    expect(screen.getByText("Cats on Clips")).toBeTruthy();
    expect(asked()).toEqual([null]);
    // This one gave nothing then.
    choose("Waves");
    await screen.findByText("Cats on Waves");
    expect(asked()).toEqual([null, "waves"]);
  });

  it("asks nobody for the user's own videos", async () => {
    const { search, choose, asked } = await start();
    choose("On this device");
    search();
    await settle();
    expect(asked()).toEqual([]);
  });
});

it.each([
  { has: "a film", seconds: [600], says: "Film 600" },
  { has: "only short ones", seconds: [60], says: /so they are under Shorts/ },
  { has: "nothing", seconds: [], says: /No videos found in this folder/ },
])("shows the library on Home when only it is chosen: $has", async ({ seconds, says }) => {
  const own = seconds.map((duration) => ({
    path: `D:\\v\\${duration}.mp4`, name: `Film ${duration}`, ext: "mp4", size: 1000, modified: 1, duration,
  }));
  const { choose } = await start(own as unknown as VideoItem[]);
  choose("On this device");
  expect(await screen.findByText(says)).toBeTruthy();
});

it("opens a link pasted into the window, and leaves a text box alone", async () => {
  const { backend } = await start();
  const link = "https://tube.test/cats";
  const paste = (el: Element, text: string) => fireEvent.paste(el, { clipboardData: { getData: () => text } });
  paste(document.querySelector(".search-box input")!, link);
  paste(document.body, "just words");
  await settle();
  expect(backend.of("plugin_resolve")).toEqual([]);
  paste(document.body, ` ${link}\n`);
  await waitFor(() => expect(backend.of("plugin_resolve").map((a) => a.url)).toEqual([link]));
});
