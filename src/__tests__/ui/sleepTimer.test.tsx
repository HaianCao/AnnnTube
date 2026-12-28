// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, screen } from "@testing-library/react";
import Player from "../../components/Player";
import { ShortsPlayer } from "../../components/ShortsPlayer";
import { I18nProvider } from "../../i18n";
import { fromRemoteSearch } from "../../media/adapter";
import { setSleepTimer } from "../../sleepTimer";
import { fakeBackend, renderApp } from "./harness";

const play = vi.fn(() => Promise.resolve());
const pause = vi.fn();

beforeEach(() => {
  vi.useFakeTimers();
  play.mockClear();
  pause.mockClear();
  vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(play);
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(pause);
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => undefined);
  fakeBackend({
    add_history: () => null,
    save_progress: () => null,
    get_progress: () => 0,
    upsert_media_meta: () => null,
    plugin_resolve: (a) => ({ webpage_url: a.url, plugin_id: "demo", title: "x", stream_url: "https://cdn/x", duration: 20 }),
    remote_proxy_url: () => "http://127.0.0.1/remote",
  });
});
afterEach(() => {
  act(() => {
    fireEvent.keyDown(window, { key: "Shift" });
    setSleepTimer(null);
  });
  vi.useRealTimers();
});

const pass = (seconds: number) => act(() => vi.advanceTimersByTimeAsync(seconds * 1000));
/** The next video starts by itself after five, each second drawn anew. */
const countDown = async () => {
  for (let i = 0; i < 7; i++) await pass(1);
};
const video = () => document.querySelector<HTMLVideoElement>(".player-box video")!;
const onNext = vi.fn();
const player = (key: string) => (
  <I18nProvider>
    <Player path={`http://127.0.0.1/${key}`} mediaKey={key} title={key} onNext={onNext} onBack={vi.fn()} onClose={vi.fn()} />
  </I18nProvider>
);
const open = async () => {
  onNext.mockClear();
  const { rerender } = renderApp(null);
  rerender(player("a"));
  await pass(0);
  fireEvent.loadedMetadata(video());
  return rerender;
};
const choose = (name: string) => {
  fireEvent.click(screen.getByTitle("Playback settings"));
  fireEvent.click(screen.getByRole("button", { name: /^Sleep timer/ }));
  fireEvent.click(screen.getByRole("button", { name }));
};

describe("sleep timer", () => {
  it("tells before it ends, fades the sound out and pauses", async () => {
    await open();
    choose("15 min");
    await pass(14 * 60);
    expect(screen.queryByText(/^Stopping/)).toBeNull();
    await pass(55);
    expect(screen.getByText("Stopping in 5s")).toBeTruthy();
    expect(video().volume).toBeCloseTo(0.4);
    expect(pause).not.toHaveBeenCalled();
    await pass(5);
    expect(pause).toHaveBeenCalled();
    expect(screen.getByRole("status").textContent).toBe("Paused by the sleep timer.");
    // Whoever plays it again hears it as before.
    fireEvent.play(video());
    expect(screen.queryByRole("status")).toBeNull();
    expect(video().volume).toBeCloseTo(0.8);
  });

  it("gives more time when asked to", async () => {
    await open();
    choose("15 min");
    await pass(15 * 60 - 20);
    fireEvent.click(screen.getByRole("button", { name: "15 more minutes" }));
    await pass(15 * 60);
    expect(pause).not.toHaveBeenCalled();
    await pass(20);
    expect(pause).toHaveBeenCalled();
  });

  it("does not start a video that was still on its way", async () => {
    const rerender = await open();
    act(() => setSleepTimer(15));
    await pass(15 * 60);
    play.mockClear();
    rerender(player("b"));
    await pass(0);
    fireEvent.loadedMetadata(video());
    expect(play).not.toHaveBeenCalled();
    // The user is back and opens another.
    fireEvent.pointerDown(window);
    rerender(player("c"));
    await pass(0);
    fireEvent.loadedMetadata(video());
    expect(play).toHaveBeenCalled();
  });

  it("stops at the end of the video instead of going on, only for that one", async () => {
    const rerender = await open();
    choose("End of this video");
    fireEvent.ended(video());
    await countDown();
    expect(onNext).not.toHaveBeenCalled();
    fireEvent.play(video());
    choose("End of this video");
    rerender(player("b"));
    await pass(0);
    fireEvent.ended(video());
    await countDown();
    expect(onNext).toHaveBeenCalled();
  });

  it("stops Shorts too", async () => {
    const short = fromRemoteSearch({
      id: "a", plugin_id: "demo", plugin_name: "Demo", title: "a", webpage_url: "https://example.com/a", thumbnail: null,
      duration: 20, uploader: null, media_kind: "short", tags: [], score: 1,
    });
    renderApp(<ShortsPlayer items={[short]} initialIndex={0} onClose={vi.fn()} />);
    await pass(1);
    expect(play).toHaveBeenCalled();
    act(() => setSleepTimer(15));
    await pass(15 * 60 - 1);
    expect(pause).not.toHaveBeenCalled();
    await pass(1);
    expect(pause).toHaveBeenCalled();
    expect(screen.getByRole("status")).toBeTruthy();
  });
});
