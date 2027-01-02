import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { pressable } from "../a11y";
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
  streamUrl,
  subtitleUrl,
} from "../api";
import { ENHANCE_MODES, type EnhanceMode } from "../enhance";
import { isPlaylist, useLiveSound } from "../hooks/useLiveSound";
import { useEnhance } from "../hooks/useEnhance";
import { useImageUrl } from "../hooks/useImageUrl";
import { MUTED_KEY, onPref, parseVolume, setPref, storedMuted, storedVolume, VOLUME_KEY } from "../prefs";
import { dragMiniWindow, type MiniWindow } from "../hooks/useMiniWindow";
import type { MediaDetails, PluginInfo, RemoteSubtitle } from "../types";
import { isWebLink } from "../paths";
import { fmtCount, fmtDate, fmtUploadDate, isLive, qualityLabel } from "../mediaFormat";
import { chooseSubtitleStyle, subtitleCss, useSubtitleStyles } from "../subtitleStyle";
import { agreeToCaptions, captionChoice, readCaptionChoice, useCaptionServices, useMadeCaptions } from "../captions";
import { nextLine, type ShownLine } from "../shownLine";
import { fadeOf, isAsleep, leaveVideo, onSleep, sleepAtEnd, useSleepTimer, wake } from "../sleepTimer";
import { decodeSubtitle, parseVttCues, srtToVttBlobUrl, type SubtitleCue } from "../subtitles";
import { ChannelLink } from "./ChannelLink";
import { VerifiedMark } from "./MediaBadges";
import { SleepBanner, SleepChoices, SleepState } from "./SleepTimer";
import {
  ArrowLeftIcon,
  BellIcon,
  BookmarkIcon,
  CheckIcon,
  DownloadIcon,
  FastForwardIcon,
  FastRewindIcon,
  Forward10Icon,
  FullscreenIcon,
  GlobeIcon,
  MiniExpandIcon,
  MiniWindowIcon,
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
  /** Goes on to the next by itself when this one cannot be played. */
  passesOver?: boolean;
  /** Asks for a fresh stream link; false when there is none. */
  onReloadStream?: () => Promise<boolean>;
  /** The source it is from, for the link to its channel. */
  sourceId?: string;
  /** Whether its channel is followed, when the app can follow it. */
  follow?: { on: boolean; toggle: () => void };
  /** Whether it is in one of the user's lists, and choosing which. */
  save?: { on: boolean; open: () => void };
  /** The small window kept on top; absent where windows have no size. */
  mini?: MiniWindow;
  /** Shown under the details, e.g. related videos. */
  belowInfo?: ReactNode;
  /** Small, in the corner of the window, over the app's pages. */
  docked?: boolean;
  /** Back from the corner to its page. */
  onExpand?: () => void;
  /** Leaves its page; what plays may go on in the corner. */
  onBack: () => void;
  onClose: () => void;
}

type OsdIcon = "play" | "pause" | "rewind" | "forward" | "vol" | "mute" | "rate";
interface OsdState {
  icon: OsdIcon;
  text: string;
}

/** A time for the controls, where the start reads "0:00". */
const clock = (sec: number) => fmtDuration(sec) || "0:00";

/** The loudness of a video while a voice reads its translation over it. */
const UNDER_VOICE = 0.2;

/** Seconds a live stream is played later for its captions. */
const LATER = 10;

/** How long `m` is; 0 while unknown and for a live stream, which has no end. */
const lengthOf = (m: HTMLMediaElement) => (Number.isFinite(m.duration) ? m.duration : 0);

