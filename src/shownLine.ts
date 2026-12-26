// Which of the lines made while a video plays is on screen. A line is shown
// whole and then stays as it is. One that is not complete in time is shown word
// by word instead, from the left, so that what is being read does not move.
import type { SubtitleCue } from "./subtitles";

/** Seconds the rest of a line is waited for. */
const WAIT = 3;
/** Each line stays at least this long, and as long as reading it takes. */
const LEAST = 1;
const READ = 0.05;
/** A line that comes later than this is left out for the next one. */
const LATE = 6;
/** The player went elsewhere. */
const JUMP = 3;

export interface ShownLine {
  start: number;
  text: string;
  /** Shown word by word. */
  flowing: boolean;
  /** Since when it is there, and when that was last looked at. */
  since: number;
  seen: number;
}

/** What to show at `at`, after `shown`. */
export function nextLine(shown: ShownLine | null, cues: SubtitleCue[], at: number): ShownLine | null {
  const before = shown && at >= shown.seen && at < shown.seen + JUMP ? shown : null;
  const old = before && cues.find((c) => c.start === before.start);
  // Words on screen stay, also when the line is cut before them.
  const same = before && old && { ...before, text: before.text.startsWith(old.text) ? before.text : old.text, seen: at };
  if (same && at < same.since + LEAST) return same;
  const ready = cues.filter((c) => c.start <= at && c.start > (old ? old.start : -1) && (!c.open || at >= c.start + WAIT));
  // After another line, the next one, though late; else what is said now.
  const next = old ? ready.find((c) => at < Math.max(c.end, c.start + LATE)) : ready.filter((c) => at <= c.end).pop();
  if (next) return { start: next.start, text: next.text, flowing: next.open === true, since: at, seen: at };
  if (!same || !old) return null;
  const awaited = same.flowing && cues.some((c) => c.open && c.start > old.start && c.start <= at);
  return awaited || at <= Math.max(old.end, same.since + same.text.length * READ) ? same : null;
}
