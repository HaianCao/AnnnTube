// @vitest-environment jsdom
//
// Watch later, and what the user follows.
import { emit } from "@tauri-apps/api/event";
import { mockWindows } from "@tauri-apps/api/mocks";
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import App from "../../App";
import type { SavedVideo } from "../../api";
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

/** A core that keeps Watch later and one followed channel. */
function core() {
  let later: (SavedVideo & { progress: number })[] = [];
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
    plugin_recommendations: () => [online("one"), online("two")],
    plugin_link_kind: () => null,
    plugin_related: () => [],
    add_to_playlist: ({ video }) => void (later = [{ ...(video as SavedVideo), progress: 0 }, ...later]),
    remove_from_playlist: ({ uris }) => void (later = later.filter((v) => !(uris as string[]).includes(v.uri))),
    list_playlists: () => {
      const videos = later.map((v) => ({
        ...v, details: v.details ? JSON.parse(v.details) : null, updated_at: 1, watched: v.progress > 0.95,
      }));
      return [{ id: "later", name: "", videos }];
    },
    plugin_resolve: ({ url }) => ({
      ...online(String(url).split("/").pop()!), stream_url: `${url}/stream`, channel_url: CHANNEL,
    }),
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
    plugin_collection: () => ({
      plugin_id: "tube", plugin_name: "Tube", kind: "channel", url: CHANNEL, title: "Ann", items: [online("new")], has_more: false,
    }),
  });
  return { backend, news, finish: (uri: string) => later.forEach((v) => v.uri === uri && (v.progress = 1)) };
}

const page = (name: string) => fireEvent.click(within(document.querySelector("aside")!).getByText(name));
const card = (title: string) =>
  within(document.querySelector("main")!).getByRole("button", { name: `Play ${title}` }).closest<HTMLElement>(".card")!;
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
  await waitFor(() => expect(document.querySelectorAll("main .card")).toHaveLength(2));
  expect(card("one").textContent).toContain("added");

  // Opened from there, the first goes on to the second.
  fireEvent.click(card("Film"));
  const next = await screen.findByTitle(/: one$/);
  await act(async () => void fireEvent.click(next));
  await waitFor(() => expect(document.querySelector("video")?.getAttribute("src")).toContain("one/stream"));
  const button = screen.getByTitle("Remove from Watch Later");
  expect(button.getAttribute("aria-pressed")).toBe("true");

  // What was watched can be cleared from the list.
  finish("https://tube.test/one");
  page("Watch Later");
  fireEvent.click(await screen.findByText("Remove watched videos"));
  await waitFor(() => expect(document.querySelectorAll("main .grid .card, main .vgrid .card")).toHaveLength(1));
  await choose("Film", "Remove from Watch Later");
  expect(await screen.findByText(/Nothing to watch later yet/)).toBeTruthy();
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
