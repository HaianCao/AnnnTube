// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, waitFor } from "@testing-library/react";
import Player from "../../components/Player";
import { follow, ShortsPlayer } from "../../components/ShortsPlayer";
import { I18nProvider } from "../../i18n";
import { fromRemoteSearch } from "../../media/adapter";
import { fakeBackend, renderApp } from "./harness";

beforeEach(() => {
  // jsdom plays nothing.
  vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => undefined);
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => undefined);
});

const tick = () => act(() => new Promise((r) => setTimeout(r, 0)));

describe("Player", () => {
  const handlers = {
    add_history: () => null,
    save_progress: () => null,
    get_progress: () => 0,
  };
  const video = (container: HTMLElement) => container.querySelector<HTMLVideoElement>(".player-box video")!;
  const player = (key: string, path: string) => (
    <I18nProvider>
      <Player path={path} mediaKey={key} title={key} onBack={vi.fn()} onClose={vi.fn()} />
    </I18nProvider>
  );

  it("saves the place reached under the video that was playing", async () => {
    const backend = fakeBackend(handlers);
    const { container, rerender } = renderApp(null);
    rerender(player("video-a", "http://127.0.0.1/a"));
    await tick();
    const v = video(container);
    Object.defineProperty(v, "duration", { configurable: true, value: 100 });
    v.currentTime = 42;
    fireEvent.timeUpdate(v);
    rerender(player("video-b", "http://127.0.0.1/b"));
    await tick();
    expect(backend.of("save_progress")).toEqual([{ path: "video-a", pos: 42, dur: 100 }]);
  });

  it("counts one watch, however often the stream is fetched again", async () => {
    const backend = fakeBackend(handlers);
    const { rerender } = renderApp(null);
    rerender(player("video-a", "http://127.0.0.1/a?s=1"));
    await tick();
    rerender(player("video-a", "http://127.0.0.1/a?s=2"));
    await tick();
    expect(backend.of("add_history")).toHaveLength(1);
    rerender(player("video-b", "http://127.0.0.1/b"));
    await tick();
    expect(backend.of("add_history")).toHaveLength(2);
  });

  it("goes on from the place reached, not the saved one, when the stream is fetched again", async () => {
    fakeBackend({ ...handlers, get_progress: () => 30 });
    const { container, rerender } = renderApp(null);
    const at = (path: string) => (
      <I18nProvider>
        <Player path={path} mediaKey="video-a" title="a" onBack={vi.fn()} onClose={vi.fn()} onReloadStream={() => Promise.resolve(true)} />
      </I18nProvider>
    );
    rerender(at("http://127.0.0.1/a?s=1"));
    await tick();
    const v = video(container);
    Object.defineProperty(v, "duration", { configurable: true, value: 100 });
    fireEvent.click(await waitFor(() => container.querySelector(".resume-banner button")!));
    v.currentTime = 70;
    fireEvent.timeUpdate(v);
    fireEvent.error(v);
    await tick();
    rerender(at("http://127.0.0.1/a?s=2"));
    await tick();
    expect(container.querySelector(".resume-banner")).toBeNull();
    v.currentTime = 0;
    fireEvent.loadedMetadata(v);
    expect(v.currentTime).toBe(70);
  });

  it("goes on by itself when one of a list cannot be played, and only then", async () => {
    fakeBackend(handlers);
    const onNext = vi.fn();
    const { container, rerender } = renderApp(null);
    const at = (key: string, passesOver: boolean) => (
      <I18nProvider>
        <Player path={`http://127.0.0.1/${key}`} mediaKey={key} title={key} onNext={onNext} passesOver={passesOver} onBack={vi.fn()} onClose={vi.fn()} />
      </I18nProvider>
    );
    rerender(at("a", false));
    await tick();
    fireEvent.error(video(container));
    expect(container.querySelectorAll(".resume-banner")).toHaveLength(1);
    rerender(at("b", true));
    await tick();
    fireEvent.error(video(container));
    expect(container.textContent).toContain("Next episode in 5s");
    await waitFor(() => expect(onNext).toHaveBeenCalledTimes(1), { timeout: 8000 });
  }, 10_000);

  it("keeps the sound going when only that is wanted", async () => {
    fakeBackend(handlers);
    const { container, rerender } = renderApp(null);
    rerender(
      <I18nProvider>
        <Player path="http://127.0.0.1/a" audioSrc="http://127.0.0.1/s" mediaKey="a" title="a" onBack={vi.fn()} onClose={vi.fn()} />
      </I18nProvider>,
    );
    await tick();
    fireEvent.click(container.querySelector("[data-tour='player-settings'] .ctl-btn")!);
    fireEvent.click(await waitFor(() => [...container.querySelectorAll(".psm-row")].find((b) => b.textContent?.includes("Audio-only"))!));
    const sound = container.querySelector("audio")!;
    const pause = vi.fn();
    sound.pause = pause;
    fireEvent.play(sound);
    // The browser tells of the picture's pause a moment later.
    fireEvent.pause(video(container));
    expect(pause).not.toHaveBeenCalled();
    expect(container.querySelector<HTMLElement>(".player-controls .ctl-btn")!.title).toContain("Pause");
  });

  it("plays only the sound also when the picture was waiting for it", async () => {
    fakeBackend(handlers);
    const { container, rerender } = renderApp(null);
    rerender(
      <I18nProvider>
        <Player path="http://127.0.0.1/a" audioSrc="http://127.0.0.1/s" mediaKey="a" title="a" onBack={vi.fn()} onClose={vi.fn()} />
      </I18nProvider>,
    );
    await tick();
    const picture = video(container);
    const sound = container.querySelector("audio")!;
    let paused = false;
    Object.defineProperty(picture, "paused", { configurable: true, get: () => paused });
    picture.pause = vi.fn(() => { paused = true; });
    sound.play = vi.fn(() => Promise.resolve());
    fireEvent.waiting(sound);
    expect(paused).toBe(true);
    fireEvent.click(container.querySelector("[data-tour='player-settings'] .ctl-btn")!);
    fireEvent.click(await waitFor(() => [...container.querySelectorAll(".psm-row")].find((b) => b.textContent?.includes("Audio-only"))!));
    expect(sound.play).toHaveBeenCalled();
  });

  it("leaves shortcuts with Ctrl to the window", async () => {
    fakeBackend(handlers);
    const { container, rerender } = renderApp(null);
    rerender(player("video-a", "http://127.0.0.1/a"));
    await tick();
    const v = video(container);
    fireEvent.keyDown(window, { key: "m", ctrlKey: true });
    expect(v.muted).toBe(false);
    fireEvent.keyDown(window, { key: "m" });
    expect(v.muted).toBe(true);
  });
});

