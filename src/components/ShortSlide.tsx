import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { useI18n } from "../i18n";
import { addHistory } from "../api";
import { useEnhance } from "../hooks/useEnhance";
import { useImageUrl } from "../hooks/useImageUrl";
import { isOnline, type UnifiedMediaItem } from "../media/adapter";
import type { Streams } from "../media/online";
import { cardThumbnail } from "../mediaFormat";
import { isAsleep, wake } from "../sleepTimer";
import { ChannelLink } from "./ChannelLink";
import { PlaySolidIcon } from "./Icons";
import { ShortsSeekBar } from "./ShortsSeekBar";

/** The streams of Shorts, kept for a while. */
export interface ShortStreams {
  /** Those known already. */
  peek: (key: string) => Streams | undefined;
  find: (item: UnifiedMediaItem) => Promise<Streams>;
  forget: (key: string) => void;
}

interface Props {
  item: UnifiedMediaItem;
  title: string;
  /** Its place in the column, from the top. */
  at: number;
  /** The one the user watches; the others wait beside it, paused. */
  active: boolean;
  /** The column no longer moves. */
  settled: boolean;
  /** Whether it is worth loading: next to the one watched. */
  near: boolean;
  streams: ShortStreams;
  muted: boolean;
  volume: number;
  /** The video watched now, for the buttons and keys of the player. */
  playing: RefObject<HTMLVideoElement | null>;
  paused: boolean;
  onPaused: (paused: boolean) => void;
  onSize?: (video: HTMLVideoElement) => void;
}

