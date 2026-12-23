import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type RefObject } from "react";
import {
  autoLevel,
  levelBelow,
  limitAuto,
  PaceWatch,
  parseEnhance,
  saveEnhance,
  storedEnhance,
  type EnhanceLevel,
  type EnhanceMode,
} from "../enhance";
import { ENHANCE_KEY, onPref } from "../prefs";
import { WebGLCasRenderer, type CasParams } from "../webglCas";
import type { WebGPUAnime4KRenderer } from "../webgpuAnime4k";

// For a chosen level without WebGL2.
const FILTERS: Record<"sharp" | "vivid", string> = {
  sharp: "contrast(1.12) saturate(1.08)",
  vivid: "contrast(1.18) saturate(1.28) brightness(1.02)",
};

const CAS: Record<"sharp" | "vivid", CasParams> = {
  sharp: { denoise: 0.35, deblur: 0.3, sharp: 0.45, contrast: 1.06, vibrance: 1.12, brightness: 1.0, aa: 0.75 },
  vivid: { denoise: 0.5, deblur: 0.55, sharp: 0.72, contrast: 1.12, vibrance: 1.32, brightness: 1.02, aa: 0.9 },
};

/** Calls `onFrame` for each video frame shown, with how many were shown since
 * the last call. Returns what stops it. */
function eachFrame(video: HTMLVideoElement, onFrame: (shown: number) => void): () => void {
  let stopped = false;
  let id = 0;
  if ("requestVideoFrameCallback" in video) {
    let last = 0;
    const next = (_now: number, meta: VideoFrameCallbackMetadata) => {
      if (stopped) return;
      const shown = last ? meta.presentedFrames - last : 1;
      last = meta.presentedFrames;
      onFrame(shown);
      id = video.requestVideoFrameCallback(next);
    };
    id = video.requestVideoFrameCallback(next);
    return () => {
      stopped = true;
      video.cancelVideoFrameCallback(id);
    };
  }
  const el = video as HTMLVideoElement;
  const next = () => {
    if (stopped) return;
    if (!el.paused) onFrame(1);
    id = requestAnimationFrame(next);
  };
  id = requestAnimationFrame(next);
  return () => {
    stopped = true;
    cancelAnimationFrame(id);
  };
}

/** Draws a video enhanced, on a canvas over it. `active` is false while there
 * is no picture; `src` tells one video from the next. */
