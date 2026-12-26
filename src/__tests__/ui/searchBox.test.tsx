// @vitest-environment jsdom
import { expect, it } from "vitest";
import { mockWindows } from "@tauri-apps/api/mocks";
import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import App from "../../App";
import { SearchSettingsCard } from "../../components/SearchSettingsCard";
import { ONLINE_SUGGESTIONS_KEY, prefOn } from "../../prefs";
import { recentSearches, rememberSearch } from "../../recentSearches";
import { fakeBackend, renderApp } from "./harness";

/** The app with a source that offers words and one that does not. */
async function start() {
  mockWindows("main");
  const source = (id: string, name: string, suggest: boolean) => ({
    id, name, version: "1.0.0", author: "a", kind: "source", description: "", domains: [`${id}.test`],
    enabled: true, media_types: ["video"], card_thumbnail_rules: [],
    capabilities: { search: true, recommend: true, resolve: true, download: true, suggest },
  });
  const backend = fakeBackend({
    "plugin:window|is_maximized": () => false,
    get_setting: () => "D:\\v",
    set_setting: () => undefined,
    app_paths: () => ({ default_root: "D:\\v" }),
    scan_videos: () => [],
    list_plugins: () => [source("tube", "Tube", true), source("clips", "Clips", false)],
    list_remote_media: () => [
      {
        uri: "https://tube.test/1", source_id: "tube", title: "Lofi hôm qua", thumbnail: null, duration: 600,
        progress: 0, watched: true, updated_at: 1, media_kind: "video",
      },
    ],
    list_history: () => [],
    plugin_recommendations: () => [],
    plugin_search: () => [],
    plugin_play_url: () => new Promise(() => undefined),
    search_suggestions: ({ query }) => [`${String(query)} chill`, `${String(query)} girl`],
  });
  const { container } = renderApp(<App />);
  await screen.findByRole("tab", { name: "Tube" });
  const box = container.querySelector<HTMLInputElement>(".search-box input")!;
  const type = (value: string) => {
    fireEvent.focus(box);
    fireEvent.change(box, { target: { value } });
  };
  const key = (name: string) => fireEvent.keyDown(box, { key: name });
  const options = () => screen.queryAllByRole("option").map((o) => o.querySelector(".search-suggest-text")!.textContent);
  const chosen = () => screen.queryByRole("option", { selected: true })?.querySelector(".search-suggest-text")?.textContent;
  return { backend, box, type, key, options, chosen };
}
const settle = () => act(() => new Promise((r) => setTimeout(r, 300)));

it("goes through what is suggested with the keyboard", async () => {
  const { backend, box, type, key, options, chosen } = await start();
  type("lo");
  type("lofi");
  await waitFor(() => expect(options()).toEqual(["lofi chill", "lofi girl", "Lofi hôm qua"]));
  // Asked once the user paused, not for each letter.
  expect(backend.of("search_suggestions")).toEqual([{ query: "lofi", source: null }]);
  expect(chosen()).toBeUndefined();
  key("ArrowUp");
  expect(chosen()).toBe("Lofi hôm qua");
  key("ArrowDown");
  expect(chosen()).toBeUndefined();
  key("ArrowDown");
  key("ArrowDown");
  expect(chosen()).toBe("lofi girl");
  key("Escape");
  expect(options()).toEqual([]);
  key("ArrowDown");
  key("ArrowDown");
  key("Enter");
  await waitFor(() => expect(backend.of("plugin_search")[0]?.query).toBe("lofi chill"));
  expect(box.value).toBe("lofi chill");
  expect(options()).toEqual([]);

  // It is there the next time, until the user takes it out.
  type("");
  expect(options()).toEqual(["lofi chill"]);
  fireEvent.click(screen.getByTitle("Remove from search history"));
  expect(options()).toEqual([]);
});

it("opens a video instead of searching for its name", async () => {
  const { backend, type } = await start();
  type("hom qua");
  fireEvent.click(await screen.findByRole("option", { name: /Lofi hôm qua/ }));
  await waitFor(() => expect(backend.calls.some((c) => JSON.stringify(c.args).includes("https://tube.test/1"))).toBe(true));
  expect(backend.of("plugin_search")).toEqual([]);
  expect(recentSearches()).toEqual([]);
});

it("sends what is typed only where it may", async () => {
  const { backend, type } = await start();
  type("https://tube.test/9");
  await settle();
  fireEvent.click(screen.getByRole("tab", { name: "Clips" }));
  type("rock");
  await settle();
  localStorage.setItem(ONLINE_SUGGESTIONS_KEY, "off");
  fireEvent.click(screen.getByRole("tab", { name: "Tube" }));
  type("jazz");
  await settle();
  expect(backend.of("search_suggestions")).toEqual([]);
  localStorage.removeItem(ONLINE_SUGGESTIONS_KEY);
  type("jazz funk");
  await waitFor(() => expect(backend.of("search_suggestions")).toEqual([{ query: "jazz funk", source: "tube" }]));
});

it("stops keeping searches and asking sources from Settings", () => {
  const backend = fakeBackend({ set_setting: () => undefined });
  rememberSearch("lofi");
  const { unmount } = renderApp(<SearchSettingsCard />);
  const box = (name: string) => screen.getByRole<HTMLInputElement>("checkbox", { name });
  fireEvent.click(box("Keep search history"));
  expect(recentSearches()).toEqual([]);
  rememberSearch("rock");
  expect(recentSearches()).toEqual([]);
  fireEvent.click(box("Suggest searches as you type"));
  expect(prefOn(ONLINE_SUGGESTIONS_KEY)).toBe(false);
  expect(backend.of("set_setting")).toContainEqual({ key: ONLINE_SUGGESTIONS_KEY, value: "off" });
  // Settings opened again shows them as they were left.
  unmount();
  renderApp(<SearchSettingsCard />);
  expect(box("Keep search history").checked).toBe(false);
  expect(box("Suggest searches as you type").checked).toBe(false);
});
