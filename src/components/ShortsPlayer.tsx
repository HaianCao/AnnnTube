import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useI18n } from "../i18n";
import { isLive } from "../mediaFormat";
import { pluginResolve, streamUrl } from "../api";
import type { UnifiedMediaItem } from "../media/adapter";
import { rememberOnline, streamsOf, type Streams } from "../media/online";
import { dragMiniWindow, type MiniWindow } from "../hooks/useMiniWindow";
import { MUTED_KEY, setPref, storedMuted, storedVolume } from "../prefs";
import { fadeOf, onSleep, useSleepTimer } from "../sleepTimer";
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
import { ShortSlide, type ShortStreams } from "./ShortSlide";
import { SleepBanner } from "./SleepTimer";

/** How far one press of the left or right arrow goes, in seconds. */
const SKIP_SECONDS = 5;
/** How long one Short takes to slide in after another; the same in styles.css. */
const SLIDE_MS = 380;
/** The most Shorts kept in the column while it moves past several. */
const MAX_PASSED = 3;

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

/** The column after its list changed. What the user moves through keeps its
 *  place: a Short saved meanwhile goes to the top of the list, and would push
 *  another one under their eyes. Only what comes after it all is added. */
export function follow(column: UnifiedMediaItem[], list: UnifiedMediaItem[]): UnifiedMediaItem[] {
  const fresh = new Map(list.map((i) => [i.key, i]));
  const known = new Set(column.map((i) => i.key));
  const last = list.reduce((found, i, at) => (known.has(i.key) ? at : found), -1);
  const behind = list.slice(last + 1);
  return [...column.map((i) => fresh.get(i.key) ?? i), ...behind];
}

export function ShortsPlayer({
  items: list,
  initialIndex,
  preloaded,
  onClose,
  onDownload,
  onReachEnd,
  mini,
}: Props) {
  const { t } = useI18n();
  const column = useRef<UnifiedMediaItem[]>([]);
  const items = useMemo(() => (column.current = follow(column.current, list)), [list]);
  const [index, setIndex] = useState(
    Math.min(Math.max(0, initialIndex), Math.max(0, items.length - 1)),
  );
  const safeIndex = Math.min(index, Math.max(0, items.length - 1));
  // Where the column last came to rest: what it moves away from stays in it
  // until it is there.
  const [restedAt, setRestedAt] = useState(safeIndex);
  const [paused, setPaused] = useState(false);
  const [muted, setMuted] = useState(storedMuted);
  // The volume last chosen; there is no slider here. Silence is for `muted`.
  const [volume] = useState(() => storedVolume() || 0.5);
  const sleep = useSleepTimer();
  useEffect(() => onSleep(() => videoRef.current?.pause()), []);
  // Titles learned when a Short is resolved: some sources list Shorts without
  // one (the list shows a stand-in such as "lofi - Shorts").
  const [resolvedTitles, setResolvedTitles] = useState<Record<string, string>>({});

  const videoRef = useRef<HTMLVideoElement>(null);
  const wheelLock = useRef(0);
  const isMini = !!mini?.on;
  const leaveMini = mini?.leave;
  const toggleMini = mini?.toggle;
  const touchY = useRef<number | null>(null);
  const resolvedCache = useRef<Map<string, Streams & { ts: number }>>(
    new Map(preloaded ? [[preloaded.key, { ...preloaded, ts: Date.now() }]] : []),
  );
  const inflightCache = useRef<Map<string, Promise<Streams>>>(new Map());

  const current = items[safeIndex];

  const streams = useMemo<ShortStreams>(() => {
    const kept = resolvedCache.current;
    const inflight = inflightCache.current;
    const keep = (key: string, val: Streams) => {
      kept.delete(key);
      kept.set(key, { ...val, ts: Date.now() });
      while (kept.size > 30) {
        const oldest = kept.keys().next().value;
        if (oldest === undefined) break;
        kept.delete(oldest);
      }
    };
    const peek = (key: string) => {
      const entry = kept.get(key);
      if (!entry) return undefined;
      // Expire cached remote stream URLs after 30 minutes
      if (Date.now() - entry.ts > 30 * 60 * 1000) {
        kept.delete(key);
        return undefined;
      }
      return entry;
    };
    const lookUp = async (item: UnifiedMediaItem): Promise<Streams> => {
      if (item.sourceId === "local") return { src: await streamUrl(item.key) };
      const info = await pluginResolve(item.key);
      if (info.title) {
        setResolvedTitles((prev) =>
          prev[item.key] === info.title ? prev : { ...prev, [item.key]: info.title },
        );
      }
      const found = await streamsOf(info);
      // Under the key the history knows it by; the page link found may differ.
      // Everything played here is a Short, even when its page link (a
      // `watch?v=` one) no longer says so.
      rememberOnline(info, item.key, info.title || item.title, "short");
      return found;
    };
    const find = (item: UnifiedMediaItem): Promise<Streams> => {
      const known = peek(item.key);
      if (known) return Promise.resolve(known);
      let task = inflight.get(item.key);
      if (!task) {
        task = lookUp(item)
          .then((found) => {
            keep(item.key, found);
            return peek(item.key) ?? found;
          })
          .finally(() => inflight.delete(item.key));
        inflight.set(item.key, task);
      }
      return task;
    };
    return { peek, find, forget: (key) => void kept.delete(key) };
  }, []);

  const go = useCallback(
    (delta: number) => {
      const next = Math.min(items.length - 1, Math.max(0, safeIndex + delta));
      setIndex(next);
      if (next >= items.length - 2) onReachEnd?.();
    },
    [items.length, safeIndex, onReachEnd],
  );

  useEffect(() => {
    const id = window.setTimeout(() => setRestedAt(safeIndex), SLIDE_MS);
    return () => window.clearTimeout(id);
  }, [safeIndex]);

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

  // Opened near the end of the list: ask for more at once.
  useEffect(() => {
    if (safeIndex >= items.length - 2) onReachEnd?.();
    // Once per place and length; `onReachEnd` is new at every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [safeIndex, items.length]);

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
    if (now - wheelLock.current < SLIDE_MS) return;
    if (Math.abs(e.deltaY) < 20) return;
    wheelLock.current = now;
    go(e.deltaY > 0 ? 1 : -1);
  };

  if (!current) return null;

  // The one watched, the next, which loads ahead, and those the column is
  // still moving past.
  const first = Math.max(Math.min(restedAt, safeIndex), safeIndex - MAX_PASSED);
  const last = Math.min(Math.max(restedAt, safeIndex + 1), safeIndex + MAX_PASSED, items.length - 1);
  const titleOf = (item: UnifiedMediaItem) => resolvedTitles[item.key] ?? item.title;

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
          <div className="shorts-track" style={{ transform: `translateY(${-safeIndex * 100}%)` }}>
            {items.slice(first, last + 1).map((item, i) => (
              <ShortSlide
                key={`${first + i} ${item.key}`}
                item={item}
                title={titleOf(item)}
                at={first + i}
                active={first + i === safeIndex}
                settled={restedAt === safeIndex}
                near={Math.abs(first + i - safeIndex) <= 1}
                streams={streams}
                muted={muted}
                volume={volume * fadeOf(sleep)}
                playing={videoRef}
                paused={paused}
                onPaused={setPaused}
                onSize={mini?.fit}
              />
            ))}
          </div>
          <div className="player-banners"><SleepBanner /></div>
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
              onClick={() => onDownload(current.key, titleOf(current))}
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
