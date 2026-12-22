// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import App from "../../App";
import { applyCustomThemeVars, clearCustomThemeVars, isCustomThemeApplied } from "../../theme";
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

  it("knows an extension's theme whatever the order of its colours", () => {
    applyCustomThemeVars({ "--bg": "#111", "--text": "#eee" });
    expect(isCustomThemeApplied({ "--text": "#eee", "--bg": "#111" })).toBe(true);
    expect(isCustomThemeApplied({ "--text": "#eee" })).toBe(false);
    expect(isCustomThemeApplied({ "--text": "#eee", "--bg": "#222" })).toBe(false);
    clearCustomThemeVars();
    expect(isCustomThemeApplied({ "--text": "#eee", "--bg": "#111" })).toBe(false);
  });
});
