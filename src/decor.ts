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
  /** `glow`: it grows brighter and fainter, as light does. */
  motion?: "none" | "sway" | "bob" | "glow";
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
 * load anything, whatever it holds. */
export function artUrl(svg: string): string {
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

/** The bytes `set_window_corner` takes: a picture in pixels of the screen, with
 * the point of it that lies on the corner, or none to clear it. */
export function cornerBytes(
  corner: number,
  picture?: { width: number; height: number; x: number; y: number; pixels: Uint8ClampedArray },
): Uint8Array {
  const head = picture ? [picture.width, picture.height, picture.x, picture.y] : [];
  const bytes = new Uint8Array(4 + head.length * 4 + (picture?.pixels.length ?? 0));
  const view = new DataView(bytes.buffer);
  [corner, ...head].forEach((n, i) => view.setUint32(i * 4, n, true));
  if (picture) bytes.set(picture.pixels, 20);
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

/** Puts a theme's decorations up, or takes them down. */
export function setDecor(decor: ThemeDecor | null | undefined): void {
  const next = isDecor(decor) ? decor : null;
  try {
    if (next) localStorage.setItem(STORED_KEY, JSON.stringify(next));
    else localStorage.removeItem(STORED_KEY);
  } catch { /* ignore */ }
  if (next || current) publish(next);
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
