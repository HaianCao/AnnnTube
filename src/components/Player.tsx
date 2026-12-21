import { pressable } from "../a11y";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useI18n } from "../i18n";
import { useCapabilities } from "../capabilities";
import {
  addHistory,
  fmtDuration,
  fmtSize,
  getProgress,
  openExternalUrl,
  saveProgress,
  setPref,
  streamUrl,
  subtitleUrl,
  thumbUrl,
} from "../api";
import type { MediaDetails, RemoteSubtitle } from "../types";
import { fmtUploadDate, qualityLabel } from "../mediaFormat";
import { VerifiedMark } from "./MediaBadges";
import { WebGLCasRenderer, type CasParams } from "../webglCas";
import type { WebGPUAnime4KRenderer } from "../webgpuAnime4k";
import {
  ArrowLeftIcon,
  CheckIcon,
  DownloadIcon,
  FastForwardIcon,
  FastRewindIcon,
  Forward10Icon,
  FullscreenIcon,
  GlobeIcon,
  PauseSolidIcon,
  PlaySolidIcon,
  Rewind10Icon,
  SettingsIcon,
  SparklesIcon,
  VolumeIcon,
  WinCloseIcon,
  WinMinIcon,
  WindowScreenIcon,
  ZapIcon,
} from "./Icons";

interface Props {
  path: string;
  mediaKey?: string;
  sourceName?: string;
  uploader?: string | null;
  description?: string;
  tags?: string[];
  uploadDate?: string | null;
  viewCount?: number | null;
  likeCount?: number | null;
  /** Optional source details (online) or probe results (local: width/height). */
  details?: MediaDetails | null;
  videoCodec?: string | null;
  fileSize?: number;
  fileExt?: string;
  modifiedAt?: number;
  audioSrc?: string;
  subtitles?: RemoteSubtitle[];
  subtitlePath?: string;
  thumbnail?: string | null;
  title: string;
  onDownload?: () => void;
  onNext?: () => void;
  nextTitle?: string;
  onReloadStream?: () => void;
  /** Opens the uploader's channel inside the app (its source lists channels). */
  onOpenChannel?: (url: string) => void;
  /** Shown under the details, e.g. related videos. */
  belowInfo?: ReactNode;
  onClose: () => void;
}

interface SubtitleCue {
  start: number;
  end: number;
  text: string;
}

function parseTimestampSec(raw: string): number {
  const parts = raw.trim().replace(",", ".").split(":");
  if (parts.length === 3) {
    return Number(parts[0]) * 3600 + Number(parts[1]) * 60 + Number(parts[2]);
  }
  if (parts.length === 2) {
    return Number(parts[0]) * 60 + Number(parts[1]);
  }
  return NaN;
}

function parseVttCues(rawText: string): SubtitleCue[] {
  const clean = rawText.replace(/^\uFEFF/, "").replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  const blocks = clean.split(/\n{2,}/);
  const cues: SubtitleCue[] = [];
  for (const block of blocks) {
    const lines = block.split("\n").map((l) => l.trim()).filter(Boolean);
    const tsIdx = lines.findIndex((l) => l.includes("-->"));
    if (tsIdx < 0) continue;
    const [rawStart, rawEndRest] = lines[tsIdx].split("-->");
    const rawEnd = (rawEndRest ?? "").trim().split(/\s+/)[0] ?? "";
    const start = parseTimestampSec(rawStart);
    const end = parseTimestampSec(rawEnd);
    if (!Number.isFinite(start) || !Number.isFinite(end) || end <= start) continue;
    const textLines = lines
      .slice(tsIdx + 1)
      .map((l) =>
        l
          .replace(/<\d{2}:\d{2}:\d{2}\.\d{3}>/g, "")
          .replace(/<\/?[^>]+>/g, "")
          .replace(/&amp;/g, "&")
          .replace(/&lt;/g, "<")
          .replace(/&gt;/g, ">")
          .replace(/&nbsp;/g, " ")
          .trim(),
      )
      .filter(Boolean);
    if (textLines.length === 0) continue;
    const text = textLines.join("\n");
    cues.push({ start, end, text });
  }
  return cues;
}

function srtToVttBlobUrl(text: string, isVtt: boolean): string {
  const clean = text.replace(/^\uFEFF/, "");
  const vtt = isVtt
    ? clean
    : "WEBVTT\n\n" +
      clean
        .replace(/\r+/g, "")
        .replace(/(\d{2}:\d{2}:\d{2}),(\d{3})/g, "$1.$2");
  return URL.createObjectURL(new Blob([vtt], { type: "text/vtt" }));
}

// Realtime enhancement modes:
//   off     = bản gốc
//   sharp   = WebGL2 Mitchell-Netravali + Denoise + CAS + FXAA (nhẹ)
//   vivid   = WebGL2 Mitchell-Netravali + Denoise + CAS + FXAA + Vibrance (mạnh)
//   anime4k = Anime4K WebGPU CNN (ModeA: Restore + Upscale CNN trên WebGPU)
// Fallback tự động về WebGL2 / CSS filter nếu WebGPU không khả dụng.
type EnhanceMode = "off" | "sharp" | "vivid" | "anime4k";

const ENHANCE_FILTERS: Record<EnhanceMode, string> = {
  off: "none",
  sharp: "contrast(1.12) saturate(1.08)",
  vivid: "contrast(1.18) saturate(1.28) brightness(1.02)",
  anime4k: "contrast(1.18) saturate(1.28) brightness(1.02)",
};

const ENHANCE_CAS: Record<"sharp" | "vivid", CasParams> = {
  sharp: { denoise: 0.35, deblur: 0.3, sharp: 0.45, contrast: 1.06, vibrance: 1.12, brightness: 1.0, aa: 0.75 },
  vivid: { denoise: 0.5, deblur: 0.55, sharp: 0.72, contrast: 1.12, vibrance: 1.32, brightness: 1.02, aa: 0.9 },
};

type OsdIcon = "play" | "pause" | "rewind" | "forward" | "vol" | "mute" | "rate";
interface OsdState {
  icon: OsdIcon;
  text: string;
}

const ENHANCE_KEY = "annntube_enhance";
const VOLUME_KEY = "annntube_volume";
const MUTED_KEY = "annntube_muted";

function loadEnhance(): EnhanceMode {
  try {
    const v = localStorage.getItem(ENHANCE_KEY);
    if (v === "sharp" || v === "vivid" || v === "anime4k" || v === "off") return v;
  } catch { /* ignore */ }
  return "off";
}

function loadVolume(): number {
  try {
    const v = Number(localStorage.getItem(VOLUME_KEY));
    if (Number.isFinite(v) && v >= 0 && v <= 1) return v;
  } catch { /* ignore */ }
  return 0.8;
}

function loadMuted(): boolean {
  try {
    return localStorage.getItem(MUTED_KEY) === "1";
  } catch { /* ignore */ }
  return false;
}

