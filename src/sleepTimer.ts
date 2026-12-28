// The sleep timer: pauses what plays after a while, or when the video ends.
// One for the whole app, so it goes on from one video to the next, into the
// corner and to Shorts. It is not kept when the app closes.

import { useSyncExternalStore } from "react";

export const SLEEP_MINUTES = [15, 30, 45, 60, 90];
/** How much longer the user can ask for when it is about to end. */
export const MORE_MINUTES = 15;
/** From how many seconds before the end on the user is told. */
const SOON = 30;
/** Over how many of the last seconds the sound fades out. */
const FADE = 10;

export interface SleepTimer {
  /** What was chosen: minutes, the end of the video, or nothing. */
  chosen: number | "end" | null;
  /** Whole minutes left, rounded up; null without a time. */
  minutesLeft: number | null;
  /** Seconds left, once it is about to end. */
  soon: number | null;
  /** It has ended, and nobody has touched the app since: nothing is to start
   * by itself, not even a video that was still on its way. */
  asleep: boolean;
}

const OFF: SleepTimer = { chosen: null, minutesLeft: null, soon: null, asleep: false };
let timer = OFF;
let until = 0;
let ticking: number | undefined;
const watchers = new Set<() => void>();
const pausers = new Set<() => void>();

function show(next: SleepTimer) {
  const same = (Object.keys(next) as (keyof SleepTimer)[]).every((k) => next[k] === timer[k]);
  if (same) return;
  timer = next;
  for (const tell of watchers) tell();
}

/** By the clock, as timers run late in a hidden window and not at all while
 * the computer sleeps. */
function tick() {
  const left = Math.ceil((until - Date.now()) / 1000);
  if (left <= 0) fallAsleep();
  else show({ ...timer, minutesLeft: Math.ceil(left / 60), soon: left <= SOON ? left : null });
}

function runUntil(time: number) {
  until = time;
  window.clearInterval(ticking);
  ticking = window.setInterval(tick, 1000);
  tick();
}

export function setSleepTimer(chosen: SleepTimer["chosen"]) {
  window.clearInterval(ticking);
  show({ ...OFF, chosen });
  if (typeof chosen === "number") runUntil(Date.now() + chosen * 60_000);
}

export const sleepLater = () => runUntil(Math.max(until, Date.now()) + MORE_MINUTES * 60_000);

const TOUCHES = ["pointerdown", "keydown", "wheel"];

function fallAsleep() {
  window.clearInterval(ticking);
  // First, or the sound would come back for a moment.
  for (const pause of pausers) pause();
  show({ ...OFF, asleep: true });
  for (const e of TOUCHES) window.addEventListener(e, wake, { capture: true, passive: true });
}

/** The user is there again. */
export function wake() {
  if (!timer.asleep) return;
  for (const e of TOUCHES) window.removeEventListener(e, wake, { capture: true });
  show(OFF);
}

export const isAsleep = () => timer.asleep;

/** Whether the video that just ended was the last one to play. */
export function sleepAtEnd(): boolean {
  if (timer.chosen === "end") fallAsleep();
  return timer.asleep;
}

/** "The end of the video" was meant for the one left now. */
export function leaveVideo() {
  if (timer.chosen === "end") setSleepTimer(null);
}

/** Calls `pause` when the time is up; returns how to stop that. */
export function onSleep(pause: () => void) {
  pausers.add(pause);
  return () => void pausers.delete(pause);
}

/** How much of the chosen volume is heard: less and less just before the end. */
export const fadeOf = ({ soon }: SleepTimer) => (soon === null ? 1 : Math.min(1, soon / FADE));

function subscribe(tell: () => void) {
  watchers.add(tell);
  return () => void watchers.delete(tell);
}

export const useSleepTimer = () => useSyncExternalStore(subscribe, () => timer);