/** One Short of the column the user moves through. */
export function ShortSlide({
  item,
  title,
  at,
  active,
  settled,
  near,
  streams,
  muted,
  volume,
  playing,
  paused,
  onPaused,
  onSize,
}: Props) {
  const { t } = useI18n();
  const [media, setMedia] = useState<Streams | undefined>(() => streams.peek(item.key));
  const [err, setErr] = useState("");
  // Counts the tries at a Short that failed, to look it up again.
  const [attempt, setAttempt] = useState(0);
  const videoRef = useRef<HTMLVideoElement>(null);
  const audioRef = useRef<HTMLAudioElement>(null);
  const picture = cardThumbnail(useImageUrl(item.thumbnail), true);
  const src = media?.src ?? "";
  const shown = !!src && !err;
  // Not while the column moves: starting it takes the graphics card a moment.
  const enhancer = useEnhance(videoRef, src, active && settled && shown);

  // The list may give the same Short as a new object.
  const itemRef = useRef(item);
  itemRef.current = item;
  const { key } = item;

  useEffect(() => {
    if (!near) return;
    let alive = true;
    setErr("");
    setMedia(streams.peek(key));
    streams
      .find(itemRef.current)
      .then((found) => {
        if (alive) setMedia(found);
      })
      .catch((e) => {
        if (alive) setErr(String(e));
      });
    return () => {
      alive = false;
    };
  }, [key, near, streams, attempt]);

  // Its turn has come. A link that broke or grew old while it waited is asked
  // for again.
  const waited = useRef(!!media || !!err);
  waited.current = !!media || !!err;
  useEffect(() => {
    if (active && waited.current && !streams.peek(key)) setAttempt((n) => n + 1);
  }, [active, key, streams]);

  // Set here and not in the markup, to let go of the connection and the
  // decoder as soon as the slide goes, not when the browser cleans up.
  useLayoutEffect(() => {
    const v = videoRef.current;
    if (!v || !shown) return;
    v.src = src;
    return () => {
      v.removeAttribute("src");
      v.load();
    };
  }, [src, shown]);

  useLayoutEffect(() => {
    if (!active) return;
    const v = videoRef.current;
    playing.current = v;
    onPaused(isAsleep());
    if (!v || !shown) return;
    if (v.currentTime > 0) v.currentTime = 0;
    if (v.readyState >= 1) onSize?.(v);
    if (!isAsleep()) void v.play().catch(() => undefined);
    void addHistory(key, true).catch(() => undefined);
    return () => {
      v.pause();
      // Gone with the slide, or left for another one.
      if (playing.current === v) playing.current = null;
    };
    // `onSize` only follows the window, which takes the size by itself.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active, src, shown, key, playing, onPaused]);

  useEffect(() => {
    for (const m of [audioRef.current, videoRef.current]) {
      if (!m) continue;
      m.muted = muted;
      m.volume = volume;
    }
  }, [muted, volume, active, src, shown]);

  /** Moves the separate audio to the video's time. Never one still seeking: a
   *  seek on top of another starts its load again, and it may never play. */
  const matchAudio = () => {
    const a = audioRef.current;
    const v = videoRef.current;
    if (!a || !v || a.seeking) return;
    if (Math.abs(a.currentTime - v.currentTime) > 0.25) a.currentTime = v.currentTime;
  };

  /** Plays it along with the video. */
  const playAudio = () => {
    const a = audioRef.current;
    if (a?.paused && !videoRef.current?.paused) void a.play().catch(() => undefined);
  };

  return (
    <div className="shorts-slide" style={{ top: `${at * 100}%` }} aria-hidden={!active} inert={!active}>
      {picture && <img className="shorts-poster" src={picture} alt="" referrerPolicy="no-referrer" />}
      {active && shown && media?.audioSrc && (
        <audio ref={audioRef} src={media.audioSrc} loop muted={muted} preload="auto" style={{ display: "none" }} />
      )}
      {err ? (
        <div className="shorts-status error">
          <span>{err}</span>
          <button className="btn" onClick={() => setAttempt((n) => n + 1)}>
            {t("player.reloadStream")}
          </button>
        </div>
      ) : src ? (
        <video
          ref={videoRef}
          // Of the one that waits, only its length and first picture.
          preload={active ? "auto" : "metadata"}
          loop
          playsInline
          muted={muted}
          crossOrigin="anonymous"
          style={enhancer.videoStyle}
          onClick={(e) => {
            const v = e.currentTarget;
            if (v.paused) void v.play().catch(() => undefined);
            else v.pause();
          }}
          onError={() => {
            // A link that no longer plays: the next try asks for another.
            streams.forget(key);
            setErr(t(item.sourceId === "local" ? "player.fileErr" : "player.streamErr"));
          }}
          onLoadedMetadata={(e) => {
            if (active) onSize?.(e.currentTarget);
          }}
          onPlay={() => {
            wake();
            if (active) onPaused(false);
            matchAudio();
            playAudio();
          }}
          onPause={() => {
            if (active) onPaused(true);
            audioRef.current?.pause();
          }}
          onSeeked={matchAudio}
          onWaiting={() => audioRef.current?.pause()}
          onPlaying={() => {
            matchAudio();
            playAudio();
          }}
          onTimeUpdate={() => {
            // One still loading has not caught up yet: moving it again would
            // start its load over.
            if ((audioRef.current?.readyState ?? 0) >= 3) matchAudio();
            playAudio();
          }}
        />
      ) : (
        <div className="shorts-status">{t("shorts.loading")}</div>
      )}

      {enhancer.layer}

      {active && paused && shown && (
        <div className="shorts-paused-badge">
          <PlaySolidIcon size={28} />
        </div>
      )}

      <div className="shorts-overlay-info">
        <div className="shorts-by">
          <span className="shorts-source-pill">{item.sourceName}</span>
          {isOnline(item) && item.subtitle !== item.sourceName && (
            <ChannelLink sourceId={item.sourceId} name={item.subtitle} url={item.details?.channel_url} className="shorts-channel" />
          )}
        </div>
        <div className="shorts-title">{title}</div>
        {active && shown && <ShortsSeekBar key={src} videoRef={videoRef} />}
      </div>
    </div>
  );
}
