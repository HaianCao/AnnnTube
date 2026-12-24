// What a theme extension may add to the app besides its colours: things that
// fall, pictures at set places and pictures that pass by. The app only knows
// the places and the motions; what is drawn comes from the theme.

import { useSyncExternalStore } from "react";
import { DECOR_KEY, onPref } from "./prefs";

/** The corners of the window, for a picture that reaches out over the desktop
 * (Windows only); numbered in this order for `set_window_corner`. */
export const CORNERS = ["window-top-left", "window-top-right", "window-bottom-left", "window-bottom-right"] as const;
export type CornerId = (typeof CORNERS)[number];

/** Where a theme may put a picture. */
export type DecorPlaceId = "logo" | "topbar" | "sidebar" | "ground" | CornerId;

type Range = [number, number];

/** Small pictures that fall (or, with a negative speed, rise) over the window. */
export interface DecorParticles {
  /** Names of pictures in `art`; each particle takes one of them. */
  art: string[];
  /** How many in a window of 1280 x 800; more in a larger one. */
  count: number;
  /** Pixels. */
  size: Range;
  /** Pixels a second. */
  speed: Range;
  /** How far they swing to each side, in pixels. */
  sway?: number;
  /** How fast they may turn, in degrees a second. */
  spin?: number;
  /** Percent. */
  opacity?: Range;
  /** In front of the page instead of behind it. */
  front?: boolean;
}

/** A picture at one of the places. */
export interface DecorPiece {
  art: string;
  place: DecorPlaceId;
  /** Its height in pixels. */
  size: number;
  /** On the ground: where its middle is, in percent of the width. At a corner
   * of the window: the point of the picture that lies on it, in percent. */
  x?: number;
  y?: number;
  /** In the sidebar: it lies behind the page and out over it, as light does,
   * this many percent of the height the sidebar's pictures have. Its middle is
   * `y` percent down them. */
  spread?: number;
  /** Side by side over the whole width (always so for `topbar`). */
  repeat?: boolean;
  /** `sway`: it bends as a branch in the wind, from its `root`. `glow`: it
   * grows brighter and fainter, as light does. `turn`, on the ground: a disc
   * of twice its size whose upper half shows, turning slowly. */
  motion?: "none" | "sway" | "bob" | "glow" | "turn";
  /** The point of a swaying picture that stays where it is, in percent of it;
   * the middle of its foot if not given. */
  root?: Range;
  /** It hops and throws some of the falling pictures when clicked. */
  tap?: boolean;
  /** Percent. */
  opacity?: number;
}

/** A picture that crosses the window from left to right now and then. */
export interface DecorPasser {
  art: string;
  size: number;
  /** How long it takes to cross, in seconds. */
  seconds: Range;
  /** The pause before it comes (again), in seconds. */
  every: Range;
  /** How far down it flies, in percent of the window. */
  top: Range;
}

export interface ThemeDecor {
  /** SVG pictures by name. */
  art: Record<string, string>;
  particles?: DecorParticles[];
  pieces?: DecorPiece[];
  passers?: DecorPasser[];
}

/** An SVG as the address of an image: as one it can neither run anything nor
 * load anything, whatever it holds. It may move by the animations of its own
 * styles; `still` stops them where they begin. */
export function artUrl(svg: string, still = false): string {
  const end = svg.lastIndexOf("</svg>");
  const shown =
    still && end > 0
      ? `${svg.slice(0, end)}<style>*{animation-play-state:paused!important}</style>${svg.slice(end)}`
      : svg;
  return `data:image/svg+xml,${encodeURIComponent(shown)}`;
}

/** A picture in pixels: red, green, blue, alpha. */
export interface Pixels {
  width: number;
  height: number;
  data: Uint8ClampedArray;
}

export const SWAY_SECONDS = 4.8;
const SWAY_FRAMES = 64;
const SWAY_BYTES = 24 * 1024 * 1024;

/** How many moments of a swaying picture to draw: fewer of a large one, which
 * would take much memory. */
export const swayFrames = (width: number, height: number) =>
  Math.max(1, Math.min(SWAY_FRAMES, Math.floor(SWAY_BYTES / (width * height * 4))));