describe("ShortsPlayer", () => {
  const short = (id: string) =>
    fromRemoteSearch({
      id,
      plugin_id: "demo",
      plugin_name: "Demo",
      title: id,
      webpage_url: `https://example.com/${id}`,
      thumbnail: null,
      duration: 20,
      uploader: null,
      media_kind: "short",
      tags: [],
      score: 1,
    });

  it("goes to another place by the bar and the arrows", async () => {
    fakeBackend({
      add_history: () => null,
      upsert_media_meta: () => null,
      plugin_resolve: (a) => ({ webpage_url: a.url, plugin_id: "demo", title: "x", stream_url: "https://cdn/x", duration: 300 }),
      remote_proxy_url: () => "http://127.0.0.1/remote",
    });
    const { container } = renderApp(<ShortsPlayer items={[short("a"), short("b")]} initialIndex={0} onClose={vi.fn()} />);
    const v = await waitFor(() => {
      const el = container.querySelector("video");
      expect(el).not.toBeNull();
      return el!;
    });
    expect(container.querySelector(".shorts-seek")).toBeNull();
    Object.defineProperty(v, "duration", { configurable: true, value: 300 });
    fireEvent.loadedMetadata(v);
    const bar = container.querySelector<HTMLInputElement>(".shorts-seek input")!;

    // While dragged the video stays; let go, it goes there.
    fireEvent.pointerDown(bar);
    fireEvent.change(bar, { target: { value: "120" } });
    expect(v.currentTime).toBe(0);
    expect(container.querySelector(".shorts-seek-time")!.textContent).toBe("2:00 / 5:00");
    fireEvent.pointerUp(bar);
    expect(v.currentTime).toBe(120);

    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(v.currentTime).toBe(125);
    fireEvent.keyDown(window, { key: "ArrowLeft" });
    fireEvent.keyDown(window, { key: "ArrowLeft" });
    expect(v.currentTime).toBe(115);
    expect(container.querySelector(".shorts-title")!.textContent).toBe("x");
  });

  it("does not move a separate sound that is still on its way", async () => {
    fakeBackend({
      add_history: () => null,
      upsert_media_meta: () => null,
      plugin_resolve: (a) => ({ webpage_url: a.url, plugin_id: "demo", title: "x", stream_url: "https://cdn/v", audio_url: "https://cdn/a", duration: 20 }),
      remote_proxy_url: (a) => `http://127.0.0.1/remote?u=${String(a.url)}`,
    });
    const { container } = renderApp(<ShortsPlayer items={[short("a")]} initialIndex={0} onClose={vi.fn()} />);
    const [v, a] = await waitFor(() => {
      const found = [container.querySelector("video"), container.querySelector("audio")];
      expect(found).not.toContain(null);
      return found as HTMLMediaElement[];
    });
    let [seeking, ready, seeks, at] = [false, 0, 0, 0];
    Object.defineProperties(a, {
      seeking: { get: () => seeking },
      readyState: { get: () => ready },
      currentTime: { get: () => at, set: (t: number) => void ((at = t), seeks++) },
    });
    v.currentTime = 10;
    fireEvent.timeUpdate(v);
    expect(seeks).toBe(0);
    fireEvent.seeked(v);
    expect(at).toBe(10);
    seeking = true;
    ready = 4;
    v.currentTime = 15;
    fireEvent.timeUpdate(v);
    fireEvent.playing(v);
    expect(seeks).toBe(1);
    seeking = false;
    fireEvent.timeUpdate(v);
    expect(at).toBe(15);
  });

  it("slides to the next Short, which waits beside it, and lets the last one go", async () => {
    const play = vi.spyOn(HTMLMediaElement.prototype, "play");
    const backend = fakeBackend({
      add_history: () => null,
      upsert_media_meta: () => null,
      plugin_resolve: (a) => ({ webpage_url: a.url, plugin_id: "demo", title: String(a.url).slice(-1), stream_url: "https://cdn/x", duration: 20 }),
      remote_proxy_url: () => "http://127.0.0.1/remote",
    });
    const { container } = renderApp(<ShortsPlayer items={["a", "b", "c", "d"].map(short)} initialIndex={0} onClose={vi.fn()} />);
    const titles = () => [...container.querySelectorAll(".shorts-title")].map((e) => e.textContent);
    const watched = () => container.querySelector(".shorts-slide:not([inert]) .shorts-title")?.textContent;
    await waitFor(() => expect(container.querySelectorAll("video")).toHaveLength(2));
    expect([titles(), watched()]).toEqual([["a", "b"], "a"]);
    expect(play).toHaveBeenCalledTimes(1);
    expect(backend.of("add_history").map((c) => c.path)).toEqual(["https://example.com/a"]);

    fireEvent.keyDown(window, { key: "ArrowDown" });
    // Both are in the column while it moves.
    expect([titles(), watched()]).toEqual([["a", "b", "c"], "b"]);
    expect(container.querySelector<HTMLElement>(".shorts-track")!.style.transform).toBe("translateY(-100%)");
    expect(play).toHaveBeenCalledTimes(2);
    await waitFor(() => expect(titles()).toEqual(["b", "c"]));
    expect(backend.of("add_history").map((c) => c.path)).toEqual(["https://example.com/a", "https://example.com/b"]);
  });

  it("does not start a Short over when more are loaded behind it", async () => {
    const backend = fakeBackend({
      add_history: () => null,
      upsert_media_meta: () => null,
      plugin_resolve: (a) => ({ webpage_url: a.url, plugin_id: "demo", title: "x", stream_url: "https://cdn/x", duration: 20 }),
      remote_proxy_url: (a) => `http://127.0.0.1/remote?u=${String(a.url)}`,
    });
    const page = (ids: string[]) => (
      <I18nProvider>
        <ShortsPlayer items={ids.map(short)} initialIndex={0} onClose={vi.fn()} />
      </I18nProvider>
    );
    const { rerender } = renderApp(null);
    rerender(page(["a"]));
    await waitFor(() => expect(backend.of("add_history")).toHaveLength(1));
    rerender(page(["a", "b"]));
    await tick();
    rerender(page(["a", "b", "c"]));
    await tick();
    expect(backend.of("add_history")).toHaveLength(1);
    expect(backend.of("plugin_resolve").map((c) => c.url)).toEqual(["https://example.com/a", "https://example.com/b"]);
  });

  it("stays at the Short watched when another one is put before it", async () => {
    const backend = fakeBackend({
      add_history: () => null,
      upsert_media_meta: () => null,
      plugin_resolve: (a) => ({ webpage_url: a.url, plugin_id: "demo", title: String(a.url).slice(-1), stream_url: "https://cdn/x", duration: 20 }),
      remote_proxy_url: () => "http://127.0.0.1/remote",
    });
    const page = (ids: string[]) => (
      <I18nProvider>
        <ShortsPlayer items={ids.map(short)} initialIndex={1} onClose={vi.fn()} />
      </I18nProvider>
    );
    const { container, rerender } = renderApp(null);
    const watched = () => container.querySelector(".shorts-slide:not([inert]) .shorts-title")?.textContent;
    rerender(page(["a", "b", "c"]));
    await waitFor(() => expect(watched()).toBe("b"));
    const video = container.querySelector(".shorts-slide:not([inert]) video");
    // "b" was saved: the library's copy comes first.
    rerender(page(["s", "a", "b", "c"]));
    await tick();
    expect(watched()).toBe("b");
    expect(container.querySelector(".shorts-slide:not([inert]) video")).toBe(video);
    expect(backend.of("add_history")).toHaveLength(1);
  });

  it("adds to the column only what comes after it", () => {
    const keys = (a: string, b: string) =>
      follow([...a].map(short), [...b].map(short)).map((i) => i.key.slice(-1)).join("");
    expect(keys("", "abc")).toBe("abc");
    expect(keys("abc", "abcde")).toBe("abcde");
    expect(keys("abc", "sabcd")).toBe("abcd");
    // Another order, or a list made anew.
    expect(keys("abc", "cbad")).toBe("abcd");
    expect(keys("abc", "xy")).toBe("abcxy");
    expect(keys("abc", "")).toBe("abc");
  });
});
