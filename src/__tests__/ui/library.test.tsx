// @vitest-environment jsdom
//
// The library on screen: what comes next, and a folder that is not there.
import { beforeEach, expect, it, vi } from "vitest";
import { mockWindows } from "@tauri-apps/api/mocks";
import { act, fireEvent, screen } from "@testing-library/react";
import App from "../../App";
import type { VideoItem } from "../../types";
import { fakeBackend, renderApp } from "./harness";

const film = (name: string, over: Partial<VideoItem> = {}): VideoItem => ({
  path: `D:\\v\\${name}.mp4`, name, ext: "mp4", size: 1000, modified: 1, duration: 600,
  thumbnail: null, progress: 0, watched: false, ...over,
});
const online = {
  uri: "https://t.test/1", source_id: "tube", title: "Half seen online", thumbnail: null, duration: 600,
  progress: 0.5, watched: false, updated_at: 1, media_kind: "video",
};

beforeEach(() => {
  mockWindows("main");
  for (const m of ["play", "pause", "load"] as const) {
    vi.spyOn(HTMLMediaElement.prototype, m).mockImplementation((() => Promise.resolve()) as never);
  }
});

function open(scan: () => unknown, remote: unknown[] = []) {
  fakeBackend({
    "plugin:window|is_maximized": () => false,
    get_setting: () => "D:\\v",
    app_paths: () => ({ default_root: "D:\\v" }),
    scan_videos: scan,
    list_plugins: () => [],
    list_remote_media: () => remote,
    list_history: () => [],
    stream_url: () => "http://127.0.0.1/film",
    add_history: () => null,
    save_progress: () => null,
    get_progress: () => 0,
    get_storage_stats: () => null,
  });
  return renderApp(<App />).container;
}

it("keeps the next video while something else is searched", async () => {
  const page = open(() => [film("Alpha"), film("Beta"), film("Clip", { duration: 20 })]);
  fireEvent.click(await screen.findByRole("button", { name: /Alpha/ }));
  expect(await screen.findByTitle("Next: Beta")).toBeTruthy();
  fireEvent.change(page.querySelector(".search-box input")!, { target: { value: "zzz" } });
  await act(async () => {});
  expect(screen.getByTitle("Next: Beta")).toBeTruthy();
});

it("says the library folder is not there, and still lists online videos", async () => {
  const gone = JSON.stringify({ err: "library.missing", p: { path: "D:\\v" } });
  open(() => Promise.reject(gone), [online]);
  fireEvent.click(await screen.findByRole("button", { name: "All Videos" }));
  expect(await screen.findByText(/library folder D:\\v is not there/)).toBeTruthy();
  expect(screen.queryByText(/No videos found/)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /Continue Watching/i }));
  expect(await screen.findByText("Half seen online")).toBeTruthy();
});