/** How far the wind moves what is `reach` (0 to 1) away from the held point, at
 * `t` (0 to 1) of the loop: the further the more, and the later. */
function gust(reach: number, t: number, late: number): number {
  const turn = 2 * Math.PI * t;
  return reach ** 1.5 * (Math.sin(turn - 2.4 * reach - late) + 0.4 * Math.sin(2 * turn - 6 * reach - 2 * late));
}

/** Moves the lines of a picture along themselves, each by its own part of a
 * pixel. `across`: the columns up and down, instead of the rows sideways. */
function shift({ width, height, data }: Pixels, across: boolean, by: (line: number) => number): Pixels {
  const out = new Uint8ClampedArray(data.length);
  const [lines, length, next, step] = across ? [width, height, 4, width * 4] : [height, width, width * 4, 4];
  for (let line = 0; line < lines; line++) {
    const d = by(line);
    const whole = Math.floor(d);
    const part = d - whole;
    for (let i = 0; i < length; i++) {
      const a = i - whole;
      const b = a - 1;
      const pa = a >= 0 && a < length ? line * next + a * step : -1;
      const pb = b >= 0 && b < length ? line * next + b * step : -1;
      const wa = pa < 0 ? 0 : data[pa + 3] * (1 - part);
      const wb = pb < 0 ? 0 : data[pb + 3] * part;
      const alpha = wa + wb;
      if (alpha <= 0) continue;
      const to = line * next + i * step;
      for (let c = 0; c < 3; c++) {
        out[to + c] = ((pa < 0 ? 0 : data[pa + c] * wa) + (pb < 0 ? 0 : data[pb + c] * wb)) / alpha;
      }
      out[to + 3] = alpha;
    }
  }
  return { width, height, data: out };
}

/** The picture bent by the wind at `t` (0 to 1) of the loop, held at a point
 * given in percent of it. */
export function bend(picture: Pixels, t: number, x: number, y: number): Pixels {
  const { width, height } = picture;
  const far = Math.max(width, height) * 0.028;
  const reach = (at: number, size: number, held: number) => Math.abs(at / size - held / 100);
  const leaning = shift(picture, false, (row) => far * gust(reach(row, height, y), t, 0));
  return shift(leaning, true, (column) => far * gust(reach(column, width, x), t, 0.9));
}

/** The bytes `set_window_corner` takes: a picture in pixels of the screen, with
 * the point of it that lies on the corner, or none to clear it. One that moves
 * is all its moments, one after another, and how long each shows. */
export function cornerBytes(
  corner: number,
  picture?: { width: number; height: number; x: number; y: number; ms: number; frames: Uint8ClampedArray[] },
): Uint8Array {
  const head = picture ? [picture.width, picture.height, picture.x, picture.y, picture.ms] : [];
  const start = 4 + head.length * 4;
  const bytes = new Uint8Array(start + (picture?.frames.reduce((n, f) => n + f.length, 0) ?? 0));
  const view = new DataView(bytes.buffer);
  [corner, ...head].forEach((n, i) => view.setUint32(i * 4, n, true));
  let at = start;
  for (const frame of picture?.frames ?? []) {
    bytes.set(frame, at);
    at += frame.length;
  }
  return bytes;
}

const STORED_KEY = "annntube_custom_theme_decor";

let current: ThemeDecor | null = null;
const listeners = new Set<() => void>();

function publish(decor: ThemeDecor | null) {
  current = decor;
  listeners.forEach((l) => l());
}

function isDecor(d: unknown): d is ThemeDecor {
  return !!d && typeof d === "object" && !!(d as ThemeDecor).art && typeof (d as ThemeDecor).art === "object";
}

/** Whether two values hold the same, in whatever order their fields come. */
export function sameValue(a: unknown, b: unknown): boolean {
  const fields = (_: string, v: unknown) =>
    v && typeof v === "object" && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort()) : v;
  return JSON.stringify(a, fields) === JSON.stringify(b, fields);
}

/** Puts a theme's decorations up, or takes them down. */
export function setDecor(decor: ThemeDecor | null | undefined): void {
  const next = isDecor(decor) ? decor : null;
  try {
    if (next) localStorage.setItem(STORED_KEY, JSON.stringify(next));
    else localStorage.removeItem(STORED_KEY);
  } catch { /* ignore */ }
  // The same again would start every movement anew.
  if (!sameValue(next, current)) publish(next);
}