export function useEnhance(videoRef: RefObject<HTMLVideoElement | null>, src: string, active: boolean) {
  const [mode, setMode] = useState<EnhanceMode>(storedEnhance);
  // What "auto" uses for this video; nothing until its size is known.
  const [auto, setAuto] = useState<EnhanceLevel>("off");
  const [webglFailed, setWebglFailed] = useState(false);
  const [webgpuFailed, setWebgpuFailed] = useState(false);
  const [ready, setReady] = useState(false);
  const glCanvas = useRef<HTMLCanvasElement>(null);
  const gpuCanvas = useRef<HTMLCanvasElement>(null);
  const rendererRef = useRef<WebGLCasRenderer | null>(null);

  const isAuto = mode === "auto";
  const level: EnhanceLevel = isAuto ? auto : mode === "anime4k" && webgpuFailed ? "vivid" : mode;
  const glLevel = level === "sharp" || level === "vivid" ? level : null;
  const gpu = level === "anime4k";
  const useGl = active && !!glLevel && !webglFailed;
  const useGpu = active && gpu;

  // Chosen here or in Settings, while the video plays in the corner.
  useEffect(
    () =>
      onPref(ENHANCE_KEY, (value) => {
        const next = parseEnhance(value);
        // Chosen again: the graphics device may be back.
        setWebglFailed(false);
        setWebgpuFailed(false);
        setMode(next);
        const v = videoRef.current;
        if (next === "auto" && v?.videoWidth) setAuto(autoLevel(v.videoWidth, v.videoHeight));
      }),
    [videoRef],
  );

  // A canvas just made is still empty: the video shows until it is drawn on.
  useLayoutEffect(() => setReady(false), [useGl, useGpu]);

  useEffect(() => {
    const video = videoRef.current;
    if (!isAuto || !active || !video) return;
    const pick = () => {
      if (video.videoWidth) setAuto(autoLevel(video.videoWidth, video.videoHeight));
    };
    pick();
    video.addEventListener("loadedmetadata", pick);
    video.addEventListener("resize", pick);
    return () => {
      video.removeEventListener("loadedmetadata", pick);
      video.removeEventListener("resize", pick);
    };
  }, [isAuto, active, src, videoRef]);

  /** The level in use does not work here, or is too slow for this video. */
  const giveUp = useRef<(slow: boolean) => void>(() => {});
  giveUp.current = (slow) => {
    if (isAuto) {
      const next = levelBelow(level);
      const v = videoRef.current;
      // A lost device says nothing about how fast this computer is.
      if (slow && v?.videoWidth) limitAuto(v.videoWidth, v.videoHeight, next);
      setAuto(next);
    } else if (gpu) setWebgpuFailed(true);
    else if (!slow) setWebglFailed(true);
  };

  // WebGL2, drawn at each video frame.
  useEffect(() => {
    if (!glLevel || !useGl) {
      rendererRef.current?.destroy();
      rendererRef.current = null;
      return;
    }
    const video = videoRef.current;
    const canvas = glCanvas.current;
    if (!video || !canvas) return;
    setReady(false);
    try {
      rendererRef.current ??= new WebGLCasRenderer(canvas, isAuto);
    } catch {
      giveUp.current(false);
      return;
    }
    const renderer = rendererRef.current;
    const pace = new PaceWatch();
    let alive = true;

    const draw = () => {
      if (!alive) return;
      try {
        if (renderer.render(video, CAS[glLevel])) setReady(true);
      } catch {
        alive = false;
        giveUp.current(false);
      }
    };
    const onSeeked = () => {
      pace.reset();
      draw();
    };
    // Right away for a paused picture.
    draw();
    video.addEventListener("seeked", onSeeked);
    video.addEventListener("loadeddata", draw);
    const stop = eachFrame(video, (shown) => {
      const late = renderer.behind() || shown > 1;
      draw();
      if (alive && isAuto && video.playbackRate <= 1 && !document.hidden && pace.frame(late)) {
        alive = false;
        giveUp.current(true);
      }
    });
    return () => {
      alive = false;
      stop();
      video.removeEventListener("seeked", onSeeked);
      video.removeEventListener("loadeddata", draw);
    };
  }, [glLevel, useGl, isAuto, src, videoRef]);

  useEffect(
    () => () => {
      rendererRef.current?.destroy();
      rendererRef.current = null;
    },
    [],
  );

  // Anime4K on WebGPU (keeps its own loop; safe against seeks and StrictMode).
  useEffect(() => {
    if (!useGpu) return;
    setReady(false);
    const video = videoRef.current;
    const canvas = gpuCanvas.current;
    if (!video || !canvas) return;
    if (!("gpu" in navigator)) {
      giveUp.current(false);
      return;
    }

    const pace = new PaceWatch();
    let alive = true;
    let renderer: WebGPUAnime4KRenderer | null = null;
    let starting = false;
    let stopFrames = () => {};
    let drawn = 0;

    const fail = (slow: boolean) => {
      if (!alive) return;
      alive = false;
      giveUp.current(slow);
    };
    const draw = () => {
      if (!alive || !renderer) return;
      if (renderer.renderFrame(video)) {
        drawn++;
        // Wait 2 rendered frames so D3D12/WebGPU swapchain has a presented image
        // before hiding the underlying <video> (prevents 1-frame black flash).
        if (drawn >= 2) setReady(true);
      }
    };

    const start = async () => {
      if (!alive || renderer || starting || video.videoWidth === 0 || video.videoHeight === 0) return;
      starting = true;
      try {
        const { WebGPUAnime4KRenderer } = await import("../webgpuAnime4k");
        if (!alive) return;
        const created = await WebGPUAnime4KRenderer.create(video, canvas, () => alive, fail, isAuto);
        if (!created) return;
        if (!alive) {
          created.destroy();
          return;
        }
        renderer = created;
        pace.reset();
        draw();
        stopFrames = eachFrame(video, (shown) => {
          // Still at work on the last frame: this one is left out.
          const late = !!renderer?.busy || shown > 1;
          draw();
          if (isAuto && video.playbackRate <= 1 && !document.hidden && pace.frame(late)) fail(true);
        });
      } catch {
        fail(false);
      } finally {
        starting = false;
      }
      onResize();
    };

    const stop = () => {
      stopFrames();
      stopFrames = () => {};
      renderer?.destroy();
      renderer = null;
      drawn = 0;
    };

    // The renderer is built for one picture size; a stream may change it.
    const onResize = () => {
      if (!alive || !renderer || renderer.fits(video)) return;
      stop();
      setReady(false);
      void start();
    };
    const onReady = () => {
      if (!renderer) void start();
      else draw();
    };
    const onSeeked = () => {
      pace.reset();
      draw();
    };

    // Wait until video has buffered & settled hardware decode (canplay / readyState >= 3)
    // before compiling WebGPU shaders so we don't overload the GPU driver at startup.
    if (video.readyState >= 3) void start();
    video.addEventListener("canplay", onReady);
    video.addEventListener("seeked", onSeeked);
    video.addEventListener("resize", onResize);
    return () => {
      alive = false;
      video.removeEventListener("canplay", onReady);
      video.removeEventListener("seeked", onSeeked);
      video.removeEventListener("resize", onResize);
      stop();
    };
  }, [useGpu, isAuto, src, videoRef]);

  const videoStyle: CSSProperties = {
    filter: active && glLevel && webglFailed ? FILTERS[glLevel] : "none",
    opacity: ready && (useGl || useGpu) ? 0 : 1,
  };
  const canvasStyle = { opacity: ready ? 1 : 0 };
  const layer = (
    <>
      {useGl && <canvas key="gl" ref={glCanvas} className="enhance-canvas" style={canvasStyle} />}
      {useGpu && <canvas key="gpu" ref={gpuCanvas} className="enhance-canvas" style={canvasStyle} />}
    </>
  );
  return { mode, setMode: saveEnhance, level, videoStyle, layer };
}
