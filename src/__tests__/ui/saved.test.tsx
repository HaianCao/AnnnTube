// @vitest-environment jsdom
//
// Watch Later and the user's own playlists, and what the user follows.
import { emit } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { mockWindows } from "@tauri-apps/api/mocks";
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import App from "../../App";
import type { SavedVideo } from "../../api";
import { reordered } from "../../hooks/useDragOrder";
import { shuffled } from "../../components/PlaylistPage";
import type { VideoItem } from "../../types";
import { fakeBackend, renderApp } from "./harness";

const film: VideoItem = {
  path: "D:\\v\\film.mp4", name: "Film", ext: "mp4", size: 1000, modified: 1, duration: 600,
  thumbnail: null, progress: 0, watched: false,
};
const tube = {
  id: "tube", name: "Tube", version: "1.0.0", author: "a", kind: "source", description: "", domains: ["tube.test"],
  enabled: true, media_types: ["video"], card_thumbnail_rules: [],
  capabilities: { search: true, recommend: true, resolve: true, download: true, collections: true },
};
const online = (id: string, more = {}) => ({
  id, plugin_id: "tube", plugin_name: "Tube", title: id, webpage_url: `https://tube.test/${id}`, thumbnail: null,
  duration: 300, uploader: "Ann", media_kind: "video", tags: [], score: 1, ...more,
});
const CHANNEL = "https://tube.test/@ann";

beforeEach(() => {
  mockWindows("main");
  vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => undefined);
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => undefined);
  return () => vi.restoreAllMocks();
});

/** A core that keeps the user's lists and one followed channel. */
function core(mix: string[] = []) {
  type Kept = SavedVideo & { progress: number };
  let lists: { id: string; name: string; videos: Kept[] }[] = [{ id: "later", name: "", videos: [] }];
  if (mix.length > 0) {
    const kept = (id: string): Kept => ({
      uri: `https://tube.test/${id}`, source_id: "tube", title: id, thumbnail: null, duration: 100, progress: 0,
    });
    lists.push({ id: "mix", name: "Mix", videos: mix.map(kept) });
  }
  const put = (id: unknown, video: unknown) => {
    const list = lists.find((l) => l.id === id)!;
    const kept = { ...(video as SavedVideo), progress: 0 };
    list.videos = id === "later" ? [kept, ...list.videos] : [...list.videos, kept];
  };
  let follows: { url: string; title: string }[] = [];
  const news = new Set<string>();
  const backend = fakeBackend({
    "plugin:window|is_maximized": () => false,
    get_setting: () => "D:\\v",
    app_paths: () => ({ default_root: "D:\\v" }),
    scan_videos: () => [film],
    list_plugins: () => [tube],
    list_remote_media: () => [],
    list_history: () => [],
    plugin_recommendations: () => [online("one"), online("two"), online("short")],
    plugin_link_kind: () => null,
    plugin_related: () => [],
    add_to_playlist: ({ id, video }) => put(id, video),
    remove_from_playlist: ({ id, uris }) => {
      for (const l of lists) if (id === null || l.id === id) l.videos = l.videos.filter((v) => !(uris as string[]).includes(v.uri));
    },
    create_playlist: ({ name, video }) => {
      const id = `list${lists.length}`;
      lists.push({ id, name: String(name), videos: [] });
      if (video) put(id, video);
      return id;
    },
    rename_playlist: ({ id, name }) => void (lists.find((l) => l.id === id)!.name = String(name)),
    delete_playlist: ({ id }) => void (lists = lists.filter((l) => l.id !== id)),
    move_playlist: ({ id, before }) => void (lists = reordered(lists, (l) => l.id, String(id), before as string | null)),
    move_in_playlist: ({ id, uri, before }) => {
      const list = lists.find((l) => l.id === id)!;
      list.videos = reordered(list.videos, (v) => v.uri, String(uri), before as string | null);
    },
    list_playlists: () =>
      lists.map((l) => ({
        ...l,
        videos: l.videos.map((v) => ({
          ...v, details: v.details ? JSON.parse(v.details) : null, updated_at: 1, watched: v.progress > 0.95,
        })),
      })),
    "plugin:dialog|message": ({ buttons }) => (buttons as { OkCancelCustom: string[] }).OkCancelCustom[0],
    plugin_resolve: ({ url }) => {
      const id = String(url).split("/").pop()!;
      if (id === "two") throw "gone";
      const kind = id === "short" ? { media_kind: "short", duration: 30 } : {};
      return { ...online(id, kind), stream_url: `${url}/stream`, channel_url: CHANNEL };
    },
    remote_proxy_url: ({ url }) => url,
    stream_url: () => "http://127.0.0.1/film",
    upsert_media_meta: () => null,
    add_history: () => null,
    save_progress: () => null,
    get_progress: () => 0,
    follow_collection: ({ url, title }) => void follows.push({ url: String(url), title: String(title) }),
    unfollow_collection: ({ url }) => void (follows = follows.filter((f) => f.url !== url)),
    list_follows: () => ({
      as_of: 77,
      follows: follows.map((f) => ({
        ...f, source_id: "tube", kind: "channel", thumbnail: null, available: true, failed: false, fresh: news.size,
      })),
      items: follows.length > 0 ? ["new", "old"].map((id) => ({ ...online(id), is_new: news.has(id) })) : [],
    }),
    mark_follows_seen: () => news.clear(),
    check_follows: () => true,
    reset_database: () => {
      follows = [];
      lists = [{ id: "later", name: "", videos: [] }];
    },
    plugin_collection: () => ({
      plugin_id: "tube", plugin_name: "Tube", kind: "channel", url: CHANNEL, title: "Ann", items: [online("new")], has_more: false,
    }),
  });
  return { backend, news, finish: (uri: string) => lists.forEach((l) => l.videos.forEach((v) => v.uri === uri && (v.progress = 1))) };
}