/** Puts up again what was there when the app was closed. */
export function restoreDecor(): void {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(STORED_KEY) ?? "null");
    if (isDecor(kept)) publish(kept);
  } catch { /* ignore */ }
}

export function decorIsOn(): boolean {
  try {
    return localStorage.getItem(DECOR_KEY) !== "off";
  } catch {
    return true;
  }
}

function subscribe(onChange: () => void) {
  listeners.add(onChange);
  const stop = onPref(DECOR_KEY, onChange);
  return () => {
    listeners.delete(onChange);
    stop();
  };
}

/** The decorations of the theme in use, shown or not. */
export const useThemeDecor = () => useSyncExternalStore(subscribe, () => current);

/** The decorations to show: none when the user turned them off. */
export const useShownDecor = () => useSyncExternalStore(subscribe, () => (decorIsOn() ? current : null));

/** One falling picture. */
export interface Flake {
  /** Which of the pictures. */
  art: number;
  x: number;
  y: number;
  size: number;
  /** Pixels a second, down and to the right. */
  vy: number;
  vx: number;
  sway: number;
  /** Where in its swing it is, in radians. */
  phase: number;
  angle: number;
  spin: number;
  alpha: number;
  /** Seconds left, for one that was thrown; the others never end. */
  left?: number;
}

const between = ([a, b]: Range, at: number) => a + (b - a) * at;

/** The particles of one layer, spread over a window of `w` x `h`. Small ones
 * are slower and fainter, as if further away. */
export function spreadFlakes(p: DecorParticles, w: number, h: number, random = Math.random): Flake[] {
  const count = Math.min(200, Math.round(p.count * Math.max(0.4, Math.min(2.5, (w * h) / (1280 * 800)))));
  return Array.from({ length: count }, () => {
    const near = random();
    return {
      art: Math.floor(random() * p.art.length),
      x: random() * w,
      y: random() * h,
      size: between(p.size, near),
      vy: between(p.speed, near),
      vx: 0,
      sway: (p.sway ?? 0) * (0.5 + random() / 2),
      phase: random() * Math.PI * 2,
      angle: random() * 360,
      spin: (p.spin ?? 0) * (random() * 2 - 1),
      alpha: between(p.opacity ?? [60, 100], near) / 100,
    };
  });
}

const GRAVITY = 520;
const THROW_SECONDS = 1.6;

/** Pictures thrown up from a place that was clicked. */
export function throwFlakes(arts: number, x: number, y: number, random = Math.random): Flake[] {
  return Array.from({ length: 16 }, () => ({
    art: Math.floor(random() * arts),
    x,
    y,
    size: 8 + random() * 12,
    vy: -160 - random() * 260,
    vx: (random() * 2 - 1) * 190,
    sway: 0,
    phase: 0,
    angle: random() * 360,
    spin: (random() * 2 - 1) * 240,
    alpha: 1,
    left: THROW_SECONDS,
  }));
}

/** Moves a particle on by `dt` seconds. One that left the window comes back at
 * the other end; false when a thrown one is over. */
export function moveFlake(f: Flake, dt: number, w: number, h: number, random = Math.random): boolean {
  f.y += f.vy * dt;
  f.x += f.vx * dt;
  f.angle += f.spin * dt;
  f.phase += dt * 0.9;
  if (f.left !== undefined) {
    f.left -= dt;
    f.vy += GRAVITY * dt;
    f.alpha = Math.max(0, Math.min(1, f.left * 1.5));
    return f.left > 0;
  }
  const out = f.size + 4;
  if (f.vy >= 0 ? f.y > h + out : f.y < -out) {
    f.y = f.vy >= 0 ? -out : h + out;
    f.x = random() * w;
  }
  return true;
}

const throwers = new Set<(x: number, y: number) => void>();

/** Runs `onThrow` when something was clicked that throws. */
export function onThrow(run: (x: number, y: number) => void): () => void {
  throwers.add(run);
  return () => void throwers.delete(run);
}

export const throwFrom = (x: number, y: number) => throwers.forEach((run) => run(x, y));
