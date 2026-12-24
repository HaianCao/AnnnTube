// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import App from "../../App";
import type { VideoItem } from "../../types";
import { fakeBackend, renderApp } from "./harness";

const video: VideoItem = {
  path: "D:\\v\\film.mp4",
  name: "Film",
  ext: "mp4",
  size: 1000,
  modified: 1,
  duration: 600,
  thumbnail: null,
  progress: 0,
  watched: false,
};

describe("App", () => {
  it("offers a way out of a filter that matches nothing", async () => {
    mockWindows("main");
    fakeBackend({
      "plugin:window|is_maximized": () => false,
      get_setting: () => "D:\\v",
      app_paths: () => ({ default_root: "D:\\v" }),
      scan_videos: () => [video],
      list_plugins: () => [],
      list_remote_media: () => [],
      list_history: () => [],
    });
    const { container } = renderApp(<App />);
    const filter = await waitFor(() => {
      const found = container.querySelector<HTMLSelectElement>(".toolbar-controls select");
      if (!found) throw new Error("no toolbar yet");
      return found;
    });
    fireEvent.change(filter, { target: { value: "compressed" } });
    expect(screen.getByText("No videos match the search or filter in use.")).toBeTruthy();
    fireEvent.click(screen.getByText("Clear filters"));
    expect(container.querySelector<HTMLSelectElement>(".toolbar-controls select")?.value).toBe("all");
  });

  it("makes Home again when the user signs in to a source with a feed of their own", async () => {
    mockWindows("main");
    const source = (id: string, feed_login: boolean) => ({
      id, name: id, version: "1.0.0", author: "a", kind: "source", description: "", domains: [`${id}.test`],
      enabled: true, media_types: ["video"], card_thumbnail_rules: [],
      capabilities: { search: true, recommend: true, resolve: true, download: true, feed: feed_login, feed_login },
    });
    const backend = fakeBackend({
      "plugin:window|is_maximized": () => false,
      get_setting: () => "D:\\v",
      app_paths: () => ({ default_root: "D:\\v" }),
      scan_videos: () => [],
      list_plugins: () => [source("tube", true), source("clips", false)],
      list_remote_media: () => [],
      list_history: () => [],
      plugin_recommendations: () => [],
    });
    renderApp(<App />);
    const asked = () => backend.of("plugin_recommendations").length;
    await waitFor(() => expect(asked()).toBeGreaterThan(0));
    await act(async () => {});
    const before = asked();
    await act(() => emit("account://changed", { id: "clips" }));
    expect(asked()).toBe(before);
    await act(() => emit("account://changed", { id: "tube" }));
    await waitFor(() => expect(asked()).toBe(before + 1));
  });

  it("asks only the source chosen on Home", async () => {
    mockWindows("main");
    const source = (id: string) => ({
      id, name: id, version: "1.0.0", author: "a", kind: "source", description: "", domains: [`${id}.test`],
      enabled: true, media_types: ["video"], card_thumbnail_rules: [],
      capabilities: { search: true, recommend: true, resolve: true, download: true },
    });
    const backend = fakeBackend({
      "plugin:window|is_maximized": () => false,
      get_setting: () => "D:\\v",
      app_paths: () => ({ default_root: "D:\\v" }),
      scan_videos: () => [],
      list_plugins: () => [source("tube"), source("clips")],
      list_remote_media: () => [],
      list_history: () => [],
      plugin_recommendations: () => [],
    });
    renderApp(<App />);
    const asked = () => backend.of("plugin_recommendations").map((a) => (a as { source: string | null }).source);
    await waitFor(() => expect(asked().slice(-1)[0]).toBeNull());
    await act(async () => {});
    fireEvent.click(await screen.findByRole("tab", { name: "clips" }));
    await waitFor(() => expect(asked().slice(-1)[0]).toBe("clips"));
    await act(async () => {});
    // The user's own videos need nobody asked.
    const before = asked().length;
    fireEvent.click(screen.getAllByRole("tab")[1]);
    await act(async () => {});
    fireEvent.click(screen.getByRole("tab", { name: "clips" }));
    await act(async () => {});
    expect(asked().length).toBe(before);
    fireEvent.click(screen.getAllByRole("tab")[0]);
    await waitFor(() => expect(asked().slice(-1)[0]).toBeNull());
    expect(asked().length).toBe(before + 1);
  });

  it("shows the last shelf of playlists at once, under the videos, and forgets it with the account", async () => {
    mockWindows("main");
    const item = (title: string, kind: string) => ({
      id: title, plugin_id: "tube", plugin_name: "Tube", title, webpage_url: `https://tube.test/${title}`,
      thumbnail: null, duration: 60, uploader: null, media_kind: kind, tags: [], score: 1,
    });
    localStorage.setItem("annntube_home_shelf", JSON.stringify([item("Kept list", "collection")]));
    const never = new Promise(() => {});
    fakeBackend({
      "plugin:window|is_maximized": () => false,
      get_setting: () => "D:\\v",
      app_paths: () => ({ default_root: "D:\\v" }),
      scan_videos: () => [],
      list_plugins: () => [{
        id: "tube", name: "Tube", version: "1.0.0", author: "a", kind: "source", description: "", domains: ["tube.test"],
        enabled: true, media_types: ["video"], card_thumbnail_rules: [],
        capabilities: { search: true, recommend: true, resolve: true, download: true, feed: true, feed_login: true, collections: true, collection_search: true },
      }],
      list_remote_media: () => [],
      list_history: () => [],
      plugin_recommendations: () => [item("A video", "video")],
      plugin_search_collections: () => never,
    });
    renderApp(<App />);
    const kept = await screen.findByText("Kept list");
    const video = screen.getByText("A video");
    expect(video.compareDocumentPosition(kept) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    await act(() => emit("account://changed", { id: "tube" }));
    await waitFor(() => expect(screen.queryByText("Kept list")).toBeNull());
    expect(localStorage.getItem("annntube_home_shelf")).toBeNull();
  });

  it("keeps a video going in the corner while the user looks around", async () => {
    mockWindows("main");
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => undefined);
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => undefined);
    fakeBackend({
      "plugin:window|is_maximized": () => false,
      get_setting: () => "D:\\v",
      app_paths: () => ({ default_root: "D:\\v" }),
      scan_videos: () => [video],
      list_plugins: () => [],
      list_remote_media: () => [],
      list_history: () => [],
      stream_url: () => "http://127.0.0.1/film",
      add_history: () => null,
      save_progress: () => null,
      get_progress: () => 0,
      get_storage_stats: () => null,
    });
    const { container } = renderApp(<App />);
    const film = await screen.findByRole("button", { name: /Film/ });
    const page = container.querySelector("main")!;
    page.scrollTo = ((to: ScrollToOptions) => void (page.scrollTop = to.top!)) as typeof page.scrollTo;
    const scrolledTo = (top: number) => {
      page.scrollTop = top;
      fireEvent.scroll(page);
    };
    scrolledTo(300);
    fireEvent.click(film);
    expect(page.scrollTop).toBe(0);
    const player = container.querySelector<HTMLVideoElement>(".player-box video");
    expect(player).toBeTruthy();
    expect(container.querySelector(".docked")).toBeNull();

    // Another page, and back to it from the corner: never made anew.
    fireEvent.click(screen.getByRole("button", { name: "Watch History" }));
    expect(container.querySelector(".docked video")).toBe(player);
    expect(screen.getByText(/No watch history yet/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "All Videos" }));
    expect(container.querySelector(".docked video")).toBe(player);
    fireEvent.click(screen.getAllByRole("button", { name: "Back to the video" })[0]);
    expect(container.querySelector(".docked")).toBeNull();
    expect(container.querySelector(".player-box video")).toBe(player);

    // Settings reach it there.
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    const slider = container.querySelector<HTMLInputElement>(".settings-panel input[type=range]")!;
    fireEvent.change(slider, { target: { value: "0.35" } });
    expect(player!.volume).toBe(0.35);
    fireEvent.click(screen.getAllByRole("button", { name: "Back to the video" })[0]);

    // The back button does the same; its cross stops the video.
    fireEvent.click(container.querySelector(".player-back")!);
    expect(container.querySelector(".docked video")).toBe(player);
    fireEvent.click(screen.getByRole("button", { name: "Stop the video" }));

    // A page opens at its top, and is where it was after a video.
    scrolledTo(200);
    fireEvent.click(screen.getByRole("button", { name: "All Videos" }));
    expect(page.scrollTop).toBe(0);
    scrolledTo(300);
    fireEvent.click(screen.getByRole("button", { name: /Film/ }));
    fireEvent.click(container.querySelector(".player-back")!);
    expect(page.scrollTop).toBe(300);
    fireEvent.click(screen.getByRole("button", { name: "Stop the video" }));
    expect(container.querySelector(".player-box")).toBeNull();
    vi.restoreAllMocks();
  });

  describe("a first start", () => {
    const newcomer = (more: Parameters<typeof fakeBackend>[0] = {}) => {
      mockWindows("main");
      return fakeBackend({
        "plugin:window|is_maximized": () => false,
        get_setting: ({ key }) => (key === "library_root" ? "D:\\v" : ""),
        set_setting: () => null,
        app_paths: () => ({ default_root: "D:\\v" }),
        scan_videos: () => [],
        list_plugins: () => [],
        list_remote_media: () => [],
        list_history: () => [],
        fetch_marketplace_extensions: () => [],
        ...more,
      });
    };
    const seen = { key: "annntube_onboarded", value: "1" };

    it("welcomes, then shows around from one button to the next", async () => {
      // Nothing has a size here, and the guide points only at what is on screen.
      const onScreen = vi
        .spyOn(Element.prototype, "getClientRects")
        .mockReturnValue([new DOMRect()] as unknown as DOMRectList);
      const backend = newcomer();
      renderApp(<App />);
      fireEvent.click(await screen.findByRole("button", { name: /I'm new here/ }));
      expect(backend.of("set_setting")).toContainEqual(seen);
      expect(screen.getByRole("dialog", { name: "Add a source of videos" })).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Extensions" }));
      // The list is empty here, which the guide tells only after a while.
      const next = { name: "Install your first source" };
      expect(await screen.findByRole("dialog", next, { timeout: 4000 })).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Leave the guide" }));
      expect(screen.queryByRole("dialog")).toBeNull();
      onScreen.mockRestore();
    });

    it("lets who knows it straight in, and does not greet who used it before", async () => {
      newcomer();
      const { unmount } = renderApp(<App />);
      fireEvent.click(await screen.findByRole("button", { name: /I know my way around/ }));
      expect(screen.queryByRole("dialog")).toBeNull();
      unmount();
      const backend = newcomer({ list_history: () => [{ path: "D:\\v\\film.mp4", watched_at: 1 }] });
      renderApp(<App />);
      await waitFor(() => expect(backend.of("set_setting")).toContainEqual(seen));
      expect(screen.queryByRole("dialog")).toBeNull();
    });
  });
});
