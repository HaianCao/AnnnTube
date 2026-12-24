import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useI18n } from "../i18n";
import { detailsForStorage, isLive } from "../mediaFormat";
import {
  addHistory,
  pluginResolve,
  remoteProxyUrl,
  streamUrl,
  upsertMediaMeta,
} from "../api";
import type { UnifiedMediaItem } from "../media/adapter";
import { useEnhance } from "../hooks/useEnhance";
import { dragMiniWindow, type MiniWindow } from "../hooks/useMiniWindow";
import { MUTED_KEY, setPref, storedMuted, storedVolume } from "../prefs";
import {
  ArrowLeftIcon,
  DownloadIcon,
  MiniExpandIcon,
  MiniWindowIcon,
  PauseSolidIcon,
  PlaySolidIcon,
  VolumeIcon,
  WinCloseIcon,
} from "./Icons";
import { ShortsSeekBar } from "./ShortsSeekBar";

/** How far one press of the left or right arrow goes, in seconds. */
const SKIP_SECONDS = 5;

interface Props {
  items: UnifiedMediaItem[];
  initialIndex: number;
  onClose: () => void;
  onDownload?: (url: string, title: string) => void;
  onReachEnd?: () => void;
  /** The small window kept on top; absent where windows have no size. */
  mini?: MiniWindow;
  /** Streams already resolved for one item, so it is not resolved twice. */
  preloaded?: { key: string; src: string; audioSrc?: string };
}

