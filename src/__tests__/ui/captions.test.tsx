// @vitest-environment jsdom
//
// Captions made while a video plays: chosen among the subtitles, asked about
// once, shown as they come, and stopped when turned off.
import { beforeEach, expect, it, vi } from "vitest";
import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import Player from "../../components/Player";
import { mergeCues, syncCaptionServices } from "../../captions";
import type { PluginInfo } from "../../types";
import { tapSound } from "../../media/soundTap";
import { fakeBackend, renderApp } from "./harness";

vi.mock("../../media/soundTap", () => ({ tapSound: vi.fn(() => () => undefined) }));

/** Notes what it is told instead of making a sound. */
class Dub {
  static made: Dub[] = [];
  static speaks = false;
  calls: unknown[][] = [];
  volume = 0;
  constructor() {
    Dub.made.push(this);
  }
  add(at: number, rate: number, pcm: Int16Array) {
    this.calls.push(["add", at, rate, [...pcm]]);
  }
  clear(from: number, to: number) {
    this.calls.push(["clear", from, to]);
  }
  follow() {}
  covers() {
    return Dub.speaks;
  }
  close() {
    this.calls.push(["close"]);
  }
}
vi.mock("../../media/dub", async (real) => ({
  ...(await real<typeof import("../../media/dub")>()),
  Dub: function () {
    return new Dub();
  },
}));

const service = {
  id: "cc", name: "CC", version: "1.0.0", author: "a", description: "d", domains: [], hosts: ["api.example.com"], enabled: true,
  kind: "captions", capabilities: {},
} as unknown as PluginInfo;

type Send = (e: unknown) => void;
let send: Send = () => undefined;
let agree = true;
let start: () => unknown = () => 7;

function backend() {
  return fakeBackend({
    get_capabilities: () => ({}),
    get_setting: () => "",
    set_setting: () => null,
    stream_url: () => "http://127.0.0.1:1/file?t=x&p=a.mp4",
    thumb_url: () => "",
    add_history: () => null,
    get_progress: () => 0,
    save_progress: () => null,
    "plugin:dialog|message": (args) => {
      const [ok, cancel] = (args.buttons as { OkCancelCustom: string[] }).OkCancelCustom;
      return agree ? ok : cancel;
    },
    captions_at: () => null,
    stop_captions: () => null,
    captions_sound: () => null,
    start_captions: (args) => {
      const channel = args.onEvent as { onmessage: Send };
      send = (e) => act(() => channel.onmessage(e));
      return start();
    },
  });
}

beforeEach(() => {
  Dub.made = [];
  Dub.speaks = false;
  agree = true;
  start = () => 7;
  vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue();
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockReturnValue();
  act(() => syncCaptionServices([service]));
});

async function open(props: Record<string, unknown> = {}) {
  const calls = backend();
  const { container } = renderApp(<Player path="D:/v/a.mp4" title="A" onBack={() => undefined} onClose={() => undefined} {...props} />);
  await waitFor(() => expect(container.querySelector("video")?.getAttribute("src")).toContain("127.0.0.1"));
  const menu = () => {
    const button = container.querySelector<HTMLElement>(".player-settings-wrap > button");
    fireEvent.click(button!);
    fireEvent.click(screen.getByText("Subtitles (CC)"));
  };
  return { calls, container, menu };
}
const shown = (c: HTMLElement) => c.querySelector(".player-sub-text")?.textContent ?? "";
const cue = (start: number, text: string) => ({ start, end: start + 3, text });

it("shows lines as they come, translated or as spoken, and stops when turned off", async () => {
  const { calls, container, menu } = await open();
  menu();
  fireEvent.click(screen.getByText("CC: translated"));
  await waitFor(() => expect(calls.of("start_captions")).toHaveLength(1));
  expect(calls.of("start_captions")[0].wanted).toMatchObject({ service: "cc", uri: "D:/v/a.mp4", lang: "en" });
  expect(shown(container)).toBe("Making subtitles…");
  send({ type: "all", text: [], source: [] });
  send({ type: "working", from: 0 });
  expect(shown(container)).toBe("Making subtitles…");
  send({ type: "lines", from: 0, to: 0, text: [cue(0, "Xin")], source: [cue(0, "Hel")] });
  send({ type: "lines", from: 0, to: 0, text: [cue(0, "Xin chào")], source: [cue(0, "Hello")] });
  expect(shown(container)).toBe("Xin chào");
  // What is made further on is no news for the moment playing.
  send({ type: "all", text: [], source: [cue(0, "Hello")] });
  send({ type: "working", from: 60 });
  expect(shown(container)).toBe("");
  menu();
  fireEvent.click(screen.getByText("CC: as spoken"));
  await waitFor(() => expect(shown(container)).toBe("Hello"));
  // The same run gives both.
  expect(calls.of("start_captions")).toHaveLength(1);
  menu();
  fireEvent.click(screen.getByText("CC: Off"));
  await waitFor(() => expect(calls.of("stop_captions")).toEqual([{ id: 7 }]));
  expect(shown(container)).toBe("");
});

it("sends nothing without the user's yes, and asks only once", async () => {
  agree = false;
  const { calls, menu } = await open();
  menu();
  fireEvent.click(screen.getByText("CC: translated"));
  await waitFor(() => expect(calls.calls.some((c) => c.cmd.startsWith("plugin:dialog"))).toBe(true));
  await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
  expect(calls.of("start_captions")).toHaveLength(0);
  agree = true;
  for (let i = 0; i < 2; i++) {
    menu();
    fireEvent.click(screen.getByText("CC: translated"));
    await waitFor(() => expect(calls.of("start_captions")).toHaveLength(i + 1));
    menu();
    fireEvent.click(screen.getByText("CC: Off"));
    await waitFor(() => expect(calls.of("stop_captions")).toHaveLength(i + 1));
  }
  expect(calls.calls.filter((c) => c.cmd.startsWith("plugin:dialog"))).toHaveLength(2);
});

