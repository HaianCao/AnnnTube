// The user's preferences, kept in localStorage so they are there before the
// first render, and in the app's database, which outlives a cleared WebView.

import { getSetting, setSetting } from "./api";

export const VOLUME_KEY = "annntube_volume";
export const MUTED_KEY = "annntube_muted";
export const ENHANCE_KEY = "annntube_enhance";
export const COMPRESS_PRESET_KEY = "annntube_compress_preset";
export const THEME_KEY = "annntube_theme";

/** A saved volume (0–1) read back, or 0.8 when none was saved or it is not
 * one (`Number(null)` is 0: a missing value must not mean silence). */
export function parseVolume(raw: string | null | undefined): number {
  if (raw == null || raw.trim() === "") return 0.8;
  const v = Number(raw);
  return Number.isFinite(v) && v >= 0 && v <= 1 ? v : 0.8;
}

/** The volume the user last chose. */
export function storedVolume(): number {
  try {
    return parseVolume(localStorage.getItem(VOLUME_KEY));
  } catch {
    return 0.8;
  }
}

/** Whether the user last left the sound off. */
export function storedMuted(): boolean {
  try {
    return localStorage.getItem(MUTED_KEY) === "1";
  } catch {
    return false;
  }
}

export function setPref(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch { /* ignore */ }
  void setSetting(key, value).catch(() => undefined);
}

/** Puts back the preferences of a WebView whose storage was cleared. */
export function restorePrefs(): void {
  for (const key of [ENHANCE_KEY, VOLUME_KEY, MUTED_KEY, COMPRESS_PRESET_KEY]) {
    void getSetting(key)
      .then((v) => {
        if (v && !localStorage.getItem(key)) localStorage.setItem(key, v);
      })
      .catch(() => undefined);
  }
}