/** The keys that move a focused slider, which are then not the player's. */
const SLIDER_KEYS = /^(Arrow(Left|Right|Up|Down)|Home|End|Page(Up|Down))$/;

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
  audioSrc: audioLink,
  subtitles,
  subtitlePath,
  thumbnail,
  title,
  onDownload,
  onNext,
  nextTitle,
  passesOver = false,
  onReloadStream,
  sourceId = "local",
  follow,
  save,
  mini,
  belowInfo,
  docked = false,
  onExpand,
  onBack,
  onClose,
}: Props) {
  const { t, lang } = useI18n();
  const caps = useCapabilities();
  const [descExpanded, setDescExpanded] = useState(false);
  const descRef = useRef<HTMLDivElement>(null);
  // Whether the description has more lines than are shown folded.
  const [descClipped, setDescClipped] = useState(false);
  const [windowMode, setWindowMode] = useState(false);
  const isMini = !!mini?.on;
  // The window kept on top shows nothing but the player.
  const inCorner = docked && !isMini;
  useLayoutEffect(() => {
    const el = descRef.current;
    // Nothing to measure in the corner, where it is not shown.
    if (el && !descExpanded && !inCorner) setDescClipped(el.scrollHeight > el.clientHeight + 1);
  }, [description, descExpanded, inCorner]);
  const leaveMini = mini?.leave;
  const toggleMini = mini?.toggle;
  const [topBarVisible, setTopBarVisible] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<"main" | "speed" | "enhance" | "cc" | "ccStyle" | "sleep">("main");
  const subStyles = useSubtitleStyles();
  const styleOpen = settingsOpen && settingsTab === "ccStyle";
  const [mediaErr, setMediaErr] = useState(false);
  // Which video this is: its link changes when the stream is asked for again.
  const storageKey = mediaKey ?? path;
  useEffect(() => setMediaErr(false), [path]);
  useEffect(() => {
    setDescExpanded(false);
    setSettingsOpen(false);
    setSettingsTab("main");
  }, [storageKey]);
  const enhanceLabels: Record<EnhanceMode, string> = {
    auto: t("player.enhanceAuto"),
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
  // Until then it is paused for the captions of a live stream instead.
  const heldBackUntil = useRef(0);
  const stopHolding = useCallback(() => {
    holdingForAudio.current = false;
    heldBackUntil.current = 0;
    if (holdTimer.current != null) window.clearTimeout(holdTimer.current);
    holdTimer.current = null;
  }, []);
  // The seek bar being dragged; the player may close meanwhile.
  const seekDrag = useRef<AbortController | null>(null);
  useEffect(() => () => seekDrag.current?.abort(), []);
  const holdBack = useRef<(secs: number) => void>(() => undefined);
  // When the stream was last reloaded on its own after breaking off.
  const autoReloadAt = useRef(0);
  const subInputRef = useRef<HTMLInputElement>(null);
  const previewVideoRef = useRef<HTMLVideoElement>(null);
  const previewCanvasRef = useRef<HTMLCanvasElement>(null);
  const previewSeekTimer = useRef<number | null>(null);
  const lastPreviewSec = useRef<number>(-1);
  const wrapRef = useRef<HTMLDivElement>(null);
  const barRef = useRef<HTMLDivElement>(null);
  const seekPreviewRef = useRef<HTMLDivElement>(null);
  const saveTimer = useRef<number | null>(null);
  // Which video `src` is, kept apart from `storageKey`: when the player moves
  // on to another video the old one plays until the new link is ready, and its
  // position must not be saved as the new one's.
  const playingKey = useRef("");
  // The last place seen, saved when the player moves on or closes.
  const lastPlace = useRef<{ key: string; time: number; dur: number } | null>(null);
  // The video last added to the history, so reloading its stream adds nothing.
  const watchedKey = useRef("");
  const osdTimer = useRef<number | null>(null);
  const topBarTimer = useRef<number | null>(null);
  const topBarHovered = useRef(false);
  const [src, setSrc] = useState<string>("");
  const [playing, setPlaying] = useState(false);
  const [muted, setMuted] = useState(storedMuted);
  const [volume, setVolume] = useState(storedVolume);
  const [rate, setRate] = useState(1);
  const [cur, setCur] = useState(0);
  const [dur, setDur] = useState(0);
  const [showResume, setShowResume] = useState<number>(0);
  const [controlsVisible, setControlsVisible] = useState(false);
  const [hoverSeek, setHoverSeek] = useState<{ time: number; x: number; width: number } | null>(null);
  const [previewActive, setPreviewActive] = useState(false);
  const [hasPreviewFrame, setHasPreviewFrame] = useState(false);
  const [osd, setOsd] = useState<OsdState | null>(null);
  const [localSubs, setLocalSubs] = useState<RemoteSubtitle[]>([]);
  const localSubsRef = useRef<RemoteSubtitle[]>([]);
  localSubsRef.current = localSubs;
  const [activeSub, setActiveSub] = useState<string>("off");
  const [subCues, setSubCues] = useState<SubtitleCue[]>([]);
  const [nextCountdown, setNextCountdown] = useState<number | null>(null);
  const [isAudioOnly, setIsAudioOnly] = useState(false);
  const [audioOnlyMode, setAudioOnlyMode] = useState(false);
  const pendingSeekRef = useRef<{ time: number; play: boolean } | null>(null);
  const coverUrl = useImageUrl(thumbnail);

  const effectiveAudioOnly = isAudioOnly || audioOnlyMode;
  const enhancer = useEnhance(videoRef, src, !effectiveAudioOnly && !inCorner);
  /** The mode by name, and for "auto" the level it uses now. */
  const enhanceName =
    enhancer.mode === "auto"
      ? t("player.enhanceAutoNow", { level: enhanceLabels[enhancer.level] })
      : enhanceLabels[enhancer.mode];
  // A live stream with captions made for it plays a little later than it could:
  // they take a few seconds. It stays so when they are turned off.
  const [laterKey, setLaterKey] = useState("");
  const playedLater = (url: string) => (laterKey === storageKey && isPlaylist(url) ? `${url}&b=${LATER}` : url);
  const audioSrc = audioLink && playedLater(audioLink);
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
    setActiveSub("off");
    setLocalSubs((prev) => {
      for (const s of prev) {
        if (s.url.startsWith("blob:")) URL.revokeObjectURL(s.url);
      }
      return [];
    });
    if (!subtitlePath) return;
    let alive = true;
    void subtitleUrl(subtitlePath)
      .then((u) => {
        if (!alive) return;
        const label = subtitlePath.split(/[/\\]/).pop() ?? t("player.savedSubtitle");
        setLocalSubs([{ lang: "saved", label, url: u }]);
        setActiveSub(u);
      })
      .catch(() => undefined);
    return () => {
      alive = false;
    };
    // `t` only names a file without a name; a new language must not reset the player.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [storageKey, subtitlePath]);

  // A fresh stream link brings fresh subtitle links: keep the one chosen.
  const shownSubs = useRef({ key: storageKey, subs: subtitles });
  useEffect(() => {
    const before = shownSubs.current;
    shownSubs.current = { key: storageKey, subs: subtitles };
    if (before.key !== storageKey) return;
    setActiveSub((url) => {
      const chosen = before.subs?.find((s) => s.url === url);
      if (!chosen) return url;
      return subtitles?.find((s) => s.lang === chosen.lang && s.label === chosen.label)?.url ?? "off";
    });
  }, [subtitles, storageKey]);

  useEffect(() => {
    if (activeSub === "off" || readCaptionChoice(activeSub)) {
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

  // `onNext` is new at every render, which must not start the second again.
  const onNextRef = useRef(onNext);
  onNextRef.current = onNext;
  useEffect(() => {
    if (nextCountdown == null) return;
    if (nextCountdown <= 0) {
      setNextCountdown(null);
      onNextRef.current?.();
      return;
    }
    const timer = window.setTimeout(() => setNextCountdown((n) => (n != null ? n - 1 : null)), 1000);
    return () => window.clearTimeout(timer);
  }, [nextCountdown]);

  const flashOsd = useCallback((icon: OsdIcon, text: string) => {
    setOsd({ icon, text });
    if (osdTimer.current != null) window.clearTimeout(osdTimer.current);
    osdTimer.current = window.setTimeout(() => setOsd(null), 750);
  }, []);

  const isRemote = isWebLink(path);
  const live = isRemote && isLive(details);
  const liveSound = useLiveSound(videoRef, playedLater(src), live && !audioSrc);
  // Captions made from the sound, and a voice reading the translation.
  const captionServices = useCaptionServices();
  const sleep = useSleepTimer();
  const madeChoice = readCaptionChoice(activeSub);
  const [voiceBy, setVoiceBy] = useState<string | null>(null);
  const madeService = captionServices.find((s) => s.id === (voiceBy ?? madeChoice?.service));
  const speaking = voiceBy !== null && madeService !== undefined;
  if (live && madeService && laterKey !== storageKey) setLaterKey(storageKey);
  const [captionError, setCaptionError] = useState("");
  const made = useMadeCaptions({
    service: madeService?.id ?? null,
    // While the next video loads, the old one still plays.
    input: playingKey.current !== storageKey ? "" : audioLink || src,
    uri: storageKey,
    lang,
    live,
    voice: speaking,
    volume: muted ? 0 : volume * fadeOf(sleep),
    media: getActiveMedia,
    lengthOf,
    // Paused, an HLS stream would go on from its newest place.
    onHold: (secs) => {
      if (!isPlaylist(audioLink || src)) holdBack.current(secs);
    },
    onFail: (error) => {
      setCaptionError(error);
      setVoiceBy(null);
      if (madeChoice) setActiveSub("off");
    },
  });
  /** How loud the video is next to the voice over it, and falling asleep. */
  const under = (made.speaking ? UNDER_VOICE : 1) * fadeOf(sleep);
  const underRef = useRef(under);
  underRef.current = under;
  const captionsStarting = made.startingAt !== null && cur >= made.startingAt - 1;
  const shownCues = madeChoice ? made[madeChoice.track] : subCues;
  const lineRef = useRef<ShownLine | null>(null);
  lineRef.current = madeChoice ? nextLine(lineRef.current, shownCues, cur) : null;
  const madeLine = lineRef.current;
  useEffect(() => {
    setCaptionError("");
    setVoiceBy(null);
    // The next one is not held back for the last one's captions.
    if (heldBackUntil.current > 0) stopHolding();
  }, [storageKey, stopHolding]);
  const chooseCaptions = async (service: PluginInfo, choose: () => void) => {
    setSettingsOpen(false);
    setCaptionError("");
    if (await agreeToCaptions(service)) choose();
  };
  const captionLabel = (service: PluginInfo, track: "text" | "source") =>
    t(track === "text" ? "captions.translated" : "captions.spoken", { name: service.name });
  const uploadedText = fmtUploadDate(uploadDate, lang);
  const quality = qualityLabel(details?.width, details?.height);

  useEffect(() => {
    const a = audioRef.current;
    if (!a) return;
    a.volume = volume * underRef.current;
    a.muted = muted;
    a.playbackRate = rate;
  }, [volume, muted, rate, audioSrc]);
  useEffect(() => {
    for (const m of [videoRef.current, audioRef.current]) if (m) m.volume = volume * under;
    // The volume itself is set where it changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [under]);

  const persist = useCallback(() => {
    const m = getActiveMedia();
    if (!m || !lengthOf(m) || !playingKey.current) return;
    void saveProgress(playingKey.current, m.currentTime, m.duration).catch(() => undefined);
  }, [getActiveMedia]);

  /** Notes the place reached and saves it every few seconds. */
  const notePlace = (m: HTMLMediaElement) => {
    if (lengthOf(m) && playingKey.current) {
      lastPlace.current = { key: playingKey.current, time: m.currentTime, dur: m.duration };
    }
    if (saveTimer.current != null) return;
    saveTimer.current = window.setTimeout(() => {
      saveTimer.current = null;
      persist();
    }, 5000);
  };

  useEffect(
    () => () => {
      if (saveTimer.current != null) window.clearTimeout(saveTimer.current);
      saveTimer.current = null;
      const place = lastPlace.current;
      lastPlace.current = null;
      if (place) void saveProgress(place.key, place.time, place.dur).catch(() => undefined);
    },
    [storageKey],
  );

  // Also a video held for its sound, which would go on by itself.
  useEffect(
    () =>
      onSleep(() => {
        stopHolding();
        setNextCountdown(null);
        setPlaying(false);
        videoRef.current?.pause();
        audioRef.current?.pause();
        persist();
      }),
    [stopHolding, persist],
  );
  useEffect(() => leaveVideo, [storageKey]);

  const togglePlay = useCallback(() => {
    const m = getActiveMedia();
    if (!m) return;
    if (holdingForAudio.current) {
      // Paused by us for the audio; the user wants it paused for real.
      stopHolding();
      setPlaying(false);
      persist();
      flashOsd("pause", t("shorts.pause"));
      return;
    }
    if (m.paused) {
      void m.play().catch(() => undefined);
      flashOsd("play", t("shorts.play"));
    } else {
      m.pause();
      persist();
      flashOsd("pause", t("shorts.pause"));
    }
  }, [getActiveMedia, persist, flashOsd, stopHolding, t]);

  /** Moves `sec` seconds on or, below zero, back. */
  const skip = useCallback(
    (sec: number) => {
      const m = getActiveMedia();
      if (!m) return;
      m.currentTime = Math.max(0, Math.min(m.duration || 0, m.currentTime + sec));
      flashOsd(sec < 0 ? "rewind" : "forward", sec < 0 ? `−${-sec}s` : `+${sec}s`);
    },
    [getActiveMedia, flashOsd],
  );

  const changeVolume = useCallback(
    (next: number) => {
      setVolume(next);
      setMuted(next === 0);
      const m = getActiveMedia();
      if (m) {
        m.volume = next * underRef.current;
        m.muted = next === 0;
      }
      setPref(VOLUME_KEY, String(next));
      setPref(MUTED_KEY, next === 0 ? "1" : "0");
    },
    [getActiveMedia],
  );

  // Set in Settings, while the video plays in the corner.
  useEffect(
    () =>
      onPref(VOLUME_KEY, (value) => {
        const next = parseVolume(value);
        setVolume(next);
        setMuted(next === 0);
        const m = getActiveMedia();
        if (m) {
          m.volume = next * underRef.current;
          m.muted = next === 0;
        }
      }),
    [getActiveMedia],
  );

  const toggleMute = useCallback(() => {
    const next = !muted;
    // With the volume at zero, unmuting alone would change nothing.
    if (!next && volume === 0) {
      changeVolume(0.5);
    } else {
      const m = getActiveMedia();
      if (m) m.muted = next;
      setMuted(next);
      setPref(MUTED_KEY, next ? "1" : "0");
    }
    flashOsd(next ? "mute" : "vol", next ? t("player.muted") : t("player.unmuted"));
  }, [muted, volume, changeVolume, getActiveMedia, flashOsd, t]);

  /** It cannot be played: says so, and that the next one of the list comes. */
  const giveUp = () => {
    setMediaErr(true);
    if (passesOver && onNext && !isAsleep()) setNextCountdown(5);
  };
  const giveUpRef = useRef(giveUp);
  giveUpRef.current = giveUp;

  /** Asks for a fresh link and goes on from here, or shows that it broke. */
  const reloadStream = async () => {
    if (!onReloadStream) return;
    const key = playingKey.current;
    const place = lastPlace.current;
    // A live one goes on from now.
    pendingSeekRef.current = !live && place?.key === key && place.time > 3 ? { time: place.time, play: true } : null;
    const ok = await onReloadStream().catch(() => false);
    if (playingKey.current !== key) return;
    if (!ok) giveUp();
    // The same link again: nothing changes for the element, so ask it to retry.
    else if (videoRef.current?.error && !liveSound.again()) videoRef.current.load();
  };

  const toggleAudioOnlyMode = useCallback(() => {
    if (!audioOnlyMode) {
      const v = videoRef.current;
      const a = audioRef.current;
      const time = v?.currentTime ?? 0;
      // Held back until its sound is there, it is still meant to play.
      const wasPlaying = holdingForAudio.current || (v ? !v.paused : false);
      if (audioSrc && a) {
        v?.pause();
        a.currentTime = time;
        a.volume = volume * underRef.current;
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
    // From the small window: once it is big again, or it would change size in full screen.
    else void Promise.resolve(leaveMini?.()).then(() => el.requestFullscreen()).catch(() => undefined);
  }, [leaveMini]);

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
    setControlsVisible(nearBottom || isMini || inCorner);
    if (windowMode || isMini) {
      pingTopBar();
    }
  }, [windowMode, isMini, inCorner, pingTopBar]);

  useEffect(() => {
    if (showResume <= 3) return;
    const timer = window.setTimeout(() => setShowResume(0), 6000);
    return () => window.clearTimeout(timer);
  }, [showResume]);

  useEffect(() => {
    // A new track starts unheld, with a fresh reload budget.
    stopHolding();
    audioReloads.current = [];
    return stopHolding;
  }, [audioSrc, audioOnlyMode, stopHolding]);

  useEffect(() => {
    return () => {
      if (osdTimer.current != null) window.clearTimeout(osdTimer.current);
      if (topBarTimer.current != null) window.clearTimeout(topBarTimer.current);
      if (previewSeekTimer.current != null) window.clearTimeout(previewSeekTimer.current);
      for (const s of localSubsRef.current) {
        if (s.url.startsWith("blob:")) URL.revokeObjectURL(s.url);
      }
    };
  }, []);

  useEffect(() => {
    let alive = true;
    // A fresh link for the video on screen: it goes on by itself, from a place
    // newer than the saved one.
    const goesOn = pendingSeekRef.current !== null;
    (async () => {
      const url = isRemote ? path : await streamUrl(path);
      if (!alive) return;
      playingKey.current = storageKey;
      setSrc(url);
      if (watchedKey.current !== storageKey) {
        watchedKey.current = storageKey;
        await addHistory(storageKey).catch(() => undefined);
      }
      if (goesOn) return;
      const pos = await getProgress(storageKey).catch(() => 0);
      if (!alive) return;
      const v = videoRef.current;
      const length = (v && v.readyState >= 1 && v.duration) || Infinity;
      // At the very end there is nothing to go on with: play from the start.
      if (pos > 3 && pos < length - 5) {
        setShowResume(pos);
        if (v && v.readyState >= 1 && v.currentTime < 2) v.currentTime = pos;
      }
    })().catch(() => {
      if (alive) giveUpRef.current();
    });
    return () => {
      alive = false;
    };
  }, [path, isRemote, storageKey]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // Ctrl+F and the like belong to the window, not the player.
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      // Over the player, a dialog has the keys.
      if (document.querySelector("[aria-modal='true']")) return;
      if (
        (e.target instanceof HTMLInputElement && (e.target.type !== "range" || SLIDER_KEYS.test(e.key))) ||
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
      // From the corner only these; the rest belong to the page in view.
      if (inCorner && e.code !== "Space" && !["k", "m", "i"].includes(k)) return;
      if (e.key === "Escape") {
        if (settingsOpen) {
          setSettingsOpen(false);
          return;
        }
        if (isMini) {
          void leaveMini?.();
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
        toggleMute();
      } else if (k === "f") {
        toggleFullscreen();
      } else if (k === "i") {
        toggleMini?.(videoRef.current);
      } else if (k === "j") {
        skip(-10);
      } else if (k === "l") {
        skip(10);
      } else if (e.key === "ArrowLeft") {
        skip(-5);
      } else if (e.key === "ArrowRight") {
        skip(5);
      } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
        e.preventDefault();
        const delta = e.key === "ArrowUp" ? 0.05 : -0.05;
        const next = Math.round(Math.min(1, Math.max(0, volume + delta)) * 100) / 100;
        changeVolume(next);
        flashOsd(next === 0 ? "mute" : "vol", `${Math.round(next * 100)}%`);
      } else if (/^[0-9]$/.test(e.key) && lengthOf(v)) {
        const ratio = Number(e.key) / 10;
        v.currentTime = ratio * v.duration;
        flashOsd("forward", `${Number(e.key) * 10}% (${clock(v.currentTime)})`);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [
    getActiveMedia,
    togglePlay,
    toggleFullscreen,
    toggleMute,
    changeVolume,
    skip,
    flashOsd,
    volume,
    settingsOpen,
    windowMode,
    isMini,
    inCorner,
    leaveMini,
    toggleMini,
  ]);

  const seekTo = (clientX: number) => {
    const v = getActiveMedia();
    const bar = barRef.current;
    if (!v || !bar || !lengthOf(v)) return;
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
    if (inCorner || target.closest(".player-controls, .resume-banner, .player-win-bar")) return;
    if (isMini) {
      void leaveMini?.();
      return;
    }
    const rect = e.currentTarget.getBoundingClientRect();
    const relX = (e.clientX - rect.left) / rect.width;
    if (relX < 0.3) {
      skip(-10);
    } else if (relX > 0.7) {
      skip(10);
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
    audioReloads.current = audioReloads.current.filter((at) => now - at < 60_000);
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

  /** Resumes a video held for its audio track. */
  const releaseAudioHold = () => {
    if (!holdingForAudio.current || performance.now() < heldBackUntil.current) return;
    stopHolding();
    const v = getActiveMedia();
    if (v && v.paused) void v.play().catch(() => undefined);
  };

  holdBack.current = (secs) => {
    const m = getActiveMedia();
    if (!m || m.paused || holdingForAudio.current) return;
    holdingForAudio.current = true;
    heldBackUntil.current = performance.now() + secs * 1000;
    m.pause();
    audioRef.current?.pause();
    holdTimer.current = window.setTimeout(() => {
      heldBackUntil.current = 0;
      releaseAudioHold();
    }, secs * 1000);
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
    notePlace(v);
  };

  const onLoaded = () => {
    const v = videoRef.current;
    if (!v) return;
    mini?.fit(v);
    setDur(lengthOf(v));
    setIsAudioOnly(v.videoWidth === 0 || v.videoHeight === 0);
    v.volume = volume * underRef.current;
    v.muted = muted;
    v.playbackRate = rate;
    const pending = pendingSeekRef.current;
    if (pending) {
      pendingSeekRef.current = null;
      v.currentTime = pending.time;
      if (pending.play && !isAsleep()) void v.play().catch(() => undefined);
      else v.pause();
      return;
    }
    if (showResume > 3) {
      if (showResume < lengthOf(v) - 5) v.currentTime = showResume;
      else setShowResume(0);
    }
    if (!isAsleep()) void v.play().catch(() => undefined);
  };

  /** A link that expired or was refused mid-play: fetches a fresh one once and
   * carries on from here; asks the user only if it breaks again soon after. */
  const onBroken = () => {
    if (!src) return;
    if (onReloadStream && Date.now() - autoReloadAt.current > 30_000) {
      autoReloadAt.current = Date.now();
      persist();
      void reloadStream();
      return;
    }
    giveUp();
  };

  // Going to the corner: nothing to keep there when it has ended or cannot play.
  const onCorner = () => {
    persist();
    setSettingsOpen(false);
    if (nextCountdown === null && (mediaErr || getActiveMedia()?.ended)) onClose();
  };
  const onCornerRef = useRef(onCorner);
  onCornerRef.current = onCorner;
  useEffect(() => {
    if (docked) onCornerRef.current();
  }, [docked]);
  const onPicture = inCorner ? onExpand : togglePlay;

  const pct = dur > 0 ? (cur / dur) * 100 : 0;

  return (
    <div className={`player-wrap${isMini ? " window-mode mini" : inCorner ? " docked" : windowMode ? " window-mode" : ""}`} ref={wrapRef}>
      <div className="player-header">
        <button
          className="player-back"
          onClick={() => {
            persist();
            onBack();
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
        onMouseDown={isMini ? dragMiniWindow : undefined}
        onDoubleClick={handleBoxDoubleClick}
      >
        {((windowMode && !inCorner) || isMini) && (
          <div
            className={`player-win-bar${topBarVisible ? " visible" : ""}`}
            // A double click on such a region maximizes; the small window is dragged by its picture.
            data-tauri-drag-region={isMini ? undefined : true}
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
            <span className="player-win-title" data-tauri-drag-region={isMini ? undefined : true}>{title}</span>
            <div className="player-win-actions">
              <button
                className="player-win-btn"
                onClick={() => (isMini ? void leaveMini?.() : setWindowMode(false))}
                title={isMini ? t("player.exitMini") : t("player.exitWindowMode")}
              >
                {isMini ? <MiniExpandIcon size={14} /> : <WindowScreenIcon size={14} />}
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
              if (!audioIsMaster) return;
              wake();
              setPlaying(true);
              setNextCountdown(null);
            }}
            onError={() => {
              if (audioIsMaster) onBroken();
              else reloadAudio();
            }}
            onLoadedMetadata={() => {
              // A fresh link while only the sound plays.
              const pending = pendingSeekRef.current;
              const a = audioRef.current;
              if (!audioIsMaster || !pending || !a) return;
              pendingSeekRef.current = null;
              a.currentTime = pending.time;
              if (!isAsleep()) void a.play().catch(() => undefined);
            }}
            onWaiting={() => {
              if (!audioIsMaster) holdForAudio();
            }}
            onCanPlay={onAudioReady}
            onSeeked={onAudioReady}
            onPause={() => {
              if (audioIsMaster && !holdingForAudio.current) {
                setPlaying(false);
                persist();
              }
            }}
            onTimeUpdate={() => {
              if (!audioIsMaster) return;
              const a = audioRef.current;
              if (!a) return;
              setCur(a.currentTime);
              notePlace(a);
            }}
            onDurationChange={() => {
              if (!audioIsMaster) return;
              const a = audioRef.current;
              if (a && lengthOf(a)) setDur(a.duration);
            }}
            onEnded={() => {
              if (!audioIsMaster) return;
              persist();
              if (!sleepAtEnd() && onNext) setNextCountdown(5);
            }}
          />
        )}
        <video
          ref={videoRef}
          src={audioIsMaster ? undefined : (liveSound.url || undefined)}
          crossOrigin="anonymous"
          style={enhancer.videoStyle}
          onClick={onPicture}
          onPlay={() => {
            wake();
            setPlaying(true);
            // Playing again after the end: the user is not done with this one.
            setNextCountdown(null);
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
            // Left paused for the sound alone, which goes on.
            if (audioIsMaster) return;
            setPlaying(false);
            audioRef.current?.pause();
            persist();
          }}
          onSeeking={() => setNextCountdown(null)}
          onSeeked={() => syncAudioTime(0.05)}
          onWaiting={() => {
            if (!audioIsMaster) audioRef.current?.pause();
          }}
          onPlaying={() => {
            const a = audioRef.current;
            const v = videoRef.current;
            if (a && audioSrc && v && !v.paused) {
              syncAudioTime(0.2);
              void a.play().catch(() => undefined);
            }
          }}
          onLoadedMetadata={() => {
            setMediaErr(false);
            onLoaded();
          }}
          onError={onBroken}
          onTimeUpdate={onTimeUpdate}
          onDurationChange={() => {
            const v = videoRef.current;
            if (v) setDur(lengthOf(v));
          }}
          onEnded={() => {
            audioRef.current?.pause();
            persist();
            if (!sleepAtEnd() && onNext) setNextCountdown(5);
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
          <div className="audio-cover-stage" {...pressable(() => onPicture?.(), inCorner ? t("player.expand") : playing ? t("player.pause") : t("player.play"))}>
            {coverUrl ? (
              <img src={coverUrl} alt="" className="audio-cover-img" referrerPolicy="no-referrer" />
            ) : (
              <div className="audio-cover-disc">♪</div>
            )}
            <div className="audio-cover-label">{title}</div>
          </div>
        )}
        {enhancer.layer}
        {((activeSub !== "off" && shownCues.length > 0) || styleOpen || captionsStarting) && (() => {
          const activeLines: string[] = [];
          if (madeLine) activeLines.push(madeLine.text);
          for (const c of activeSub === "off" || madeChoice ? [] : shownCues) {
            if (cur >= c.start && cur <= c.end) {
              for (const line of c.text.split("\n")) {
                if (line && !activeLines.includes(line)) activeLines.push(line);
              }
            }
          }
          // Something to see the style on while it is being chosen.
          if (activeLines.length === 0 && styleOpen) activeLines.push(t("subs.sample"));
          if (activeLines.length === 0 && captionsStarting) activeLines.push(t("captions.starting"));
          if (activeLines.length === 0) return null;
          return (
            <div className={`player-sub-overlay${controlsVisible || settingsOpen ? " lifted" : ""}${styleOpen ? " beside" : ""}`}>
              <span className={`player-sub-text${madeLine?.flowing ? " flowing" : ""}`} style={subtitleCss(subStyles.chosen.style)}>{activeLines.join("\n")}</span>
            </div>
          );
        })()}
        <div className="player-banners">
          {captionError && !mediaErr && (
            <div className="resume-banner" role="alert">
              <span>{captionError}</span>
              <button onClick={() => setCaptionError("")}>{t("captions.close")}</button>
            </div>
          )}
          {mediaErr && (
            <div className="resume-banner">
              <span>{t(isRemote ? "player.streamErr" : "player.fileErr")}</span>
              {onReloadStream && (
                <button
                  onClick={() => {
                    setMediaErr(false);
                    setNextCountdown(null);
                    void reloadStream();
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
                  const m = getActiveMedia();
                  if (m) m.currentTime = 0;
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
          <SleepBanner />
        </div>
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
              <div className="seek-preview-time">{clock(hoverSeek.time)}</div>
            </div>
          )}
          <div
            className="seekbar"
            ref={barRef}
            onMouseMove={(e) => handleSeekHover(e.clientX)}
            onMouseLeave={() => setHoverSeek(null)}
            onClick={(e) => seekTo(e.clientX)}
            role="slider"
            tabIndex={0}
            aria-label={t("player.seek")}
            aria-valuemin={0}
            aria-valuemax={Math.round(dur)}
            aria-valuenow={Math.round(cur)}
            aria-valuetext={dur > 0 ? `${clock(cur)} / ${clock(dur)}` : clock(cur)}
            onMouseDown={() => {
              const drag = new AbortController();
              seekDrag.current = drag;
              window.addEventListener("mousemove", (ev) => seekTo(ev.clientX), { signal: drag.signal });
              window.addEventListener(
                "mouseup",
                () => {
                  drag.abort();
                  persist();
                },
                { signal: drag.signal },
              );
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
              className="ctl-btn wide-only"
              onClick={() => skip(-10)}
              title={`${t("player.back10")} (J)`}
            >
              <Rewind10Icon size={18} />
            </button>
            <button
              className="ctl-btn wide-only"
              onClick={() => skip(10)}
              title={`${t("player.forward10")} (L)`}
            >
              <Forward10Icon size={18} />
            </button>
            <span className="time-label">
              {dur > 0 ? `${clock(cur)} / ${clock(dur)}` : clock(cur)}
            </span>
            <button
              className="ctl-btn"
              onClick={toggleMute}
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
              onChange={(e) => changeVolume(Number(e.target.value))}
              className="vol-slider wide-only"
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
                const txt = decodeSubtitle(new Uint8Array(await f.arrayBuffer()));
                const url = srtToVttBlobUrl(txt, f.name.toLowerCase().endsWith(".vtt"));
                setLocalSubs((prev) => [...prev, { lang: "local", label: f.name, url }]);
                setActiveSub(url);
                setSettingsOpen(false);
              }}
            />
            {onNext && (
              <button
                className="ctl-btn wide-only"
                onClick={onNext}
                title={nextTitle ? `${t("player.nextEp")}: ${nextTitle}` : t("player.nextEp")}
              >
                <span>{t("player.nextEp")} ⏭</span>
              </button>
            )}
            <div className="player-settings-wrap wide-only" data-tour="player-settings" onClick={(e) => e.stopPropagation()}>
              {settingsOpen && (
                <div className="player-settings-menu">
                  {settingsTab === "main" && (
                    <>
                      <button className="psm-row" onClick={() => setSettingsTab("cc")}>
                        <span>{t("player.subtitles")}</span>
                        <span className="psm-val">
                          {activeSub === "off"
                            ? t("player.ccOff").replace(/^CC:\s*/i, "")
                            : madeChoice && madeService
                              ? captionLabel(madeService, madeChoice.track)
                              : (allSubs.find((s) => s.url === activeSub)?.label ?? t("player.on"))} ›
                        </span>
                      </button>
                      <button className="psm-row" onClick={() => setSettingsTab("ccStyle")}>
                        <span>{t("subs.title")}</span>
                        <span className="psm-val">
                          {"key" in subStyles.chosen.label ? t(subStyles.chosen.label.key) : subStyles.chosen.label.name} ›
                        </span>
                      </button>
                      <button className="psm-row" onClick={() => setSettingsTab("enhance")}>
                        <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                          <SparklesIcon size={13} />
                          {t("player.enhance")}
                        </span>
                        <span className="psm-val">{enhanceName} ›</span>
                      </button>
                      <button className="psm-row" onClick={() => setSettingsTab("speed")}>
                        <span>{t("player.speed")}</span>
                        <span className="psm-val">{rate}× ›</span>
                      </button>
                      <button className="psm-row" onClick={() => setSettingsTab("sleep")}>
                        <span>{t("sleep.title")}</span>
                        <span className="psm-val"><SleepState /> ›</span>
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
                      {captionServices.flatMap((s) =>
                        (["text", "source"] as const).map((track) => {
                          const choice = captionChoice(s.id, track);
                          return (
                            <button
                              key={choice}
                              className={`psm-row${activeSub === choice ? " active" : ""}`}
                              onClick={() => void chooseCaptions(s, () => setActiveSub(choice))}
                            >
                              <span>{captionLabel(s, track)}</span>
                              {activeSub === choice && <CheckIcon size={14} />}
                            </button>
                          );
                        }),
                      )}
                      {captionServices.map((s) => (
                        <button
                          key={`voice:${s.id}`}
                          className={`psm-row${voiceBy === s.id ? " active" : ""}`}
                          onClick={() => void chooseCaptions(s, () => setVoiceBy(voiceBy === s.id ? null : s.id))}
                        >
                          <span>{t("captions.voice", { name: s.name })}</span>
                          {voiceBy === s.id && <CheckIcon size={14} />}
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
                  {settingsTab === "ccStyle" && (
                    <>
                      <button className="psm-head" onClick={() => setSettingsTab("main")}>
                        ‹ {t("subs.title")}
                      </button>
                      {subStyles.options.map((o) => (
                        <button
                          key={o.id}
                          className={`psm-row${o.id === subStyles.chosen.id ? " active" : ""}`}
                          onClick={() => chooseSubtitleStyle(o.id)}
                        >
                          <span>{"key" in o.label ? t(o.label.key) : o.label.name}</span>
                          {o.id === subStyles.chosen.id && <CheckIcon size={14} />}
                        </button>
                      ))}
                    </>
                  )}
                  {settingsTab === "enhance" && (
                    <>
                      <button className="psm-head" onClick={() => setSettingsTab("main")}>
                        ‹ {t("player.enhance")}
                      </button>
                      {ENHANCE_MODES.map((m) => (
                        <button
                          key={m}
                          className={`psm-row${enhancer.mode === m ? " active" : ""}`}
                          onClick={() => {
                            enhancer.setMode(m);
                            setSettingsOpen(false);
                          }}
                        >
                          <span>{m === "auto" && enhancer.mode === m ? enhanceName : enhanceLabels[m]}</span>
                          {enhancer.mode === m && <CheckIcon size={14} />}
                        </button>
                      ))}
                    </>
                  )}
                  {settingsTab === "sleep" && (
                    <>
                      <button className="psm-head" onClick={() => setSettingsTab("main")}>
                        ‹ {t("sleep.title")}
                      </button>
                      <SleepChoices endless={live} onChosen={() => setSettingsOpen(false)} />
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
                className={`ctl-btn${settingsOpen || (enhancer.mode !== "auto" && enhancer.mode !== "off") || activeSub !== "off" || rate !== 1 || audioOnlyMode || sleep.chosen !== null ? " has-active" : ""}`}
                onClick={() => {
                  setSettingsTab("main");
                  setSettingsOpen((o) => !o);
                }}
                title={t("player.settings")}
              >
                <SettingsIcon size={17} />
              </button>
            </div>
            {mini && (
              <button
                className="ctl-btn"
                data-tour="mini"
                onClick={() => mini.toggle(videoRef.current)}
                title={isMini ? t("player.exitMini") : t("player.mini")}
              >
                {isMini ? <MiniExpandIcon size={17} /> : <MiniWindowIcon size={17} />}
              </button>
            )}
            {caps.window_controls && (
              <button
                className={`ctl-btn wide-only${windowMode ? " has-active" : ""}`}
                onClick={() => {
                  if (document.fullscreenElement) void document.exitFullscreen();
                  setWindowMode((w) => !w);
                }}
                title={windowMode ? t("player.exitWindowMode") : t("player.windowMode")}
              >
                <WindowScreenIcon size={17} />
              </button>
            )}
            <button className="ctl-btn wide-only" onClick={toggleFullscreen} title={t("player.fullscreen")}>
              <FullscreenIcon size={17} />
            </button>
          </div>
        </div>
      </div>
      {inCorner && (
        <div className="dock-bar">
          <button className="dock-title" onClick={onExpand} title={t("player.expand")}>
            {title}
          </button>
          <button className="dock-btn" onClick={onExpand} title={t("player.expand")} aria-label={t("player.expand")}>
            <MiniExpandIcon size={16} />
          </button>
          <button
            className="dock-btn"
            onClick={() => {
              persist();
              onClose();
            }}
            title={t("player.closeCorner")}
            aria-label={t("player.closeCorner")}
          >
            <WinCloseIcon size={14} />
          </button>
        </div>
      )}
      <section className="player-meta-card">
        <div className="player-meta-top">
          <div className="player-meta-badges">
            {sourceName && <span className="player-meta-source">{sourceName}</span>}
            {uploader && (
              <span className="player-meta-uploader">
                <ChannelLink sourceId={sourceId} name={uploader} url={details?.channel_url} />
                <VerifiedMark details={details} />
              </span>
            )}
            {follow && (
              <button className="follow-chip-btn" data-tour="follow" aria-pressed={follow.on} onClick={follow.toggle}>
                <BellIcon size={12} filled={follow.on} />
                <span>{t(follow.on ? "follow.following" : "follow.follow")}</span>
              </button>
            )}
            {typeof details?.channel_followers === "number" && details.channel_followers > 0 && (
              <span className="player-meta-stat">
                {t("player.followers", { n: fmtCount(details.channel_followers, lang) })}
              </span>
            )}
            {details?.live_status === "is_live" && <span className="live-badge">{t("card.live")}</span>}
            {details?.live_status === "is_live" && typeof details.concurrent_viewers === "number" && (
              <span className="player-meta-stat">
                {t("card.watching", { n: fmtCount(details.concurrent_viewers, lang) })}
              </span>
            )}
            {typeof viewCount === "number" && viewCount > 0 && (
              <span className="player-meta-stat">{t("player.views", { n: fmtCount(viewCount, lang) })}</span>
            )}
            {typeof likeCount === "number" && likeCount > 0 && (
              <span className="player-meta-stat">👍 {t("player.likes", { n: fmtCount(likeCount, lang) })}</span>
            )}
            {typeof details?.comment_count === "number" && details.comment_count > 0 && (
              <span className="player-meta-stat">
                {t("player.comments", { n: fmtCount(details.comment_count, lang) })}
              </span>
            )}
            {uploadedText ? (
              <span className="player-meta-stat" title={t("player.uploaded")}>
                {uploadedText}
              </span>
            ) : !isRemote && modifiedAt ? (
              <span className="player-meta-stat">{fmtDate(modifiedAt, lang)}</span>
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
            {save && (
              <button
                className="ghost-btn"
                data-tour="later"
                aria-pressed={save.on}
                aria-haspopup="dialog"
                title={t("playlist.saveMenu")}
                onClick={save.open}
              >
                <BookmarkIcon size={14} filled={save.on} />
                <span>{t("playlist.save")}</span>
              </button>
            )}
            {onDownload && !live && (
              <button className="ghost-btn" data-tour="download" onClick={onDownload}>
                <DownloadIcon size={14} />
                <span>{t("card.download")}</span>
              </button>
            )}
            {mediaKey && isWebLink(mediaKey) && (
              <button className="ghost-btn" onClick={() => void openExternalUrl(mediaKey).catch(() => undefined)}>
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

        <div ref={descRef} className={`player-meta-desc${descExpanded ? " expanded" : ""}`}>
          {description?.trim() ? description : t("player.noDesc")}
        </div>
        {descClipped && (
          <button
            className="player-meta-toggle"
            onClick={() => setDescExpanded((v) => !v)}
          >
            {descExpanded ? t("player.showLess") : t("player.showMore")}
          </button>
        )}
      </section>
      {!inCorner && belowInfo}

      <p className="keys-hint">
        {t("player.shortcuts")}
      </p>
    </div>
  );
}
