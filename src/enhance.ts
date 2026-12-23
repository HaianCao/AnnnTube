// Which enhancement a video plays with. "auto" (the default) starts at the best
// level and steps down while this computer cannot keep up, remembering for each
// picture size how far it had to go.
//
//   off     = the picture as it is
//   sharp   = WebGL2 Mitchell-Netravali + denoise + CAS + FXAA (light)
//   vivid   = the same, stronger, with vibrance
//   anime4k = Anime4K on WebGPU (restore and upscale networks)

import { ENHANCE_KEY, ENHANCE_LIMITS_KEY, setPref } from "./prefs";
import { MAX_LONG_SIDE, MAX_SHORT_SIDE } from "./webglCas";

export type EnhanceLevel = "off" | "sharp" | "vivid" | "anime4k";
export type EnhanceMode = "auto" | EnhanceLevel;

export const ENHANCE_MODES: EnhanceMode[] = ["auto", "off", "sharp", "vivid", "anime4k"];
const STEPS: EnhanceLevel[] = ["anime4k", "vivid", "sharp", "off"];

const isLevel = (v: unknown): v is EnhanceLevel => STEPS.includes(v as EnhanceLevel);

/** A saved mode read back; "auto" when none was saved or it is not one. */
export const parseEnhance = (raw: unknown): EnhanceMode => (isLevel(raw) ? raw : "auto");

/** The mode the user last chose. */
export function storedEnhance(): EnhanceMode {
  try {
    return parseEnhance(localStorage.getItem(ENHANCE_KEY));
  } catch {
    return "auto";
  }
}

/** Saves the chosen mode. Choosing "auto" measures the computer afresh. */
export function saveEnhance(mode: EnhanceMode): void {
  if (mode === "auto") {
    try {
      localStorage.removeItem(ENHANCE_LIMITS_KEY);
    } catch { /* ignore */ }
  }
  setPref(ENHANCE_KEY, mode);
}

/** The next level that asks less of the computer. */
export function levelBelow(level: EnhanceLevel): EnhanceLevel {
  return STEPS[Math.min(STEPS.indexOf(level) + 1, STEPS.length - 1)];
}

/** How long a limit holds: something else may have kept the computer busy. */
const LIMIT_DAYS = 7;

type Limits = Record<string, { level: EnhanceLevel; at: number }>;

/** Pictures of about the same work share one limit. */
export function sizeClass(width: number, height: number): "sd" | "hd" | "fhd" | "large" {
  const pixels = width * height;
  if (pixels < 1280 * 720) return "sd";
  if (pixels <= 1600 * 900) return "hd";
  return pixels <= 2048 * 1152 ? "fhd" : "large";
}

function readLimits(): Limits {
  try {
    const v = JSON.parse(localStorage.getItem(ENHANCE_LIMITS_KEY) ?? "{}") as unknown;
    return v && typeof v === "object" ? (v as Limits) : {};
  } catch {
    return {};
  }
}

/** The level "auto" starts a video of this size at. */
export function autoLevel(width: number, height: number, now = Date.now()): EnhanceLevel {
  // Finer than what is drawn: enhancing would only lose detail.
  if (Math.min(width, height) > MAX_SHORT_SIDE || Math.max(width, height) > MAX_LONG_SIDE) return "off";
  const known = readLimits()[sizeClass(width, height)];
  const holds = known && isLevel(known.level) && now - known.at < LIMIT_DAYS * 86_400_000;
  return holds ? known.level : "anime4k";
}

/** Notes that videos of this size play at `level` at most on this computer. */
export function limitAuto(width: number, height: number, level: EnhanceLevel, now = Date.now()): void {
  try {
    const limits = { ...readLimits(), [sizeClass(width, height)]: { level, at: now } };
    localStorage.setItem(ENHANCE_LIMITS_KEY, JSON.stringify(limits));
  } catch { /* ignore */ }
}

/** Frames at the start that do not count: the graphics card is still preparing
 * and the page around the video still loading. */
const WARM_UP = 90;
/** How many frames are looked at together, and the late ones among them that
 * mean the computer cannot keep up. */
const WINDOW = 120;
const TOO_LATE = 40;

/** Tells from frames drawn late whether the computer keeps up with a level. */
export class PaceWatch {
  private seen = 0;
  private late: boolean[] = [];

  /** Notes one frame; true once too many of the last ones were late. */
  frame(late: boolean): boolean {
    this.seen += 1;
    if (this.seen <= WARM_UP) return false;
    this.late.push(late);
    if (this.late.length > WINDOW) this.late.shift();
    return this.late.length >= WINDOW / 2 && this.late.filter(Boolean).length >= TOO_LATE;
  }

  /** Starts over, after a jump or a pause: those gaps say nothing. */
  reset(): void {
    this.seen = 0;
    this.late = [];
  }
}
