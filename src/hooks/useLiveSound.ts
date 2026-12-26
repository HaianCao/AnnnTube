import { useCallback, useEffect, useState, type RefObject } from "react";

/** Seconds kept ready ahead of what is heard, and kept behind it to go back to. */
const AHEAD = 60;
const BEHIND = 120;

const isMp3 = (type: string) => /^audio\/(x-)?(mpeg|mp3)\b/i.test(type);
export const isPlaylist = (url: string) => /\.m3u8$/i.test(url.split(/[?#]/)[0]);

function change(buffer: SourceBuffer, act: () => void) {
  return new Promise<void>((done, fail) => {
    buffer.onupdateend = () => done();
    buffer.onerror = () => fail(new Error("the sound could not be read"));
    act();
  });
}

/** Hands an endless MP3 to `media` piece by piece, until `stop`. */
async function feed(media: MediaSource, body: ReadableStream<Uint8Array>, video: () => HTMLVideoElement | null, stop: AbortSignal) {
  const reader = body.getReader();
  const buffer = media.addSourceBuffer("audio/mpeg");
  const ahead = () => {
    const at = video()?.currentTime ?? 0;
    return buffer.buffered.length ? buffer.buffered.end(buffer.buffered.length - 1) - at : 0;
  };
  const until = async (ready: () => boolean) => {
    while (!stop.aborted && !ready()) await new Promise((r) => setTimeout(r, 300));
  };
  try {
    for (;;) {
      await until(() => ahead() < AHEAD);
      const { value, done } = await reader.read();
      if (done || stop.aborted) break;
      const old = (video()?.currentTime ?? 0) - BEHIND;
      if (buffer.buffered.length && buffer.buffered.start(0) < old - 30) await change(buffer, () => buffer.remove(0, old));
      await change(buffer, () => buffer.appendBuffer(value as Uint8Array<ArrayBuffer>));
    }
  } catch {
    // The station hung up: what is ready is still heard, then the player is told.
  }
  // Not while paused, since the player starts the station again by itself.
  await until(() => ahead() < 1 && !video()?.paused);
  if (!stop.aborted && media.readyState === "open") media.endOfStream("network");
}

/** What the video element plays for `src`. WebView2 opens an MP3 that never
 * ends (most radio stations) only after about a minute of sound, so such a one
 * is handed to it piece by piece; anything else plays from its own link. */
export function useLiveSound(videoRef: RefObject<HTMLVideoElement | null>, src: string, live: boolean) {
  const [opened, setOpened] = useState({ src: "", url: "" });
  const [round, setRound] = useState(0);
  const check =
    live && src !== "" && !isPlaylist(src) && typeof MediaSource !== "undefined" && MediaSource.isTypeSupported("audio/mpeg");

  useEffect(() => {
    if (!check) return;
    const stop = new AbortController();
    let url = "";
    void (async () => {
      const got = await fetch(src, { signal: stop.signal }).catch(() => null);
      if (stop.signal.aborted) return;
      if (!got?.ok || !got.body || !isMp3(got.headers.get("content-type") ?? "")) {
        void got?.body?.cancel().catch(() => undefined);
        setOpened({ src, url: src });
        return;
      }
      const { body } = got;
      const media = new MediaSource();
      media.addEventListener("sourceopen", () => void feed(media, body, () => videoRef.current, stop.signal), { once: true });
      url = URL.createObjectURL(media);
      setOpened({ src, url });
    })();
    return () => {
      stop.abort();
      if (url) URL.revokeObjectURL(url);
      setOpened({ src: "", url: "" });
    };
  }, [check, src, round, videoRef]);

  /** Opens the same link again; false when the element can do so itself. */
  const again = useCallback(() => {
    if (check) setRound((n) => n + 1);
    return check;
  }, [check]);

  return { url: check ? (opened.src === src ? opened.url : "") : src, again };
}
