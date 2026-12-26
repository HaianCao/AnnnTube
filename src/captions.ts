// Captions made while a video plays, by the extensions installed for it. The
// core takes the sound, talks to the service and keeps the lines (see
// src-tauri/src/captions); here is what the player shows of it.
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { captionsAt, captionsSound, startCaptions, stopCaptions, type CaptionEvent } from "./api";
import { Dub, pcmOf } from "./media/dub";
import { tapSound } from "./media/soundTap";
import { translateNow } from "./i18n";
import { askConfirm } from "./dialogs";
import { setPref } from "./prefs";
import type { SubtitleCue } from "./subtitles";
import type { PluginInfo } from "./types";

let services: PluginInfo[] = [];
const listeners = new Set<() => void>();
const subscribe = (f: () => void) => {
  listeners.add(f);
  return () => void listeners.delete(f);
};

/** What can make captions follows the installed extensions. */
export function syncCaptionServices(plugins: PluginInfo[]): void {
  services = plugins.filter((p) => p.kind === "captions" && p.enabled);
  listeners.forEach((f) => f());
}

export const useCaptionServices = (): PluginInfo[] => useSyncExternalStore(subscribe, () => services);

/** The two texts a service gives: translated, and as spoken. */
export type CaptionTrack = "text" | "source";

/** Such a track among the player's subtitles, which are otherwise links. */
export const captionChoice = (service: string, track: CaptionTrack) => `made:${track}:${service}`;

export function readCaptionChoice(choice: string): { service: string; track: CaptionTrack } | null {
  const m = /^made:(text|source):(.+)$/.exec(choice);
  return m && { track: m[1] as CaptionTrack, service: m[2] };
}

/** Whether the user lets `service` have the sound of what they watch; asked
 * once for each. */
export async function agreeToCaptions(service: PluginInfo): Promise<boolean> {
  const key = `captions_agreed.${service.id}`;
  if (localStorage.getItem(key) === "1") return true;
  const hosts = (service.hosts ?? []).join(", ");
  if (!(await askConfirm(translateNow("captions.agree", { name: service.name, hosts })))) return false;
  setPref(key, "1");
  return true;
}

/** `lines` with those in `changed` put in place, known by their start. What
 * else starts from `from` up to `to` is out of date. */
export function mergeCues(lines: SubtitleCue[], changed: SubtitleCue[], from = 0, to = 0): SubtitleCue[] {
  const starts = new Set(changed.map((c) => c.start));
  const kept = lines.filter((c) => !starts.has(c.start) && (c.start < from || c.start >= to));
  if (changed.length === 0 && kept.length === lines.length) return lines;
  return [...kept, ...changed].sort((a, b) => a.start - b.start);
}

export interface MadeCaptions {
  text: SubtitleCue[];
  source: SubtitleCue[];
  /** Where in the video lines are being made, and none has come yet. */
  startingAt: number | null;
  /** The voice is speaking, or about to. */
  speaking: boolean;
}

const NONE: MadeCaptions = { text: [], source: [], startingAt: null, speaking: false };
/** After this it is the video that has nothing said in it. */
const STARTING_MS = 12_000;

interface Wanted {
  /** The extension that makes them; null for none. */
  service: string | null;
  /** What plays, empty while it is not known, and the video it is of. */
  input: string;
  uri: string;
  lang: string;
  live: boolean;
  /** Whether the translation is spoken too, and how loud. */
  voice: boolean;
  volume: number;
  media: () => HTMLMediaElement | null;
  /** How long it is; 0 while unknown. */
  lengthOf: (m: HTMLMediaElement) => number;
  /** Pauses what plays for so long, to stay behind a live stream. */
  onHold: (secs: number) => void;
  onFail: (error: string) => void;
}

/** Has a service make captions for what plays, as long as one is given. */
export function useMadeCaptions(wanted: Wanted): MadeCaptions {
  const [made, setMade] = useState<MadeCaptions>(NONE);
  const latest = useRef(wanted);
  latest.current = wanted;
  const dub = useRef<Dub | null>(null);
  const { service, input, uri, lang, live, voice, volume } = wanted;

  useEffect(() => {
    if (!service || !input) return;
    let id: number | null = null;
    let over = false;
    let waited = 0;
    let untap: (() => void) | null = null;
    const speaker = voice ? new Dub() : null;
    if (speaker) speaker.volume = latest.current.volume;
    dub.current = speaker;
    const starting = (from: number | null) => {
      window.clearTimeout(waited);
      setMade((m) => ({ ...m, startingAt: from }));
      if (from !== null) waited = window.setTimeout(() => starting(null), STARTING_MS);
    };
    starting(0);
    const fail = (e: unknown) => {
      if (over) return;
      setMade((m) => ({ ...m, startingAt: null }));
      latest.current.onFail(String(e));
    };
    const onEvent = (e: CaptionEvent) => {
      if (over) return;
      if (e.type === "all") setMade((m) => ({ ...m, text: e.text, source: e.source, startingAt: null }));
      else if (e.type === "voice") speaker?.add(e.at, e.rate, pcmOf(e.pcm));
      else if (e.type === "working") {
        starting(e.from);
        if (e.from !== null) speaker?.clear(e.from, e.to ?? Infinity);
      } else if (e.type === "lines") {
        setMade((m) => ({
          ...m,
          text: mergeCues(m.text, e.text, e.from, e.to),
          source: mergeCues(m.source, e.source, e.from, e.to),
          startingAt: null,
        }));
      } else if (e.type === "hold") latest.current.onHold(e.secs);
      else if (e.type === "failed") fail(e.error);
    };
    const place = () => {
      const m = latest.current.media();
      return { at: m?.currentTime ?? 0, length: m && !live ? latest.current.lengthOf(m) : 0 };
    };
    const tell = () => {
      const { at, length } = place();
      if (id !== null) void captionsAt(id, at, length).catch(() => undefined);
    };
    const timer = window.setInterval(tell, 500);
    const talk =
      speaker &&
      window.setInterval(() => {
        const m = latest.current.media();
        speaker.follow(m);
        const speaking = m !== null && speaker.covers(m.currentTime);
        setMade((old) => (old.speaking === speaking ? old : { ...old, speaking }));
      }, 100);
    startCaptions({ service, input, uri, lang, at: place().at, live, voice }, onEvent)
      .then((n) => {
        id = n;
        if (over) {
          void stopCaptions(n).catch(() => undefined);
          return;
        }
        tell();
        const m = latest.current.media();
        if (!live || !m) return;
        untap = tapSound(m, (at, pcm) => void captionsSound(n, at, pcm).catch(() => undefined));
        if (!untap) fail(translateNow("err.captions.noSound"));
      })
      .catch(fail);
    return () => {
      over = true;
      window.clearInterval(timer);
      if (talk) window.clearInterval(talk);
      window.clearTimeout(waited);
      untap?.();
      speaker?.close();
      dub.current = null;
      if (id !== null) void stopCaptions(id).catch(() => undefined);
      setMade(NONE);
    };
  }, [service, input, uri, lang, live, voice]);

  useEffect(() => {
    if (dub.current) dub.current.volume = volume;
  }, [volume]);

  return made;
}