export default function Player({
  path,
  mediaKey,
  sourceName,
  uploader,
  description,
  tags,
  uploadDate,
  viewCount,
  likeCount,
  details,
  videoCodec,
  fileSize,
  fileExt,
  modifiedAt,
  audioSrc,
  subtitles,
  subtitlePath,
  thumbnail,
  title,
  onDownload,
  onNext,
  nextTitle,
  onReloadStream,
  onOpenChannel,
  belowInfo,
  onClose,
}: Props) {
  const { t, lang } = useI18n();
  const caps = useCapabilities();
  const [descExpanded, setDescExpanded] = useState(false);
  const [windowMode, setWindowMode] = useState(false);
  const [topBarVisible, setTopBarVisible] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<"main" | "speed" | "enhance" | "cc">("main");
  const [mediaErr, setMediaErr] = useState(false);
  useEffect(() => {
    setMediaErr(false);
    setDescExpanded(false);
    setSettingsOpen(false);
    setSettingsTab("main");
  }, [path]);
  const enhanceLabels: Record<EnhanceMode, string> = {
    off: t("player.enhanceOff"),
    sharp: t("player.enhanceSharp"),
    vivid: t("player.enhanceVivid"),
    anime4k: t("player.enhanceUltra"),
  };
  const videoRef = useRef<HTMLVideoElement>(null);
  const audioRef = useRef<HTMLAudioElement>(null);
  // Recent reloads of the separate audio track after it failed (see onError).
  const audioReloads = useRef<number[]>([]);
  // The video is paused by us (not the user) until the separate audio track
  // can play, so picture and sound start together after a seek.
  const holdingForAudio = useRef(false);
  const holdTimer = useRef<number | null>(null);
  // When the stream was last reloaded on its own after breaking off.
  const autoReloadAt = useRef(0);
  const subInputRef = useRef<HTMLInputElement>(null);
  const previewVideoRef = useRef<HTMLVideoElement>(null);
  const previewCanvasRef = useRef<HTMLCanvasElement>(null);
  const previewSeekTimer = useRef<number | null>(null);
  const lastPreviewSec = useRef<number>(-1);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const webgpuCanvasRef = useRef<HTMLCanvasElement>(null);
  const rendererRef = useRef<WebGLCasRenderer | null>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const barRef = useRef<HTMLDivElement>(null);
  const seekPreviewRef = useRef<HTMLDivElement>(null);
  const saveTimer = useRef<number | null>(null);
  const osdTimer = useRef<number | null>(null);
  const topBarTimer = useRef<number | null>(null);
  const topBarHovered = useRef(false);
  const [src, setSrc] = useState<string>("");
  const [playing, setPlaying] = useState(false);
  const [muted, setMuted] = useState(loadMuted);
  const [volume, setVolume] = useState(loadVolume);
  const [rate, setRate] = useState(1);
  const [cur, setCur] = useState(0);
  const [dur, setDur] = useState(0);
  const [showResume, setShowResume] = useState<number>(0);
  const [enhance, setEnhance] = useState<EnhanceMode>(loadEnhance);
  const [canvasReady, setCanvasReady] = useState(false);
  const [controlsVisible, setControlsVisible] = useState(false);
  const [hoverSeek, setHoverSeek] = useState<{ time: number; x: number; width: number } | null>(null);
  const [previewActive, setPreviewActive] = useState(false);
  const [hasPreviewFrame, setHasPreviewFrame] = useState(false);
  const [osd, setOsd] = useState<OsdState | null>(null);
  const [webglFailed, setWebglFailed] = useState(false);
  const [webgpuFailed, setWebgpuFailed] = useState<string>("");
  const [localSubs, setLocalSubs] = useState<RemoteSubtitle[]>([]);
  const localSubsRef = useRef<RemoteSubtitle[]>([]);
  localSubsRef.current = localSubs;
  const [activeSub, setActiveSub] = useState<string>("off");
  const [subCues, setSubCues] = useState<SubtitleCue[]>([]);
  const [nextCountdown, setNextCountdown] = useState<number | null>(null);
  const [isAudioOnly, setIsAudioOnly] = useState(false);
  const [audioOnlyMode, setAudioOnlyMode] = useState(false);
  const pendingSeekRef = useRef<{ time: number; play: boolean } | null>(null);
  const [coverUrl, setCoverUrl] = useState("");

  const effectiveAudioOnly = isAudioOnly || audioOnlyMode;
  const audioIsMaster = audioOnlyMode && !!audioSrc;
  const getActiveMedia = useCallback(
    (): HTMLMediaElement | null => (audioIsMaster ? audioRef.current : videoRef.current),
    [audioIsMaster],
  );

  const allSubs = [...(subtitles ?? []), ...localSubs];

  useEffect(() => {
    setNextCountdown(null);
    setShowResume(0);
    setCur(0);
    setDur(0);
    setIsAudioOnly(false);
    setAudioOnlyMode(false);
    pendingSeekRef.current = null;
    setHasPreviewFrame(false);
    setPreviewActive(false);
    lastPreviewSec.current = -1;
    setLocalSubs((prev) => {
      for (const s of prev) {
        if (s.url.startsWith("blob:")) URL.revokeObjectURL(s.url);
      }
      return [];
    });
    if (!subtitlePath) {
      setActiveSub("off");
      return;
    }
    let alive = true;
    void subtitleUrl(subtitlePath).then((u) => {
      if (!alive) return;
      const label = subtitlePath.split(/[/\\]/).pop() ?? t("player.savedSubtitle");
      setLocalSubs([{ lang: "saved", label, url: u }]);
      setActiveSub(u);
    });
    return () => {
      alive = false;
    };
  }, [path, subtitlePath]);

  useEffect(() => {
    if (activeSub === "off") {
      setSubCues([]);
      return;
    }
    let alive = true;
    void fetch(activeSub)
      .then((r) => (r.ok ? r.text() : ""))
      .then((txt) => {
        if (!alive) return;
        setSubCues(txt ? parseVttCues(txt) : []);
      })
      .catch(() => {
        if (alive) setSubCues([]);
      });
    return () => {
      alive = false;
    };
  }, [activeSub]);

  useEffect(() => {
    let alive = true;
    if (!thumbnail) {
      setCoverUrl("");
      return;
    }
    if (thumbnail.startsWith("http://") || thumbnail.startsWith("https://")) {
      setCoverUrl(thumbnail);
    } else {
      void thumbUrl(thumbnail).then((u) => {
        if (alive) setCoverUrl(u);
      });
    }
    return () => {
      alive = false;
    };
  }, [thumbnail]);

  useEffect(() => {
    if (nextCountdown == null) return;
    if (nextCountdown <= 0) {
      setNextCountdown(null);
      onNext?.();
      return;
    }
    const t = window.setTimeout(() => setNextCountdown((n) => (n != null ? n - 1 : null)), 1000);
    return () => window.clearTimeout(t);
  }, [nextCountdown, onNext]);

  const flashOsd = useCallback((icon: OsdIcon, text: string) => {
    setOsd({ icon, text });
    if (osdTimer.current != null) window.clearTimeout(osdTimer.current);
    osdTimer.current = window.setTimeout(() => setOsd(null), 750);
  }, []);

  const isRemote = path.startsWith("http://") || path.startsWith("https://");
  const numLocale = lang === "vi" ? "vi-VN" : lang === "en" ? "en-US" : lang;
  const uploadedText = fmtUploadDate(uploadDate, lang);
  const quality = qualityLabel(details?.width, details?.height);
  const storageKey = mediaKey ?? path;

  useEffect(() => {
    const a = audioRef.current;
    if (!a) return;
    a.volume = volume;
    a.muted = muted;
    a.playbackRate = rate;
  }, [volume, muted, rate, audioSrc]);

  const persist = useCallback(() => {
    const m = getActiveMedia();
    if (!m || !m.duration) return;
    void saveProgress(storageKey, m.currentTime, m.duration);
  }, [storageKey, getActiveMedia]);

  const togglePlay = useCallback(() => {
    const m = getActiveMedia();
    if (!m) return;
    if (holdingForAudio.current) {
      // Paused by us for the audio; the user wants it paused for real.
      holdingForAudio.current = false;
      if (holdTimer.current != null) window.clearTimeout(holdTimer.current);
      holdTimer.current = null;
      setPlaying(false);
      persist();
      flashOsd("pause", t("shorts.pause"));
      return;
    }
    if (m.paused) {
      void m.play();
      flashOsd("play", t("shorts.play"));
    } else {
      m.pause();
      persist();
      flashOsd("pause", t("shorts.pause"));
    }
  }, [getActiveMedia, persist, flashOsd, t]);

  const toggleAudioOnlyMode = useCallback(() => {
    if (!audioOnlyMode) {
      const v = videoRef.current;
      const a = audioRef.current;
      const time = v?.currentTime ?? 0;
      const wasPlaying = v ? !v.paused : false;
      if (audioSrc && a) {
        v?.pause();
        a.currentTime = time;
        a.volume = volume;
        a.muted = muted;
        a.playbackRate = rate;
        if (wasPlaying) void a.play().catch(() => undefined);
      }
      setAudioOnlyMode(true);
    } else {
      const a = audioRef.current;
      if (audioSrc && a) {
        pendingSeekRef.current = { time: a.currentTime, play: !a.paused };
      }
      setAudioOnlyMode(false);
    }
  }, [audioOnlyMode, audioSrc, volume, muted, rate]);

  const toggleFullscreen = useCallback(() => {
    const el = wrapRef.current;
    if (!el) return;
    if (document.fullscreenElement) void document.exitFullscreen();
    else void el.requestFullscreen();
  }, []);

  const pingTopBar = useCallback(() => {
    setTopBarVisible(true);
    if (topBarTimer.current != null) window.clearTimeout(topBarTimer.current);
    topBarTimer.current = window.setTimeout(() => {
      if (!topBarHovered.current) setTopBarVisible(false);
    }, 1800);
  }, []);

  const handleBoxMouseMove = useCallback((e: React.MouseEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const fromBottom = rect.bottom - e.clientY;
    const nearBottom = fromBottom <= Math.max(110, rect.height * 0.25);
    setControlsVisible(nearBottom);
    if (windowMode) {
      pingTopBar();
    }
  }, [windowMode, pingTopBar]);

  const setEnhanceMode = useCallback((next: EnhanceMode) => {
    setEnhance(next);
    setPref(ENHANCE_KEY, next);
  }, []);

  useEffect(() => {
    if (showResume <= 3) return;
    const t = window.setTimeout(() => setShowResume(0), 6000);
    return () => window.clearTimeout(t);
  }, [showResume]);

  const useAnime4K = enhance === "anime4k" && !webgpuFailed;
  const activeWebGLMode: "sharp" | "vivid" | null =
    enhance === "sharp" || enhance === "vivid"
      ? enhance
      : enhance === "anime4k" && webgpuFailed
        ? "vivid"
        : null;

  // WebGL2 CAS render loop synced to video frames
  useEffect(() => {
    if (!activeWebGLMode || webglFailed || effectiveAudioOnly) {
      rendererRef.current?.destroy();
      rendererRef.current = null;
      return;
    }
    const video = videoRef.current;
    const canvas = canvasRef.current;
    if (!video || !canvas) return;

    let renderer = rendererRef.current;
    if (!renderer) {
      try {
        renderer = new WebGLCasRenderer(canvas);
        rendererRef.current = renderer;
      } catch {
        setWebglFailed(true);
        return;
      }
    }

    const params: CasParams = ENHANCE_CAS[activeWebGLMode];
    let alive = true;
    let rafId = 0;
    let rvfcId = 0;

    const draw = () => {
      if (!alive) return;
      try {
        renderer!.render(video, params);
        setCanvasReady(true);
      } catch {
        setWebglFailed(true);
      }
    };

    // Render immediately for paused/static frames and on seeked
    draw();
    video.addEventListener("seeked", draw);
    video.addEventListener("loadeddata", draw);

    const hasRvfc = "requestVideoFrameCallback" in video;
    const onVfc = () => {
      if (!alive) return;
      draw();
      if (hasRvfc) {
        rvfcId = (video as HTMLVideoElement & {
          requestVideoFrameCallback: (cb: () => void) => number;
        }).requestVideoFrameCallback(onVfc);
      }
    };
    const onRaf = () => {
      if (!alive) return;
      if (!video.paused) draw();
      rafId = requestAnimationFrame(onRaf);
    };

    if (hasRvfc) {
      rvfcId = (video as HTMLVideoElement & {
        requestVideoFrameCallback: (cb: () => void) => number;
      }).requestVideoFrameCallback(onVfc);
    } else {
      rafId = requestAnimationFrame(onRaf);
    }

    return () => {
      alive = false;
      video.removeEventListener("seeked", draw);
      video.removeEventListener("loadeddata", draw);
      if (hasRvfc && rvfcId) {
        (video as HTMLVideoElement & {
          cancelVideoFrameCallback?: (id: number) => void;
        }).cancelVideoFrameCallback?.(rvfcId);
      }
      if (rafId) cancelAnimationFrame(rafId);
    };
  }, [activeWebGLMode, webglFailed, effectiveAudioOnly, src]);

  // Anime4K WebGPU pipeline (self-managed loop, safe against seek/StrictMode)
  useEffect(() => {
    setCanvasReady(false);
    if (!useAnime4K || effectiveAudioOnly) return;
    const video = videoRef.current;
    const canvas = webgpuCanvasRef.current;
    if (!video || !canvas) return;
    if (!("gpu" in navigator)) {
      setWebgpuFailed(t("player.webgpuOff"));
      return;
    }

    let alive = true;
    let renderer: WebGPUAnime4KRenderer | null = null;
    let rvfcId = 0;
    let rafId = 0;
    let renderedFrames = 0;

    const draw = () => {
      if (!alive || !renderer) return;
      if (renderer.renderFrame(video)) {
        renderedFrames++;
        // Wait 2 rendered frames so D3D12/WebGPU swapchain has a presented image
        // before hiding the underlying <video> (prevents 1-frame black flash).
        if (renderedFrames >= 2) {
          setCanvasReady(true);
        }
      }
    };

    const hasRvfc = "requestVideoFrameCallback" in video;
    const onVfc = () => {
      if (!alive) return;
      draw();
      if (hasRvfc) {
        rvfcId = (video as HTMLVideoElement & {
          requestVideoFrameCallback: (cb: () => void) => number;
        }).requestVideoFrameCallback(onVfc);
      }
    };
    const onRaf = () => {
      if (!alive) return;
      if (!video.paused) draw();
      rafId = requestAnimationFrame(onRaf);
    };

    const start = async () => {
      if (!alive || renderer || video.videoWidth === 0 || video.videoHeight === 0) return;
      try {
        const { WebGPUAnime4KRenderer } = await import("../webgpuAnime4k");
        if (!alive) return;
        const created = await WebGPUAnime4KRenderer.create(
          video,
          canvas,
          () => alive,
          () => {
            // Smoothly fall back to 60fps WebGL2 Vivid if GPU cannot sustain WebGPU CNN on high-res streams
            if (alive) setWebgpuFailed("GPU frame time exceeded budget");
          },
        );
        if (!created || !alive) return;
        renderer = created;
        draw();
        if (hasRvfc) {
          rvfcId = (video as HTMLVideoElement & {
            requestVideoFrameCallback: (cb: () => void) => number;
          }).requestVideoFrameCallback(onVfc);
        } else {
          rafId = requestAnimationFrame(onRaf);
        }
      } catch (e) {
        if (alive) setWebgpuFailed(String(e));
      }
    };

    const onReady = () => {
      if (!renderer) void start();
      else draw();
    };

    // Wait until video has buffered & settled hardware decode (canplay / readyState >= 3)
    // before compiling WebGPU shaders so we don't overload the GPU driver at startup.
    if (video.readyState >= 3 && video.videoWidth > 0) {
      void start();
    }
    video.addEventListener("canplay", onReady);
    video.addEventListener("seeked", draw);

    return () => {
      alive = false;
      video.removeEventListener("canplay", onReady);
      video.removeEventListener("seeked", draw);
      if (hasRvfc && rvfcId) {
        (video as HTMLVideoElement & {
          cancelVideoFrameCallback?: (id: number) => void;
        }).cancelVideoFrameCallback?.(rvfcId);
      }
      if (rafId) cancelAnimationFrame(rafId);
      renderer?.destroy();
      renderer = null;
    };
  }, [useAnime4K, effectiveAudioOnly, src]);

  useEffect(() => {
    // A new track starts unheld, with a fresh reload budget.
    holdingForAudio.current = false;
    audioReloads.current = [];
    return () => {
      if (holdTimer.current != null) window.clearTimeout(holdTimer.current);
      holdTimer.current = null;
    };
  }, [audioSrc, audioOnlyMode]);

  useEffect(() => {
    return () => {
      if (saveTimer.current != null) window.clearTimeout(saveTimer.current);
      if (osdTimer.current != null) window.clearTimeout(osdTimer.current);
      if (topBarTimer.current != null) window.clearTimeout(topBarTimer.current);
      if (previewSeekTimer.current != null) window.clearTimeout(previewSeekTimer.current);
      rendererRef.current?.destroy();
      rendererRef.current = null;
      for (const s of localSubsRef.current) {
        if (s.url.startsWith("blob:")) URL.revokeObjectURL(s.url);
      }
    };
  }, []);

  useEffect(() => {
    let alive = true;
    (async () => {
      const url = isRemote ? path : await streamUrl(path);
      if (!alive) return;
      setSrc(url);
      await addHistory(storageKey).catch(() => undefined);
      const pos = await getProgress(storageKey).catch(() => 0);
      if (!alive) return;
      if (pos > 3) {
        setShowResume(pos);
        const v = videoRef.current;
        if (v && v.readyState >= 1 && v.currentTime < 2 && pos < (v.duration || Infinity) - 5) {
          v.currentTime = pos;
        }
      }
    })();
    return () => {
      alive = false;
    };
  }, [path, isRemote, storageKey]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (
        e.target instanceof HTMLInputElement ||
        e.target instanceof HTMLTextAreaElement ||
        e.target instanceof HTMLSelectElement
      ) {
        return;
      }
      // Space and Enter on a focused button press that button, not the player.
      if (
        (e.key === " " || e.key === "Enter") &&
        e.target instanceof HTMLElement &&
        e.target.closest("button, [role='button']")
      ) {
        return;
      }
      const v = getActiveMedia();
      if (!v) return;
      const k = e.key.toLowerCase();
      if (e.key === "Escape") {
        if (settingsOpen) {
          setSettingsOpen(false);
          return;
        }
        if (windowMode) {
          setWindowMode(false);
          return;
        }
      }
      if (e.code === "Space" || k === "k") {
        e.preventDefault();
        togglePlay();
      } else if (k === "m") {
        v.muted = !v.muted;
        setMuted(v.muted);
        setPref(MUTED_KEY, v.muted ? "1" : "0");
        flashOsd(v.muted ? "mute" : "vol", v.muted ? t("player.muted") : t("player.unmuted"));
      } else if (k === "f") {
        toggleFullscreen();
      } else if (k === "j") {
        v.currentTime = Math.max(0, v.currentTime - 10);
        flashOsd("rewind", "−10s");
      } else if (k === "l") {
        v.currentTime = Math.min(v.duration || 0, v.currentTime + 10);
        flashOsd("forward", "+10s");
      } else if (e.key === "ArrowLeft") {
        v.currentTime = Math.max(0, v.currentTime - 5);
        flashOsd("rewind", "−5s");
      } else if (e.key === "ArrowRight") {
        v.currentTime = Math.min(v.duration || 0, v.currentTime + 5);
        flashOsd("forward", "+5s");
      } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
        e.preventDefault();
        const delta = e.key === "ArrowUp" ? 0.05 : -0.05;
        const next = Math.round(Math.min(1, Math.max(0, volume + delta)) * 100) / 100;
        setVolume(next);
        v.volume = next;
        v.muted = next === 0;
        setMuted(next === 0);
        setPref(VOLUME_KEY, String(next));
        setPref(MUTED_KEY, next === 0 ? "1" : "0");
        flashOsd(next === 0 ? "mute" : "vol", `${Math.round(next * 100)}%`);
      } else if (/^[0-9]$/.test(e.key) && v.duration) {
        const ratio = Number(e.key) / 10;
        v.currentTime = ratio * v.duration;
        flashOsd("forward", `${Number(e.key) * 10}% (${fmtDuration(v.currentTime)})`);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [getActiveMedia, togglePlay, toggleFullscreen, flashOsd, volume, settingsOpen, windowMode]);

  const seekTo = (clientX: number) => {
    const v = getActiveMedia();
    const bar = barRef.current;
    if (!v || !bar || !v.duration) return;
    const rect = bar.getBoundingClientRect();
    const ratio = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
    v.currentTime = ratio * v.duration;
    setCur(v.currentTime);
  };

  const handleSeekHover = (clientX: number) => {
    const bar = barRef.current;
    if (!bar || !dur) return;
    if (!isRemote && !previewActive) setPreviewActive(true);
    const rect = bar.getBoundingClientRect();
    const x = Math.min(rect.width, Math.max(0, clientX - rect.left));
    const time = (x / rect.width) * dur;
    setHoverSeek({ time, x, width: rect.width });

    if (isRemote) return;
    const pv = previewVideoRef.current;
    if (!pv || pv.readyState < 1) return;
    if (Math.abs(time - lastPreviewSec.current) < 0.8) return;
    if (previewSeekTimer.current != null) window.clearTimeout(previewSeekTimer.current);
    previewSeekTimer.current = window.setTimeout(() => {
      lastPreviewSec.current = time;
      if (pv && !pv.seeking) {
        pv.currentTime = time;
      }
    }, 60);
  };

  // Centres the hover label on the pointer. Measured, because the box is 160 px
  // wide only once a preview frame shows; online videos show just the time.
  useLayoutEffect(() => {
    const el = seekPreviewRef.current;
    const bar = barRef.current;
    if (!el || !bar || !hoverSeek) return;
    const parent = el.offsetParent as HTMLElement | null;
    const room = parent?.clientWidth ?? bar.offsetLeft * 2 + hoverSeek.width;
    const w = el.offsetWidth;
    const left = bar.offsetLeft + hoverSeek.x - w / 2;
    el.style.left = `${Math.min(Math.max(8, left), Math.max(8, room - w - 8))}px`;
  }, [hoverSeek, hasPreviewFrame]);

  const drawPreviewFrame = () => {
    const pv = previewVideoRef.current;
    const pc = previewCanvasRef.current;
    if (!pv || !pc || pv.videoWidth === 0 || pv.videoHeight === 0) return;
    const ctx = pc.getContext("2d");
    if (!ctx) return;
    ctx.drawImage(pv, 0, 0, pc.width, pc.height);
    setHasPreviewFrame(true);
  };

  const handleBoxDoubleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const target = e.target as HTMLElement;
    if (target.closest(".player-controls") || target.closest(".resume-banner")) return;
    const v = getActiveMedia();
    if (!v) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const relX = (e.clientX - rect.left) / rect.width;
    if (relX < 0.3) {
      v.currentTime = Math.max(0, v.currentTime - 10);
      flashOsd("rewind", "−10s");
    } else if (relX > 0.7) {
      v.currentTime = Math.min(v.duration || 0, v.currentTime + 10);
      flashOsd("forward", "+10s");
    } else {
      toggleFullscreen();
    }
  };

  /** Reloads a failed or stuck audio track at the video's time, a few times a
   *  minute at most. */
  const reloadAudio = () => {
    const a = audioRef.current;
    const v = videoRef.current;
    if (!a || !v || audioIsMaster || !audioSrc) return false;
    const now = Date.now();
    audioReloads.current = audioReloads.current.filter((t) => now - t < 60_000);
    if (audioReloads.current.length >= 3) return false;
    audioReloads.current.push(now);
    a.load();
    a.addEventListener(
      "loadedmetadata",
      () => {
        const cur = videoRef.current;
        if (!cur) return;
        a.currentTime = cur.currentTime;
        if (!cur.paused) void a.play().catch(() => undefined);
      },
      { once: true },
    );
    return true;
  };

  const clearHoldTimer = () => {
    if (holdTimer.current != null) window.clearTimeout(holdTimer.current);
    holdTimer.current = null;
  };

  /** Resumes a video held for its audio track. */
  const releaseAudioHold = () => {
    if (!holdingForAudio.current) return;
    holdingForAudio.current = false;
    clearHoldTimer();
    const v = videoRef.current;
    if (v && v.paused) void v.play().catch(() => undefined);
  };

  /** Pauses a playing video while its audio track is still loading. A track
   *  that stays stuck is reloaded; when reloads run out the video goes on
   *  without waiting, so it never stays frozen. */
  const holdForAudio = () => {
    const v = videoRef.current;
    const a = audioRef.current;
    if (!v || !a || !audioSrc || audioIsMaster || v.paused || holdingForAudio.current) return;
    holdingForAudio.current = true;
    v.pause();
    if (!a.paused) a.pause();
    const wait = () => {
      holdTimer.current = window.setTimeout(() => {
        if (!holdingForAudio.current) return;
        if (reloadAudio()) wait();
        else releaseAudioHold();
      }, 8000);
    };
    wait();
  };

  /** Lets a held video go once the audio track can play. */
  const onAudioReady = () => {
    const a = audioRef.current;
    if (a && !a.seeking && a.readyState >= 3) releaseAudioHold();
  };

  /** Moves the separate audio track to the video's time. Skips a track that is
   *  already there or still seeking: the built-in HLS player fails on a seek
   *  issued on top of another one, and the track then stays silent. */
  const syncAudioTime = (threshold: number) => {
    const a = audioRef.current;
    const v = videoRef.current;
    if (!a || !v || !audioSrc || a.seeking) return;
    if (Math.abs(a.currentTime - v.currentTime) > threshold) a.currentTime = v.currentTime;
  };

  const onTimeUpdate = () => {
    const v = videoRef.current;
    if (!v) return;
    setCur(v.currentTime);
    const a = audioRef.current;
    if (a && audioSrc) {
      // Only correct drift once the audio has caught up: re-seeking a track
      // that is still loading (HLS after a seek) restarts its load each time,
      // and it would never play.
      const drift = Math.abs(a.currentTime - v.currentTime);
      if (!a.seeking && a.readyState >= 3 && drift > 0.25) {
        a.currentTime = v.currentTime;
      } else if (a.seeking && drift > 3 && !v.paused) {
        // Stuck on an old seek while the video plays on elsewhere.
        reloadAudio();
      }
      if (!v.paused && (a.seeking || a.readyState < 3)) {
        holdForAudio();
      } else if (!v.paused && a.paused) {
        void a.play().catch(() => undefined);
      }
    }
    if (saveTimer.current == null) {
      saveTimer.current = window.setTimeout(() => {
        saveTimer.current = null;
        persist();
      }, 5000);
    }
  };

  const onLoaded = () => {
    const v = videoRef.current;
    if (!v) return;
    setDur(v.duration || 0);
    setIsAudioOnly(v.videoWidth === 0 || v.videoHeight === 0);
    v.volume = volume;
    v.muted = muted;
    v.playbackRate = rate;
    const pending = pendingSeekRef.current;
    if (pending) {
      pendingSeekRef.current = null;
      v.currentTime = pending.time;
      if (pending.play) void v.play().catch(() => undefined);
      else v.pause();
      return;
    }
    if (showResume > 3 && showResume < (v.duration || 0) - 5) {
      v.currentTime = showResume;
    }
    void v.play().catch(() => undefined);
  };

  const pct = dur > 0 ? (cur / dur) * 100 : 0;

  return (
    <div className={`player-wrap${windowMode ? " window-mode" : ""}`} ref={wrapRef}>
      <div className="player-header">
        <button
          className="player-back"
          onClick={() => {
            persist();
            onClose();
          }}
        >
          <ArrowLeftIcon size={16} />
          <span>{t("player.back")}</span>
        </button>
        <h2 className="player-title">{title}</h2>
      </div>
      <div
        className="player-box"
        onMouseMove={handleBoxMouseMove}
        onMouseLeave={() => {
          if (!settingsOpen) setControlsVisible(false);
          setHoverSeek(null);
        }}
        onClick={(e) => {
          if (settingsOpen && !(e.target as HTMLElement).closest(".player-settings-wrap")) {
            setSettingsOpen(false);
          }
        }}
        onDoubleClick={handleBoxDoubleClick}
      >
        {windowMode && (
          <div
            className={`player-win-bar${topBarVisible ? " visible" : ""}`}
            data-tauri-drag-region
            onMouseEnter={() => {
              topBarHovered.current = true;
              setTopBarVisible(true);
              if (topBarTimer.current != null) window.clearTimeout(topBarTimer.current);
            }}
            onMouseLeave={() => {
              topBarHovered.current = false;
              pingTopBar();
            }}
            onClick={(e) => e.stopPropagation()}
          >
            <span className="player-win-title" data-tauri-drag-region>{title}</span>
            <div className="player-win-actions">
              <button
                className="player-win-btn"
                onClick={() => setWindowMode(false)}
                title={t("player.exitWindowMode")}
              >
                <WindowScreenIcon size={14} />
              </button>
              <button
                className="player-win-btn"
                onClick={() => void getCurrentWindow().minimize()}
                title={t("win.minimize")}
              >
                <WinMinIcon size={13} />
              </button>
              <button
                className="player-win-btn close"
                onClick={() => void getCurrentWindow().close()}
                title={t("win.close")}
              >
                <WinCloseIcon size={13} />
              </button>
            </div>
          </div>
        )}
        {audioSrc && (
          <audio
            ref={audioRef}
            src={audioSrc}
            muted={muted}
            preload="auto"
            style={{ display: "none" }}
            onPlay={() => {
              if (audioIsMaster) setPlaying(true);
            }}
            onError={() => void reloadAudio()}
            onWaiting={() => {
              if (!audioIsMaster) holdForAudio();
            }}
            onCanPlay={onAudioReady}
            onSeeked={onAudioReady}
            onPause={() => {
              if (audioIsMaster) {
                setPlaying(false);
                persist();
              }
            }}
            onTimeUpdate={() => {
              if (!audioIsMaster) return;
              const a = audioRef.current;
              if (!a) return;
              setCur(a.currentTime);
              if (saveTimer.current == null) {
                saveTimer.current = window.setTimeout(() => {
                  saveTimer.current = null;
                  persist();
                }, 5000);
              }
            }}
            onDurationChange={() => {
              if (!audioIsMaster) return;
              const a = audioRef.current;
              if (a && a.duration) setDur(a.duration);
            }}
            onEnded={() => {
              if (!audioIsMaster) return;
              persist();
              if (onNext) setNextCountdown(5);
            }}
          />
        )}
        <video
          ref={videoRef}
          src={audioIsMaster ? undefined : (src || undefined)}
          crossOrigin="anonymous"
          style={{
            filter:
              enhance !== "off" && webglFailed && !useAnime4K
                ? ENHANCE_FILTERS[enhance === "anime4k" ? "vivid" : enhance]
                : "none",
            opacity: enhance !== "off" && canvasReady && (!webglFailed || useAnime4K) ? 0 : 1,
          }}
          onClick={togglePlay}
          onPlay={() => {
            setPlaying(true);
            const a = audioRef.current;
            const v = videoRef.current;
            if (a && audioSrc && v) {
              syncAudioTime(0.2);
              void a.play().catch(() => undefined);
            }
          }}
          onPause={() => {
            // Our own pause while the audio catches up: still "playing".
            if (holdingForAudio.current) return;
            setPlaying(false);
            audioRef.current?.pause();
            persist();
          }}
          onSeeked={() => syncAudioTime(0.05)}
          onWaiting={() => {
            audioRef.current?.pause();
          }}
          onPlaying={() => {
            const a = audioRef.current;
            const v = videoRef.current;
            if (a && audioSrc && v && !v.paused) {
              syncAudioTime(0.2);
              void a.play().catch(() => undefined);
            }
          }}
          onLoadedMetadata={(e) => {
            setMediaErr(false);
            onLoaded();
            void e;
          }}
          onError={() => {
            if (!src) return;
            // A remote link that expired or was refused mid-play: fetch a fresh
            // one once and carry on from here; ask the user only if it breaks
            // again soon after.
            if (onReloadStream && Date.now() - autoReloadAt.current > 30_000) {
              autoReloadAt.current = Date.now();
              persist();
              onReloadStream();
              return;
            }
            setMediaErr(true);
          }}
          onTimeUpdate={onTimeUpdate}
          onDurationChange={() => {
            const v = videoRef.current;
            if (v) setDur(v.duration || 0);
          }}
          onEnded={() => {
            audioRef.current?.pause();
            persist();
            if (onNext) setNextCountdown(5);
          }}
          playsInline
        />
        <video
          ref={previewVideoRef}
          src={!isRemote && previewActive && src ? src : undefined}
          crossOrigin="anonymous"
          muted
          preload="metadata"
          onSeeked={drawPreviewFrame}
          style={{ position: "fixed", width: 0, height: 0, opacity: 0, pointerEvents: "none" }}
        />
        {effectiveAudioOnly && (
          <div className="audio-cover-stage" {...pressable(togglePlay, playing ? t("player.pause") : t("player.play"))}>
            {coverUrl ? (
              <img src={coverUrl} alt="" className="audio-cover-img" referrerPolicy="no-referrer" />
            ) : (
              <div className="audio-cover-disc">♪</div>
            )}
            <div className="audio-cover-label">{title}</div>
          </div>
        )}
        {activeWebGLMode && !webglFailed && (
          <canvas
            ref={canvasRef}
            className="enhance-canvas"
            style={{ opacity: canvasReady ? 1 : 0 }}
          />
        )}
        {useAnime4K && (
          <canvas
            ref={webgpuCanvasRef}
            className="enhance-canvas"
            style={{ opacity: canvasReady ? 1 : 0 }}
          />
        )}
        {activeSub !== "off" && subCues.length > 0 && (() => {
          const activeLines: string[] = [];
          for (const c of subCues) {
            if (cur >= c.start && cur <= c.end) {
              for (const line of c.text.split("\n")) {
                if (line && !activeLines.includes(line)) activeLines.push(line);
              }
            }
          }
          if (activeLines.length === 0) return null;
          return (
            <div className={`player-sub-overlay${controlsVisible ? " lifted" : ""}`}>
              <span className="player-sub-text">{activeLines.join("\n")}</span>
            </div>
          );
        })()}
        {mediaErr && (
          <div className="resume-banner">
            <span>{t("player.streamErr")}</span>
            {onReloadStream && (
              <button
                onClick={() => {
                  setMediaErr(false);
                  onReloadStream();
                }}
              >
                {t("player.reloadStream")}
              </button>
            )}
          </div>
        )}
        {showResume > 3 && (
          <div className="resume-banner">
            {t("player.resumeFrom", { time: fmtDuration(showResume) })}
            <button onClick={() => setShowResume(0)}>OK</button>
            <button
              onClick={() => {
                const v = videoRef.current;
                if (v) v.currentTime = 0;
                setShowResume(0);
              }}
            >
              {t("player.fromStart")}
            </button>
          </div>
        )}
        {nextCountdown != null && onNext && (
          <div className="resume-banner">
            <span>
              {t("player.nextIn", { s: nextCountdown })}{nextTitle ? `: ${nextTitle}` : ""}
            </span>
            <button
              onClick={() => {
                setNextCountdown(null);
                onNext();
              }}
            >
              {t("player.playNow")}
            </button>
            <button onClick={() => setNextCountdown(null)}>{t("player.cancel")}</button>
          </div>
        )}
        {osd && (
          <div className="player-osd">
            {osd.icon === "play" && <PlaySolidIcon size={16} />}
            {osd.icon === "pause" && <PauseSolidIcon size={16} />}
            {osd.icon === "rewind" && <FastRewindIcon size={17} />}
            {osd.icon === "forward" && <FastForwardIcon size={17} />}
            {osd.icon === "vol" && <VolumeIcon size={16} />}
            {osd.icon === "mute" && <VolumeIcon size={16} muted />}
            {osd.icon === "rate" && <ZapIcon size={15} />}
            <span>{osd.text}</span>
          </div>
        )}
        <div className={`player-controls${!controlsVisible && !settingsOpen ? " hidden" : ""}`}>
          {hoverSeek && (
            <div className="seek-preview" ref={seekPreviewRef}>
              <canvas
                ref={previewCanvasRef}
                width={160}
                height={90}
                style={{ display: hasPreviewFrame ? "block" : "none" }}
              />
              <div className="seek-preview-time">{fmtDuration(hoverSeek.time)}</div>
            </div>
          )}
          <div
            className="seekbar"
            ref={barRef}
            onMouseMove={(e) => handleSeekHover(e.clientX)}
            onMouseLeave={() => setHoverSeek(null)}
            onClick={(e) => seekTo(e.clientX)}
            role="slider"
            aria-label={t("player.seek")}
            aria-valuemin={0}
            aria-valuemax={Math.round(dur)}
            aria-valuenow={Math.round(cur)}
            aria-valuetext={`${fmtDuration(cur) || "0:00"} / ${fmtDuration(dur)}`}
            onMouseDown={() => {
              const move = (ev: MouseEvent) => seekTo(ev.clientX);
              const up = () => {
                window.removeEventListener("mousemove", move);
                window.removeEventListener("mouseup", up);
                persist();
              };
              window.addEventListener("mousemove", move);
              window.addEventListener("mouseup", up);
            }}
          >
            <div className="seekbar-fill" style={{ width: `${pct}%` }} />
            <div className="seekbar-knob" style={{ left: `${pct}%` }} />
          </div>
          <div className="controls-row">
            <button
              className="ctl-btn"
              onClick={togglePlay}
              title={`${playing ? t("player.pause") : t("player.play")} (Space / K)`}
            >
              {playing ? <PauseSolidIcon size={18} /> : <PlaySolidIcon size={18} />}
            </button>
            <button
              className="ctl-btn"
              onClick={() => {
                const m = getActiveMedia();
                if (m) m.currentTime = Math.max(0, m.currentTime - 10);
                flashOsd("rewind", "−10s");
              }}
              title={`${t("player.back10")} (J)`}
            >
              <Rewind10Icon size={18} />
            </button>
            <button
              className="ctl-btn"
              onClick={() => {
                const m = getActiveMedia();
                if (m) m.currentTime = Math.min(m.duration || 0, m.currentTime + 10);
                flashOsd("forward", "+10s");
              }}
              title={`${t("player.forward10")} (L)`}
            >
              <Forward10Icon size={18} />
            </button>
            <span className="time-label">
              {fmtDuration(cur)} / {fmtDuration(dur)}
            </span>
            <button
              className="ctl-btn"
              onClick={() => {
                const m = getActiveMedia();
                if (!m) return;
                m.muted = !m.muted;
                setMuted(m.muted);
                setPref(MUTED_KEY, m.muted ? "1" : "0");
                flashOsd(m.muted ? "mute" : "vol", m.muted ? t("player.muted") : t("player.unmuted"));
              }}
              title={`${muted ? t("player.unmute") : t("player.mute")} (M)`}
            >
              <VolumeIcon size={18} muted={muted || volume === 0} />
            </button>
            <input
              type="range"
              aria-label={t("player.volume")}
              min={0}
              max={1}
              step={0.05}
              value={muted ? 0 : volume}
              onChange={(e) => {
                const val = Number(e.target.value);
                setVolume(val);
                const m = getActiveMedia();
                if (m) {
                  m.volume = val;
                  m.muted = val === 0;
                  setMuted(val === 0);
                }
                setPref(VOLUME_KEY, String(val));
                setPref(MUTED_KEY, val === 0 ? "1" : "0");
              }}
              className="vol-slider"
            />
            <span style={{ flex: 1 }} />
            <input
              ref={subInputRef}
              type="file"
              accept=".srt,.vtt"
              style={{ display: "none" }}
              onChange={async (e) => {
                const f = e.target.files?.[0];
                e.target.value = "";
                if (!f) return;
                const txt = await f.text();
                const url = srtToVttBlobUrl(txt, f.name.toLowerCase().endsWith(".vtt"));
                setLocalSubs((prev) => [...prev, { lang: "local", label: f.name, url }]);
                setActiveSub(url);
                setSettingsOpen(false);
              }}
            />
            {onNext && (
              <button
                className="ctl-btn"
                onClick={onNext}
                title={nextTitle ? `${t("player.nextEp")}: ${nextTitle}` : t("player.nextEp")}
              >
                <span>{t("player.nextEp")} ⏭</span>
              </button>
            )}
            <div className="player-settings-wrap" onClick={(e) => e.stopPropagation()}>
              {settingsOpen && (
                <div className="player-settings-menu">
                  {settingsTab === "main" && (
                    <>
                      <button className="psm-row" onClick={() => setSettingsTab("cc")}>
                        <span>{t("player.subtitles")}</span>
                        <span className="psm-val">
                          {activeSub === "off"
                            ? t("player.ccOff").replace(/^CC:\s*/i, "")
                            : (allSubs.find((s) => s.url === activeSub)?.label ?? "On")} ›
                        </span>
                      </button>
                      <button className="psm-row" onClick={() => setSettingsTab("enhance")}>
                        <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                          <SparklesIcon size={13} />
                          {t("player.enhance")}
                        </span>
                        <span className="psm-val">{enhanceLabels[enhance]} ›</span>
                      </button>
                      <button className="psm-row" onClick={() => setSettingsTab("speed")}>
                        <span>{t("player.speed")}</span>
                        <span className="psm-val">{rate}× ›</span>
                      </button>
                      <button
                        className={`psm-row${audioOnlyMode ? " active" : ""}`}
                        onClick={() => {
                          toggleAudioOnlyMode();
                          setSettingsOpen(false);
                        }}
                      >
                        <span>♪ {t("player.audioOnly")}</span>
                        <span className="psm-val">{audioOnlyMode ? t("player.on") : t("player.off")}</span>
                      </button>
                    </>
                  )}
                  {settingsTab === "cc" && (
                    <>
                      <button className="psm-head" onClick={() => setSettingsTab("main")}>
                        ‹ {t("player.subtitles")}
                      </button>
                      <button
                        className={`psm-row${activeSub === "off" ? " active" : ""}`}
                        onClick={() => {
                          setActiveSub("off");
                          setSettingsOpen(false);
                        }}
                      >
                        <span>{t("player.ccOff")}</span>
                        {activeSub === "off" && <CheckIcon size={14} />}
                      </button>
                      {allSubs.map((s, i) => (
                        <button
                          key={`${s.lang}-${i}`}
                          className={`psm-row${activeSub === s.url ? " active" : ""}`}
                          onClick={() => {
                            setActiveSub(s.url);
                            setSettingsOpen(false);
                          }}
                        >
                          <span>{s.label}</span>
                          {activeSub === s.url && <CheckIcon size={14} />}
                        </button>
                      ))}
                      <button
                        className="psm-row psm-action"
                        onClick={() => subInputRef.current?.click()}
                      >
                        <span>{t("player.ccPick")}</span>
                      </button>
                    </>
                  )}
                  {settingsTab === "enhance" && (
                    <>
                      <button className="psm-head" onClick={() => setSettingsTab("main")}>
                        ‹ {t("player.enhance")}
                      </button>
                      {(["off", "sharp", "vivid", "anime4k"] as EnhanceMode[]).map((m) => (
                        <button
                          key={m}
                          className={`psm-row${enhance === m ? " active" : ""}`}
                          onClick={() => {
                            setEnhanceMode(m);
                            setSettingsOpen(false);
                          }}
                        >
                          <span>{enhanceLabels[m]}</span>
                          {enhance === m && <CheckIcon size={14} />}
                        </button>
                      ))}
                    </>
                  )}
                  {settingsTab === "speed" && (
                    <>
                      <button className="psm-head" onClick={() => setSettingsTab("main")}>
                        ‹ {t("player.speed")}
                      </button>
                      {[0.5, 0.75, 1, 1.25, 1.5, 2].map((r) => (
                        <button
                          key={r}
                          className={`psm-row${rate === r ? " active" : ""}`}
                          onClick={() => {
                            setRate(r);
                            const m = getActiveMedia();
                            if (m) m.playbackRate = r;
                            flashOsd("rate", `${r}×`);
                            setSettingsOpen(false);
                          }}
                        >
                          <span>{r}×</span>
                          {rate === r && <CheckIcon size={14} />}
                        </button>
                      ))}
                    </>
                  )}
                </div>
              )}
              <button
                className={`ctl-btn${settingsOpen || enhance !== "off" || activeSub !== "off" || rate !== 1 || audioOnlyMode ? " has-active" : ""}`}
                onClick={() => {
                  setSettingsTab("main");
                  setSettingsOpen((o) => !o);
                }}
                title={t("player.settings")}
              >
                <SettingsIcon size={17} />
              </button>
            </div>
            {caps.window_controls && (
            <button
              className={`ctl-btn${windowMode ? " has-active" : ""}`}
              onClick={() => {
                if (document.fullscreenElement) void document.exitFullscreen();
                setWindowMode((w) => !w);
              }}
              title={windowMode ? t("player.exitWindowMode") : t("player.windowMode")}
            >
              <WindowScreenIcon size={17} />
            </button>
            )}
            <button className="ctl-btn" onClick={toggleFullscreen} title={t("player.fullscreen")}>
              <FullscreenIcon size={17} />
            </button>
          </div>
        </div>
      </div>
      <section className="player-meta-card">
        <div className="player-meta-top">
          <div className="player-meta-badges">
            {sourceName && <span className="player-meta-source">{sourceName}</span>}
            {uploader &&
              (details?.channel_url ? (
                <button
                  className="player-meta-uploader as-link"
                  title={t("player.openChannel")}
                  onClick={() =>
                    onOpenChannel ? onOpenChannel(details.channel_url!) : void openExternalUrl(details.channel_url!)
                  }
                >
                  {uploader}
                  <VerifiedMark details={details} />
                </button>
              ) : (
                <span className="player-meta-uploader">
                  {uploader}
                  <VerifiedMark details={details} />
                </span>
              ))}
            {typeof details?.channel_followers === "number" && details.channel_followers > 0 && (
              <span className="player-meta-stat">
                {t("player.followers", { n: details.channel_followers.toLocaleString(numLocale) })}
              </span>
            )}
            {details?.live_status === "is_live" && <span className="live-badge">{t("card.live")}</span>}
            {details?.live_status === "is_live" && typeof details.concurrent_viewers === "number" && (
              <span className="player-meta-stat">
                {t("card.watching", { n: details.concurrent_viewers.toLocaleString(numLocale) })}
              </span>
            )}
            {typeof viewCount === "number" && viewCount > 0 && (
              <span className="player-meta-stat">{t("player.views", { n: viewCount.toLocaleString(numLocale) })}</span>
            )}
            {typeof likeCount === "number" && likeCount > 0 && (
              <span className="player-meta-stat">👍 {t("player.likes", { n: likeCount.toLocaleString(numLocale) })}</span>
            )}
            {typeof details?.comment_count === "number" && details.comment_count > 0 && (
              <span className="player-meta-stat">
                {t("player.comments", { n: details.comment_count.toLocaleString(numLocale) })}
              </span>
            )}
            {uploadedText ? (
              <span className="player-meta-stat" title={t("player.uploaded")}>
                {uploadedText}
              </span>
            ) : !isRemote && modifiedAt ? (
              <span className="player-meta-stat">{new Date(modifiedAt).toLocaleDateString(numLocale)}</span>
            ) : null}
            {quality || videoCodec ? (
              <span className="player-meta-stat">
                {[quality, videoCodec?.toUpperCase()].filter(Boolean).join(" · ")}
              </span>
            ) : null}
            {details?.categories && details.categories.length > 0 && (
              <span className="player-meta-stat">{details.categories.join(", ")}</span>
            )}
            {!isRemote && fileSize && fileSize > 0 ? (
              <span className="player-meta-stat">
                {fmtSize(fileSize)}{fileExt ? ` · ${fileExt.toUpperCase()}` : ""}
              </span>
            ) : null}
          </div>
          <div className="player-meta-actions">
            {onDownload && (
              <button className="ghost-btn" onClick={onDownload}>
                <DownloadIcon size={14} />
                <span>{t("card.download")}</span>
              </button>
            )}
            {mediaKey && (mediaKey.startsWith("https://") || mediaKey.startsWith("http://")) && (
              <button className="ghost-btn" onClick={() => void openExternalUrl(mediaKey)}>
                <GlobeIcon size={14} />
                <span>{t("player.openOrigin")}</span>
              </button>
            )}
          </div>
        </div>

        {tags && tags.length > 0 && (
          <div className="player-meta-tags">
            {tags.map((tag, i) => (
              <span key={`${tag}-${i}`} className="player-meta-tag">
                #{tag}
              </span>
            ))}
          </div>
        )}

        <div className={`player-meta-desc${descExpanded ? " expanded" : ""}`}>
          {description?.trim() ? description : t("player.noDesc")}
        </div>
        {description && description.length > 220 && (
          <button
            className="player-meta-toggle"
            onClick={() => setDescExpanded((v) => !v)}
          >
            {descExpanded ? t("player.showLess") : t("player.showMore")}
          </button>
        )}
      </section>
      {belowInfo}

      <p className="keys-hint">
        {t("player.shortcuts")}
      </p>
    </div>
  );
}