const page = (name: string) => fireEvent.click(within(document.querySelector("aside")!).getByText(name));
const card = (title: string) =>
  within(document.querySelector("main")!).getByRole("button", { name: `Play ${title}` }).closest<HTMLElement>(".card, .playlist-row")!;
const rows = () => [...document.querySelectorAll("main .playlist-row .playlist-title")].map((r) => r.textContent);
const choose = async (title: string, action: string) => {
  fireEvent.contextMenu(card(title));
  fireEvent.click(await screen.findByRole("menuitem", { name: action }));
};

it("sets videos aside, online and the user's own, and goes from one to the next", async () => {
  const { finish } = core();
  renderApp(<App />);
  await screen.findByRole("button", { name: "Play one" });
  await choose("one", "Save to Watch Later");
  await screen.findByText("Saved to Watch Later");
  page("All Videos");
  await choose("Film", "Save to Watch Later");
  page("Watch Later");
  await waitFor(() => expect(rows()).toEqual(["Film", "one"]));
  expect(screen.getAllByRole("tab").map((b) => b.textContent)).toEqual(["All sources", "On this device", "Tube"]);

  // Opened from there, the first goes on to the second.
  fireEvent.click(card("Film"));
  const next = await screen.findByTitle(/: one$/);
  await act(async () => void fireEvent.click(next));
  await waitFor(() => expect(document.querySelector("video")?.getAttribute("src")).toContain("one/stream"));
  const button = screen.getByTitle("Save to a playlist…");
  expect(button.getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(button);
  expect(screen.getByRole<HTMLInputElement>("checkbox", { name: /Watch Later/ }).checked).toBe(true);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();

  // What was watched can be cleared from the list.
  finish("https://tube.test/one");
  page("Watch Later");
  fireEvent.click(await screen.findByText("Remove watched videos"));
  await waitFor(() => expect(rows()).toEqual(["Film"]));
  await choose("Film", "Remove from Watch Later");
  expect(await screen.findByText(/Nothing to watch later yet/)).toBeTruthy();
});

it("keeps lists of the user's own: made, filled, put in order, played, renamed and deleted", async () => {
  const { backend } = core();
  renderApp(<App />);
  await screen.findByRole("button", { name: "Play one" });
  await choose("one", "Save to a playlist…");
  const dialog = within(screen.getByRole("dialog", { name: "Save to…" }));
  fireEvent.change(dialog.getByRole("textbox"), { target: { value: "Mix" } });
  fireEvent.click(dialog.getByRole("button", { name: "Create" }));
  const box = await dialog.findByRole<HTMLInputElement>("checkbox", { name: /Mix/ });
  expect(box.checked).toBe(true);
  expect(dialog.getByRole<HTMLInputElement>("checkbox", { name: /Watch Later/ }).checked).toBe(false);
  fireEvent.click(dialog.getByRole("button", { name: "Close" }));
  for (const title of ["two", "short"]) {
    await choose(title, "Save to a playlist…");
    fireEvent.click(await screen.findByRole("checkbox", { name: /Mix/ }));
    await waitFor(() => expect(screen.getByRole<HTMLInputElement>("checkbox", { name: /Mix/ }).checked).toBe(true));
    fireEvent.keyDown(window, { key: "Escape" });
  }

  page("Playlists");
  fireEvent.click(await screen.findByRole("button", { name: "Open Mix" }));
  await waitFor(() => expect(rows()).toEqual(["one", "two", "short"]));
  // All of one source: nothing to choose between.
  expect(screen.queryAllByRole("tab")).toHaveLength(0);

  // By keyboard, the row keeps the focus.
  fireEvent.keyDown(screen.getByRole("button", { name: "Move two" }), { key: "ArrowUp" });
  await waitFor(() => expect(rows()).toEqual(["two", "one", "short"]));
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Move two" }));
  // By dragging: rows are 80 high here, and "two" is let go below "one".
  document.querySelectorAll<HTMLElement>("[data-row]").forEach((r, i) => {
    r.getBoundingClientRect = () => ({ top: i * 80, height: 80, bottom: i * 80 + 80 }) as DOMRect;
  });
  fireEvent.pointerDown(screen.getByRole("button", { name: "Move two" }), { button: 0, clientY: 40 });
  fireEvent(window, new MouseEvent("pointermove", { clientY: 150 }));
  fireEvent(window, new MouseEvent("pointerup"));
  await waitFor(() => expect(rows()).toEqual(["one", "two", "short"]));
  expect(backend.of("move_in_playlist").pop()).toMatchObject({ uri: "https://tube.test/two", before: "https://tube.test/short" });

  // One goes on to the next, past what cannot be opened; a Short plays there too.
  fireEvent.click(screen.getByRole("button", { name: "Play all" }));
  const next = await screen.findByTitle(/: two$/);
  await act(async () => void fireEvent.click(next));
  await waitFor(() => expect(document.querySelector(".player-box video")?.getAttribute("src")).toContain("short/stream"));

  page("Playlists");
  fireEvent.click(await screen.findByRole("button", { name: "Open Mix" }));
  fireEvent.click(await screen.findByRole("button", { name: "Rename" }));
  fireEvent.change(screen.getByRole("textbox", { name: "Playlist name" }), { target: { value: "Best" } });
  fireEvent.click(screen.getByRole("button", { name: "Save Changes" }));
  expect(await screen.findByRole("heading", { name: "Best" })).toBeTruthy();
  await choose("one", "Remove from this playlist");
  await waitFor(() => expect(rows()).toEqual(["two", "short"]));
  fireEvent.click(screen.getByRole("button", { name: "Delete playlist" }));
  await waitFor(() => expect(screen.queryByText("Best")).toBeNull());
  expect(await screen.findByRole("button", { name: "Open Watch Later" })).toBeTruthy();
});

it("plays a list as it is now, from the first that opens", async () => {
  core(["two", "one", "short", "three"]);
  renderApp(<App />);
  page("Playlists");
  await screen.findByRole("button", { name: "Open Mix" });
  // Found by its name, it opens with all it holds.
  fireEvent.change(screen.getByPlaceholderText(/^Search local/), { target: { value: "mix" } });
  await waitFor(() => expect(screen.queryByRole("button", { name: "Open Watch Later" })).toBeNull());
  fireEvent.click(screen.getByRole("button", { name: "Open Mix" }));
  await waitFor(() => expect(rows()).toEqual(["two", "one", "short", "three"]));

  // Moved twice at once: both count, and the focus goes along.
  const grip = () => screen.getByRole("button", { name: "Move three" });
  fireEvent.keyDown(grip(), { key: "ArrowUp" });
  fireEvent.keyDown(grip(), { key: "ArrowUp" });
  expect(rows()).toEqual(["two", "three", "one", "short"]);
  await act(async () => void (await new Promise((r) => setTimeout(r, 50))));
  expect(rows()).toEqual(["two", "three", "one", "short"]);
  expect(document.activeElement).toBe(grip());

  // "two" cannot be opened.
  fireEvent.click(screen.getByRole("button", { name: "Play all" }));
  const src = () => document.querySelector(".player-box video")?.getAttribute("src");
  await waitFor(() => expect(src()).toContain("three/stream"));
  expect(await screen.findByTitle(/: one$/)).toBeTruthy();

  // While it plays in the corner, "one" leaves the list: "short" is next.
  fireEvent.click(screen.getByRole("button", { name: "Back" }));
  await choose("one", "Remove from this playlist");
  await waitFor(() => expect(rows()).toEqual(["two", "three", "short"]));
  fireEvent.click(screen.getAllByTitle("Back to the video")[0]);
  expect(await screen.findByTitle(/: short$/)).toBeTruthy();
});

it("puts the lists in any order after Watch Later", async () => {
  const { backend } = core();
  renderApp(<App />);
  await screen.findByRole("button", { name: "Play one" });
  const names = () =>
    [...document.querySelectorAll(".playlist-cards .card-title")].map((c) => c.textContent);
  for (const name of ["A", "B", "C"]) {
    page("Playlists");
    fireEvent.click(await screen.findByRole("button", { name: "New playlist" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Playlist name" }), { target: { value: name } });
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    await screen.findByRole("heading", { name });
  }
  page("Playlists");
  await waitFor(() => expect(names()).toEqual(["Watch Later", "A", "B", "C"]));
  expect(screen.queryByRole("button", { name: "Move Watch Later" })).toBeNull();

  fireEvent.keyDown(screen.getByRole("button", { name: "Move A" }), { key: "ArrowRight" });
  await waitFor(() => expect(names()).toEqual(["Watch Later", "B", "A", "C"]));
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Move A" }));

  // Two cards a row: Watch Later and B, then A and C. C is let go left of B's middle.
  document.querySelectorAll<HTMLElement>(".playlist-cards .card").forEach((c, i) => {
    const [left, top] = [(i % 2) * 200, Math.floor(i / 2) * 200];
    c.getBoundingClientRect = () => ({ left, top, width: 180, height: 180, bottom: top + 180 }) as DOMRect;
  });
  fireEvent.pointerDown(screen.getByRole("button", { name: "Move C" }), { button: 0, clientX: 300, clientY: 300 });
  fireEvent(window, new MouseEvent("pointermove", { clientX: 230, clientY: 90 }));
  fireEvent(window, new MouseEvent("pointerup"));
  await waitFor(() => expect(names()).toEqual(["Watch Later", "C", "B", "A"]));
  const ids = { C: "list3", B: "list2" };
  expect(backend.of("move_playlist").pop()).toEqual({ id: ids.C, before: ids.B });
});

it("shuffles without losing or repeating a video", () => {
  const rolls = [0.1, 0.9, 0.4];
  const mixed = shuffled([1, 2, 3, 4], () => rolls.pop()!);
  expect(mixed).not.toEqual([1, 2, 3, 4]);
  expect([...mixed].sort()).toEqual([1, 2, 3, 4]);
});

it("follows a channel from its video, marks what is new, and unfollows", async () => {
  const { backend, news } = core();
  renderApp(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Play one" }));
  fireEvent.click(await screen.findByRole("button", { name: "Follow" }));
  await waitFor(() => expect(backend.of("follow_collection")).toHaveLength(1));
  expect(backend.of("follow_collection")[0]).toMatchObject({ url: CHANNEL, kind: "channel", title: "Ann" });
  // Looked at right away, so its videos are there.
  await waitFor(() => expect(backend.of("check_follows")).toEqual([{ byHand: false }]));

  // A new video turns up: the menu counts it, and the page marks it once.
  news.add("new");
  await act(async () => {
    await emit("follows://update", { done: 1, total: 1, changed: true });
  });
  expect(await screen.findByTitle("New videos: 1", undefined, { timeout: 3000 })).toBeTruthy();
  page("Following");
  await waitFor(() => expect(card("new").textContent).toContain("New"));
  expect(card("old").textContent).not.toContain("New");
  expect(backend.of("mark_follows_seen")[0]).toEqual({ asOf: 77 });
  expect(screen.queryByTitle("New videos: 1")).toBeNull();
  page("Watch Later");
  page("Following");
  await waitFor(() => expect(card("new").textContent).not.toContain("New"));

  // Its own page unfollows it.
  fireEvent.click(document.querySelector(".follow-chip")!);
  const main = within(document.querySelector("main")!);
  await waitFor(() => expect(document.querySelector(".follow-btn")).toBeTruthy());
  fireEvent.click(document.querySelector(".follow-btn")!);
  await waitFor(() => expect(backend.of("unfollow_collection")).toEqual([{ url: CHANNEL }]));
  page("Following");
  expect(await main.findByText(/You are not following anything yet/)).toBeTruthy();
});

it("shows nothing of what was followed once the data is reset", async () => {
  const { backend } = core(["one"]);
  renderApp(<App />);
  await screen.findByRole("button", { name: "Play one" });
  await invoke("follow_collection", { url: CHANNEL, title: "Ann" });
  await act(async () => void (await emit("follows://update", { done: 1, total: 1, changed: true })));
  page("Following");
  const main = within(document.querySelector("main")!);
  await main.findByRole("button", { name: "Play new" });
  fireEvent.click(document.querySelector("[data-tour='nav-settings']")!);
  fireEvent.click(await screen.findByRole("button", { name: "Reset Data" }));
  await waitFor(() => expect(backend.of("reset_database")).toHaveLength(1));
  page("Following");
  expect(await main.findByText(/You are not following anything yet/)).toBeTruthy();
});

it("tells that the menu has more pages below, and goes there", async () => {
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(350);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(216);
  const scrollTo = vi.fn();
  HTMLElement.prototype.scrollTo = scrollTo;
  core();
  renderApp(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "More pages below" }));
  expect(scrollTo).toHaveBeenLastCalledWith({ top: 350, behavior: "smooth" });
  const pages = document.querySelector(".side-pages")!;
  pages.scrollTop = 134;
  fireEvent.scroll(pages);
  fireEvent.click(await screen.findByRole("button", { name: "Back to the first pages" }));
  expect(scrollTo).toHaveBeenLastCalledWith({ top: 0, behavior: "smooth" });
});

it("counts only the videos that are still there, as the page of a list does", async () => {
  core(["two"]);
  const gone = { uri: "D:\\v\\gone.mp4", source_id: "local", title: "Gone", thumbnail: null, duration: 60 };
  await invoke("add_to_playlist", { id: "mix", video: gone });
  renderApp(<App />);
  await screen.findByRole("button", { name: "Play one" });
  await choose("one", "Save to a playlist…");
  const box = await screen.findByRole("checkbox", { name: /Mix/ });
  expect(box.closest("label")!.textContent).toBe("Mix1");
});