export function ShortsPlayer({
  items,
  initialIndex,
  preloaded,
  onClose,
  onDownload,
  onReachEnd,
  mini,
}: Props) {
  const { t } = useI18n();
  const [index, setIndex] = useState(
    Math.min(Math.max(0, initialIndex), Math.max(0, items.length - 1)),
  );
  const safeIndex = Math.min(index, Math.max(0, items.length - 1));
  const [src, setSrc] = useState("");
  const [audioSrc, setAudioSrc] = useState<string | undefined>(undefined);
  const [loading, setLoading] = useState(true);
  const [err, setErr] = useState("");
  const [paused, setPaused] = useState(false);
  const [muted, setMuted] = useState(storedMuted);
  // The volume last chosen; there is no slider here. Silence is for `muted`.
  const [volume] = useState(() => storedVolume() || 0.5);
  // Counts the tries at a Short that failed, to look it up again.
  const [attempt, setAttempt] = useState(0);
  // Titles learned when a Short is resolved: some sources list Shorts without
  // one (the list shows a stand-in such as "lofi - Shorts").
  const [resolvedTitles, setResolvedTitles] = useState<Record<string, string>>({});

  const videoRef = useRef<HTMLVideoElement>(null);
  const audioRef = useRef<HTMLAudioElement>(null);
  const enhancer = useEnhance(videoRef, src, !loading && !err && !!src);
  const wheelLock = useRef(0);
  const isMini = !!mini?.on;
  const leaveMini = mini?.leave;
  const toggleMini = mini?.toggle;
  const touchY = useRef<number | null>(null);
  const resolvedCache = useRef<Map<string, { src: string; audioSrc?: string; ts: number }>>(
    new Map(preloaded ? [[preloaded.key, { ...preloaded, ts: Date.now() }]] : []),
  );
  const inflightCache = useRef<Map<string, Promise<{ src: string; audioSrc?: string }>>>(new Map());

  const current = items[safeIndex];
  const nextItem = items[safeIndex + 1];

  const putCache = (key: string, val: { src: string; audioSrc?: string }) => {
    const map = resolvedCache.current;
    map.delete(key);
    map.set(key, { ...val, ts: Date.now() });
    while (map.size > 30) {
      const oldest = map.keys().next().value;
      if (oldest === undefined) break;
      map.delete(oldest);
    }
  };

  const getCache = (key: string): { src: string; audioSrc?: string } | undefined => {
    const entry = resolvedCache.current.get(key);
    if (!entry) return undefined;
    // Expire cached remote stream URLs after 30 minutes
    if (Date.now() - entry.ts > 30 * 60 * 1000) {
      resolvedCache.current.delete(key);
      return undefined;
    }
    return entry;
  };

  const resolveMedia = useCallback(async (item: UnifiedMediaItem): Promise<{ src: string; audioSrc?: string }> => {
    const cached = getCache(item.key);
    if (cached) return cached;
    const inflight = inflightCache.current.get(item.key);
    if (inflight) return inflight;

    const task: Promise<{ src: string; audioSrc?: string }> = (async () => {
      if (item.sourceId === "local") {
        const url = await streamUrl(item.key);
        const res: { src: string; audioSrc?: string } = { src: url };
        putCache(item.key, res);
        return res;
      }
      const info = await pluginResolve(item.key);
      if (info.title) {
        setResolvedTitles((prev) =>
          prev[item.key] === info.title ? prev : { ...prev, [item.key]: info.title },
        );
      }
      const proxied = await remoteProxyUrl(info.stream_url, info.referer, info.user_agent, info.stream_session);
      const proxiedAudio = info.audio_url
        ? await remoteProxyUrl(info.audio_url, info.referer, info.user_agent, info.stream_session)
        : undefined;
      void upsertMediaMeta(
        // The key the history knows it by; the page link found may differ.
        item.key,
        info.plugin_id,
        info.title || item.title,
        info.thumbnail,
        info.duration,
        undefined,
        undefined,
        undefined,
        detailsForStorage(info),
        // Everything played here is a Short, even when its page link (a
        // `watch?v=` one) no longer says so.
        "short",
      ).catch(() => undefined);
      const res = { src: proxied, audioSrc: proxiedAudio };
      putCache(item.key, res);
      return res;
    })().finally(() => {
      inflightCache.current.delete(item.key);
    });

    inflightCache.current.set(item.key, task);
    return task;
  }, []);

  const go = useCallback(
    (delta: number) => {
      const next = Math.min(items.length - 1, Math.max(0, safeIndex + delta));
      setIndex(next);
      if (next >= items.length - 2) onReachEnd?.();
    },
    [items.length, safeIndex, onReachEnd],
  );

  // More Shorts loading behind makes new lists; only another Short starts over.
  const currentRef = useRef(current);
  currentRef.current = current;
  const currentKey = current?.key;
  useEffect(() => {
    const item = currentRef.current;
    if (!item) return;
    let alive = true;
    const cached = getCache(item.key);
    setErr("");
    setPaused(false);
    setSrc(cached?.src ?? "");
    setAudioSrc(cached?.audioSrc);
    setLoading(!cached);
    if (cached) {
      void addHistory(item.key, true).catch(() => undefined);
    } else {
      void resolveMedia(item)
        .then((res) => {
          if (!alive) return;
          setSrc(res.src);
          setAudioSrc(res.audioSrc);
          void addHistory(item.key, true).catch(() => undefined);
        })
        .catch((e) => {
          if (alive) setErr(String(e));
        })
        .finally(() => {
          if (alive) setLoading(false);
        });
    }
    return () => {
      alive = false;
    };
  }, [currentKey, resolveMedia, attempt]);

  /** A link that no longer plays: the next try asks for another. */
  const onBroken = () => {
    if (!src || !current) return;
    resolvedCache.current.delete(current.key);
    setErr(t(current.sourceId === "local" ? "player.fileErr" : "player.streamErr"));
  };

  const togglePlay = useCallback(() => {
    const v = videoRef.current;
    if (!v) return;
    if (v.paused) void v.play().catch(() => undefined);
    else v.pause();
  }, []);

  const skip = useCallback((by: number) => {
    const v = videoRef.current;
    if (v && Number.isFinite(v.duration)) v.currentTime = Math.min(v.duration, Math.max(0, v.currentTime + by));
  }, []);

  const toggleMute = useCallback(() => {
    setMuted(!muted);
    setPref(MUTED_KEY, muted ? "0" : "1");
  }, [muted]);

  // The next Short is looked up ahead, so swiping to it is instant.
  useEffect(() => {
    if (nextItem) void resolveMedia(nextItem).catch(() => undefined);
  }, [nextItem, resolveMedia]);

  // Opened near the end of the list: ask for more at once.
  useEffect(() => {
    if (safeIndex >= items.length - 2) onReachEnd?.();
    // Once per place and length; `onReachEnd` is new at every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [safeIndex, items.length]);

  useEffect(() => {
    for (const m of [audioRef.current, videoRef.current]) {
      if (!m) continue;
      m.muted = muted;
      m.volume = volume;
    }
  }, [muted, volume, audioSrc, src, loading, err]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
      // Ctrl+K and the like belong to the window, not the player.
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      // Space and Enter on a focused button press that button.
      if (
        (e.code === "Space" || e.key === "Enter") &&
        e.target instanceof HTMLElement &&
        e.target.closest("button, [role='button']")
      ) {
        return;
      }
      if (e.key === "ArrowDown" || e.key === "j") {
        e.preventDefault();
        go(1);
      } else if (e.key === "ArrowUp" || e.key === "k") {
        e.preventDefault();
        go(-1);
      } else if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
        e.preventDefault();
        skip(e.key === "ArrowRight" ? SKIP_SECONDS : -SKIP_SECONDS);
      } else if (e.key === "Escape") {
        if (isMini) void leaveMini?.();
        else onClose();
      } else if (e.key.toLowerCase() === "i") {
        toggleMini?.(videoRef.current);
      } else if (e.code === "Space") {
        e.preventDefault();
        togglePlay();
      } else if (e.key.toLowerCase() === "m") {
        toggleMute();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [go, onClose, togglePlay, skip, toggleMute, isMini, leaveMini, toggleMini]);

  const handleWheel = (e: React.WheelEvent) => {
    const now = Date.now();
    if (now - wheelLock.current < 320) return;
    if (Math.abs(e.deltaY) < 20) return;
    wheelLock.current = now;
    go(e.deltaY > 0 ? 1 : -1);
  };

  if (!current) return null;

  return (
    <div
      className={`shorts-viewer${isMini ? " mini" : ""}`}
      onMouseDown={isMini ? dragMiniWindow : undefined}
      onDoubleClick={(e) => {
        if (!(e.target as HTMLElement).closest("button, input")) void leaveMini?.();
      }}
      onWheel={handleWheel}
      onTouchStart={(e) => {
        touchY.current = e.touches[0]?.clientY ?? null;
      }}
      onTouchEnd={(e) => {
        if (touchY.current == null) return;
        const endY = e.changedTouches[0]?.clientY ?? touchY.current;
        const dy = touchY.current - endY;
        touchY.current = null;
        if (Math.abs(dy) > 45) go(dy > 0 ? 1 : -1);
      }}
    >
      <div className="shorts-topbar">
        <button className="ghost-btn" onClick={onClose}>
          <ArrowLeftIcon size={16} />
          <span>{t("player.back")}</span>
        </button>
        {isMini && (
          <div className="player-win-actions">
            <button className="player-win-btn" onClick={() => void leaveMini?.()} title={t("player.exitMini")}>
              <MiniExpandIcon size={14} />
            </button>
            <button
              className="player-win-btn close"
              onClick={() => void getCurrentWindow().close()}
              title={t("win.close")}
            >
              <WinCloseIcon size={13} />
            </button>
          </div>
        )}
      </div>

      <div className="shorts-stage">
        <div className="shorts-frame">
          {audioSrc && (
            <audio ref={audioRef} src={audioSrc} loop muted={muted} preload="auto" style={{ display: "none" }} />
          )}
          {loading ? (
            <div className="shorts-status">{t("shorts.loading")}</div>
          ) : err ? (
            <div className="shorts-status error">
              <span>{err}</span>
              <button className="btn" onClick={() => setAttempt((n) => n + 1)}>
                {t("player.reloadStream")}
              </button>
            </div>
          ) : (
            <video
              ref={videoRef}
              src={src}
              autoPlay
              loop
              playsInline
              muted={muted}
              crossOrigin="anonymous"
              style={enhancer.videoStyle}
              onClick={togglePlay}
              onError={onBroken}
              onLoadedMetadata={(e) => mini?.fit(e.currentTarget)}
              onPlay={() => {
                setPaused(false);
                const a = audioRef.current;
                const v = videoRef.current;
                if (a && audioSrc && v) {
                  a.currentTime = v.currentTime;
                  void a.play().catch(() => undefined);
                }
              }}
              onPause={() => {
                setPaused(true);
                audioRef.current?.pause();
              }}
              onSeeked={() => {
                if (audioRef.current && videoRef.current) {
                  audioRef.current.currentTime = videoRef.current.currentTime;
                }
              }}
              onWaiting={() => {
                audioRef.current?.pause();
              }}
              onPlaying={() => {
                const a = audioRef.current;
                const v = videoRef.current;
                if (a && audioSrc && v && !v.paused) {
                  if (Math.abs(a.currentTime - v.currentTime) > 0.25) {
                    a.currentTime = v.currentTime;
                  }
                  void a.play().catch(() => undefined);
                }
              }}
              onTimeUpdate={() => {
                const a = audioRef.current;
                const v = videoRef.current;
                if (a && audioSrc && v) {
                  if (Math.abs(a.currentTime - v.currentTime) > 0.25) {
                    a.currentTime = v.currentTime;
                  }
                  if (!v.paused && a.paused) {
                    void a.play().catch(() => undefined);
                  }
                }
              }}
            />
          )}

          {enhancer.layer}

          {paused && !loading && !err && (
            <div className="shorts-paused-badge">
              <PlaySolidIcon size={28} />
            </div>
          )}

          <div className="shorts-overlay-info">
            <div className="shorts-source-pill">{current.sourceName}</div>
            <div className="shorts-title">{resolvedTitles[current.key] ?? current.title}</div>
            {!loading && !err && src && <ShortsSeekBar key={src} videoRef={videoRef} />}
          </div>
        </div>

        <div className="shorts-nav-col" data-tour="shorts-buttons">
          <button
            className="shorts-nav-btn"
            disabled={safeIndex <= 0}
            onClick={() => go(-1)}
            title={t("shorts.prev")}
          >
            ▲
          </button>
          <button
            className="shorts-nav-btn"
            onClick={togglePlay}
            title={paused ? t("shorts.play") : t("shorts.pause")}
          >
            {paused ? <PlaySolidIcon size={16} /> : <PauseSolidIcon size={16} />}
          </button>
          <button
            className="shorts-nav-btn"
            onClick={toggleMute}
            title={muted ? t("shorts.unmute") : t("shorts.mute")}
          >
            <VolumeIcon size={16} muted={muted} />
          </button>
          {mini && (
            <button
              className="shorts-nav-btn mini-toggle"
              onClick={() => mini.toggle(videoRef.current)}
              title={t("player.mini")}
            >
              <MiniWindowIcon size={16} />
            </button>
          )}
          {current.canDownload && onDownload && !isLive(current.details) && (
            <button
              className="shorts-nav-btn"
              onClick={() => onDownload(current.key, resolvedTitles[current.key] ?? current.title)}
              title={t("shorts.save")}
            >
              <DownloadIcon size={16} />
            </button>
          )}
          <button
            className="shorts-nav-btn"
            disabled={safeIndex >= items.length - 1}
            onClick={() => go(1)}
            title={t("shorts.next")}
          >
            ▼
          </button>
        </div>
      </div>
    </div>
  );
}
