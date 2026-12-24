// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useLiveSound } from "../../hooks/useLiveSound";

const LINK = "http://127.0.0.1:1/remote?u=x";
const appended: number[] = [];

/** A MediaSource that opens at once and takes everything it is given. */
class FakeMedia extends EventTarget {
  static isTypeSupported = (type: string) => type === "audio/mpeg";
  static last: FakeMedia;
  readyState = "open";
  ended: string | undefined;
  constructor() {
    super();
    FakeMedia.last = this;
    setTimeout(() => this.dispatchEvent(new Event("sourceopen")), 0);
  }
  addSourceBuffer() {
    const buffer = {
      buffered: { length: 0 },
      onupdateend: () => undefined,
      appendBuffer(piece: Uint8Array) {
        appended.push(piece.length);
        setTimeout(() => buffer.onupdateend(), 0);
      },
    };
    return buffer;
  }
  endOfStream(why?: string) {
    this.ended = why;
  }
}

function answer(type: string) {
  const fetched = vi.fn(async () => new Response(new Uint8Array([1, 2, 3]), { headers: { "content-type": type } }));
  vi.stubGlobal("fetch", fetched);
  return fetched;
}

const video = { current: { currentTime: 0, paused: false } as HTMLVideoElement };
const open = (src: string, live: boolean) => renderHook(() => useLiveSound(video, src, live)).result;

beforeEach(() => {
  appended.length = 0;
  vi.stubGlobal("MediaSource", FakeMedia);
  URL.createObjectURL = () => "blob:live";
  URL.revokeObjectURL = () => undefined;
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("plays anything that is not a live MP3 from its own link", async () => {
  const fetched = answer("audio/mpeg");
  expect(open(LINK, false).current.url).toBe(LINK);
  const playlist = "http://127.0.0.1:1/remote/media.m3u8?u=x";
  expect(open(playlist, true).current.url).toBe(playlist);
  expect(fetched).not.toHaveBeenCalled();

  answer("audio/aac");
  const aac = open(LINK, true);
  expect(aac.current.url).toBe("");
  await waitFor(() => expect(aac.current.url).toBe(LINK));
  act(() => expect(aac.current.again()).toBe(true));
  expect(aac.current.url).toBe("");
  await waitFor(() => expect(aac.current.url).toBe(LINK));
});

it("hands a live MP3 over piece by piece, and tells when the station hangs up", async () => {
  answer("audio/mpeg");
  const mp3 = open(LINK, true);
  await waitFor(() => expect(mp3.current.url).toBe("blob:live"));
  await waitFor(() => expect(FakeMedia.last.ended).toBe("network"));
  expect(appended).toEqual([3]);
});
