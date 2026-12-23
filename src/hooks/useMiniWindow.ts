import { useCallback, useEffect, useRef, useState, type MouseEvent } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { setMiniWindow } from "../api";

export interface MiniWindow {
  on: boolean;
  /** Goes in, for a picture of this width to height, or out. */
  toggle: (video: HTMLVideoElement | null) => void;
  /** Goes out; done once the window is as it was. */
  leave: () => Promise<void>;
  /** Fits the window to a picture of another shape while it is small. */
  fit: (video: HTMLVideoElement | null) => void;
}

const aspectOf = (v: HTMLVideoElement | null, or = 16 / 9) =>
  v && v.videoWidth > 0 && v.videoHeight > 0 ? v.videoWidth / v.videoHeight : or;

/** The app's window made small and kept above the others while something plays
 * (`playing`); it goes back to normal when nothing does. */
export function useMiniWindow(playing: boolean, onError: (msg: string) => void): MiniWindow {
  const [on, setOn] = useState(false);
  const onRef = useRef(false);
  const wide = useRef(true);
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;

  // One change after another: the window takes a moment, and what is asked for
  // meanwhile depends on how the change before it ended.
  const last = useRef(Promise.resolve());
  /** `next` gives the picture's shape, null for the normal window, or undefined
   * to leave it as it is. */
  const change = useCallback((next: () => number | null | undefined) => {
    last.current = last.current.then(async () => {
      const aspect = next();
      if (aspect === undefined) return;
      if (aspect !== null && document.fullscreenElement) {
        await document.exitFullscreen().catch(() => undefined);
        // The window itself leaves full screen a moment later.
        await new Promise((r) => setTimeout(r, 250));
      }
      try {
        await setMiniWindow(aspect);
        if (aspect !== null) wide.current = aspect >= 1;
        onRef.current = aspect !== null;
      } catch (e) {
        // The window is put back when it cannot be changed.
        onRef.current = false;
        onErrorRef.current(String(e));
      }
      setOn(onRef.current);
    });
    return last.current;
  }, []);

  const leave = useCallback(() => change(() => (onRef.current ? null : undefined)), [change]);
  const toggle = useCallback(
    (video: HTMLVideoElement | null) => void change(() => (onRef.current ? null : aspectOf(video))),
    [change],
  );
  const fit = useCallback(
    (video: HTMLVideoElement | null) =>
      void change(() => {
        const aspect = aspectOf(video, 0);
        return onRef.current && aspect > 0 && aspect >= 1 !== wide.current ? aspect : undefined;
      }),
    [change],
  );

  useEffect(() => {
    if (!playing) void leave();
  }, [playing, leave]);

  return { on, toggle, leave, fit };
}

/** Lets the small window be moved by dragging the picture anywhere but on its
 * buttons. A press that does not move stays a click. */
export function dragMiniWindow(e: MouseEvent<HTMLElement>) {
  if (e.button !== 0 || (e.target as HTMLElement).closest("button, input, [role='slider']")) return;
  const { screenX, screenY } = e;
  const stop = () => {
    window.removeEventListener("mousemove", move);
    window.removeEventListener("mouseup", stop);
  };
  const move = (ev: globalThis.MouseEvent) => {
    if (Math.hypot(ev.screenX - screenX, ev.screenY - screenY) < 5) return;
    stop();
    void getCurrentWindow().startDragging().catch(() => undefined);
  };
  window.addEventListener("mousemove", move);
  window.addEventListener("mouseup", stop);
}
