// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { mockWindows } from "@tauri-apps/api/mocks";
import { fireEvent, screen, waitFor } from "@testing-library/react";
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

  it("knows an extension's theme whatever the order of its colours", () => {
    applyCustomThemeVars({ "--bg": "#111", "--text": "#eee" });
    expect(isCustomThemeApplied({ "--text": "#eee", "--bg": "#111" })).toBe(true);
    expect(isCustomThemeApplied({ "--text": "#eee" })).toBe(false);
    expect(isCustomThemeApplied({ "--text": "#eee", "--bg": "#222" })).toBe(false);
    clearCustomThemeVars();
    expect(isCustomThemeApplied({ "--text": "#eee", "--bg": "#111" })).toBe(false);
  });
});
