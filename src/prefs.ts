// The user's preferences, kept in localStorage so they are there before the
// first render, and in the app's database, which outlives a cleared WebView.

import { getSetting, setSetting } from "./api";
import type { CompressPreset } from "./types";

export const VOLUME_KEY = "annntube_volume";
export const MUTED_KEY = "annntube_muted";
export const ENHANCE_KEY = "annntube_enhance";
/** How far "auto" had to step down here; only for this WebView, not kept. */
export const ENHANCE_LIMITS_KEY = "annntube_enhance_limits";
/** Set once the welcome page was answered. */
export const ONBOARDED_KEY = "annntube_onboarded";
export const COMPRESS_PRESET_KEY = "annntube_compress_preset";
export const THEME_KEY = "annntube_theme";
/** The extension whose theme is in use; "" for one of the app's own. */
export const EXTENSION_THEME_KEY = "annntube_theme_extension";
/** "off" when the user wants only the colours of themes. */
export const DECOR_KEY = "annntube_theme_decor";
/** How subtitles look; see `SubtitleChoice`. */
export const SUBTITLE_STYLE_KEY = "annntube_subtitle_style";
/** "off" when what the user searches for is not to be kept. */
export const KEEP_SEARCHES_KEY = "annntube_keep_searches";
export const RECENT_SEARCHES_KEY = "annntube_recent_searches";
/** "off" when sources are not to be asked while the user types. */
export const ONLINE_SUGGESTIONS_KEY = "annntube_online_suggestions";

/** A preference as it was saved; null when it never was, or cannot be read. */
export function readPref(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

/** A saved volume (0–1) read back, or 0.8 when none was saved or it is not
 * one (`Number(null)` is 0: a missing value must not mean silence). */
export function parseVolume(raw: string | null | undefined): number {
  if (raw == null || raw.trim() === "") return 0.8;
  const v = Number(raw);
  return Number.isFinite(v) && v >= 0 && v <= 1 ? v : 0.8;
}

/** The volume the user last chose. */
export const storedVolume = (): number => parseVolume(readPref(VOLUME_KEY));

/** Whether the user last left the sound off. */
export const storedMuted = (): boolean => readPref(MUTED_KEY) === "1";

/** How the user last chose to compress. */
export function storedPreset(): CompressPreset {
  const saved = readPref(COMPRESS_PRESET_KEY);
  return saved === "light" || saved === "quality" ? saved : "balanced";
}

/** Whether a preference that is on until turned "off" is on. */
export const prefOn = (key: string): boolean => readPref(key) !== "off";

const watchers = new Map<string, Set<(value: string) => void>>();

/** Runs `onChange` when a preference is set anywhere in the app: Settings may
 * be open while a video plays. Returns what stops it. */
export function onPref(key: string, onChange: (value: string) => void): () => void {
  const watching = watchers.get(key) ?? new Set();
  watchers.set(key, watching.add(onChange));
  return () => void watching.delete(onChange);
}

export function setPref(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch { /* ignore */ }
  void setSetting(key, value).catch(() => undefined);
  watchers.get(key)?.forEach((onChange) => onChange(value));
}

/** Puts back the preferences of a WebView whose storage was cleared. */
export function restorePrefs(): void {
  for (const key of [
    ENHANCE_KEY, VOLUME_KEY, MUTED_KEY, COMPRESS_PRESET_KEY, DECOR_KEY, SUBTITLE_STYLE_KEY,
    KEEP_SEARCHES_KEY, RECENT_SEARCHES_KEY, ONLINE_SUGGESTIONS_KEY,
  ]) {
    void getSetting(key)
      .then((v) => {
        if (v && !localStorage.getItem(key)) localStorage.setItem(key, v);
      })
      .catch(() => undefined);
  }
}

/** Uses the preferences of a backup, which the database has by now, once the
 * page is loaded again. */
export function takeRestoredPrefs(settings: Record<string, string>): void {
  for (const [key, value] of Object.entries(settings)) {
    if (!key.startsWith("annntube_")) continue;
    try {
      // The language is taken from the database, with its pack's texts.
      if (key === "annntube_lang") localStorage.removeItem(key);
      else localStorage.setItem(key, value);
    } catch { /* ignore */ }
  }
}