it("says why it cannot, and turns itself off", async () => {
  start = () => { throw JSON.stringify({ err: "captions.noKey", p: { name: "CC" } }); };
  const { container, menu } = await open();
  menu();
  fireEvent.click(screen.getByText("CC: translated"));
  expect((await screen.findByRole("alert")).textContent).toContain("CC has no key yet");
  expect(shown(container)).toBe("");
});

it("takes the sound of a live stream from the player", async () => {
  const stopped = vi.fn();
  vi.mocked(tapSound).mockImplementation((_, onSound) => {
    onSound(41, "AAAA");
    return stopped;
  });
  const { calls, menu } = await open({ path: "http://127.0.0.1:1/remote?u=x", mediaKey: "https://a.b/live", details: { live_status: "is_live" } });
  menu();
  fireEvent.click(screen.getByText("CC: translated"));
  await waitFor(() => expect(calls.of("captions_sound")).toEqual([{ id: 7, at: 41, pcm: "AAAA" }]));
  expect(calls.of("start_captions")[0].wanted).toMatchObject({ live: true, voice: false });
  menu();
  fireEvent.click(screen.getByText("CC: Off"));
  await waitFor(() => expect(stopped).toHaveBeenCalled());
});

it("plays an HLS stream later, and gives the core the newest", async () => {
  const path = "http://127.0.0.1:1/remote/media.m3u8?t=x&u=y";
  const { calls, container, menu } = await open({ path, mediaKey: "https://a.b/live", details: { live_status: "is_live" } });
  const src = () => container.querySelector("video")!.getAttribute("src");
  expect(src()).toBe(path);
  menu();
  fireEvent.click(screen.getByText("CC: translated"));
  await waitFor(() => expect(src()).toBe(`${path}&b=10`));
  await waitFor(() => expect(calls.of("start_captions")).toHaveLength(1));
  expect(calls.of("start_captions")[0].wanted).toMatchObject({ input: path });
  // Off again: not loaded a second time.
  menu();
  fireEvent.click(screen.getByText("CC: Off"));
  await waitFor(() => expect(calls.of("stop_captions")).toHaveLength(1));
  expect(src()).toBe(`${path}&b=10`);
});

it("holds a live stream back when told, unless the user pauses it", async () => {
  vi.mocked(tapSound).mockImplementation(() => () => undefined);
  const { calls, container, menu } = await open({ path: "http://127.0.0.1:1/remote?u=x", mediaKey: "https://a.b/live", details: { live_status: "is_live" } });
  menu();
  fireEvent.click(screen.getByText("CC: translated"));
  await waitFor(() => expect(calls.of("start_captions")).toHaveLength(1));
  const video = container.querySelector("video")!;
  let paused = false;
  Object.defineProperty(video, "paused", { configurable: true, get: () => paused });
  const pause = vi.spyOn(video, "pause").mockImplementation(() => { paused = true; });
  const play = vi.spyOn(video, "play").mockImplementation(async () => { paused = false; });
  send({ type: "hold", secs: 0.05 });
  expect(pause).toHaveBeenCalledTimes(1);
  await waitFor(() => expect(play).toHaveBeenCalledTimes(1));
  // Paused by the user meanwhile, it stays so.
  send({ type: "hold", secs: 0.05 });
  fireEvent.keyDown(window, { key: " ", code: "Space" });
  await new Promise((r) => setTimeout(r, 120));
  expect(play).toHaveBeenCalledTimes(1);
  // Nor is a paused one played.
  send({ type: "hold", secs: 0.05 });
  await new Promise((r) => setTimeout(r, 120));
  expect(play).toHaveBeenCalledTimes(1);
});

it("reads the translation over a quieter video, with or without lines", async () => {
  const { calls, container, menu } = await open();
  const video = container.querySelector("video")!;
  menu();
  fireEvent.click(screen.getByText("CC: voice-over"));
  await waitFor(() => expect(calls.of("start_captions")).toHaveLength(1));
  expect(calls.of("start_captions")[0].wanted).toMatchObject({ voice: true, live: false });
  // Not before there is something to hear over it.
  expect(video.volume).toBeCloseTo(0.8);
  Dub.speaks = true;
  await waitFor(() => expect(video.volume).toBeLessThan(0.3));
  send({ type: "working", from: 0, to: 50 });
  send({ type: "voice", at: 3, rate: 24000, pcm: "AQACAA==" });
  expect(Dub.made[0].calls).toEqual([["clear", 0, 50], ["add", 3, 24000, [1, 2]]]);
  send({ type: "lines", from: 0, to: 1, text: [cue(0, "Xin")], source: [] });
  expect(shown(container)).toBe("");
  menu();
  fireEvent.click(screen.getByText("CC: voice-over"));
  await waitFor(() => expect(calls.of("stop_captions")).toEqual([{ id: 7 }]));
  expect(Dub.made[0].calls[2]).toEqual(["close"]);
  expect(video.volume).toBeCloseTo(0.8);
});

it("puts changed lines in place of those with the same start", () => {
  expect(mergeCues([cue(1, "a"), cue(5, "b")], [cue(3, "c"), cue(1, "A")]).map((c) => c.text)).toEqual(["A", "c", "b"]);
  // Those of an earlier time make way.
  expect(mergeCues([cue(1, "a"), cue(2, "old"), cue(5, "b")], [cue(3, "c")], 2, 3.01).map((c) => c.text)).toEqual(["a", "c", "b"]);
});
