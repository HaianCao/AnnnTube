// Lines made while a video plays: whole ones, or word by word when they are late.
import { expect, it } from "vitest";
import { nextLine, type ShownLine } from "../shownLine";
import type { SubtitleCue } from "../subtitles";

const cue = (start: number, end: number, text: string, open = false): SubtitleCue => ({ start, end, text, ...(open && { open }) });

/** What is seen from `from` to `to`, each change with its time. */
function watch(from: number, to: number, cuesAt: (at: number) => SubtitleCue[]) {
  let shown: ShownLine | null = null;
  const seen: [number, string, boolean?][] = [];
  for (let i = Math.round(from * 4); i <= to * 4; i++) {
    shown = nextLine(shown, cuesAt(i / 4), i / 4);
    const [, text, flowing] = seen[seen.length - 1] ?? [0, "", false];
    if ((shown?.text ?? "") !== text || (shown?.flowing ?? false) !== (flowing ?? false)) seen.push([i / 4, shown?.text ?? "", shown?.flowing ?? false]);
  }
  return seen;
}

it("shows lines that are ready in their time", () => {
  const cues = [cue(1, 3, "một"), cue(3, 5, "hai"), cue(8, 9.5, "ba")];
  expect(watch(0, 11, () => cues)).toEqual([[1, "một", false], [3, "hai", false], [5.25, "", false], [8, "ba", false], [9.75, "", false]]);
});

it("waits for the whole line, but not for long", () => {
  // Complete after two seconds.
  expect(watch(0, 4, (at) => (at < 1 ? [] : at < 3 ? [cue(1, 3, "nửa", true)] : [cue(1, 5, "nửa câu")]))).toEqual([[3, "nửa câu", false]]);
  // Not complete after three: word by word, and so until its end.
  const slow = (at: number) => (at < 1 ? [] : at < 5 ? [cue(1, at + 2, `chữ ${Math.floor(at)}`, true)] : [cue(1, 7, "chữ xong")]);
  expect(watch(0, 6, slow)).toEqual([[4, "chữ 4", true], [5, "chữ xong", true]]);
});

it("takes back no word when a long line is cut", () => {
  const cues = (at: number) =>
    at < 5 ? [cue(1, at + 2, "một câu dài và cứ", true)] : [cue(1, 5, "một câu dài"), at < 7 ? cue(4.5, at + 2, "và cứ dài", true) : cue(4.5, 9, "và cứ dài mãi.")];
  expect(watch(1, 8, cues)).toEqual([[4, "một câu dài và cứ", true], [7, "và cứ dài mãi.", false]]);
});

it("gives each line time to be read, also when two come at once", () => {
  const cues = (at: number) => (at < 4 ? [] : [cue(2, 2.5, "một"), cue(2.5, 3, "hai"), cue(3, 6, "ba")]);
  const seen = watch(0, 8, (at) => [cue(1, 4, "đầu"), ...cues(at)]);
  expect(seen.map(([at, text]) => [at, text])).toEqual([[1, "đầu"], [4, "một"], [5, "hai"], [6, "ba"], [7, ""]]);
});

it("goes to what is said now after a jump, and forgets lines made anew", () => {
  const cues = [cue(1, 30, "một"), cue(30, 32, "hai"), cue(60, 62, "ba")];
  const first = nextLine(null, cues, 2);
  expect(first?.text).toBe("một");
  expect(nextLine(first, cues, 60.5)?.text).toBe("ba");
  expect(nextLine(nextLine(first, cues, 60.5), cues, 2)?.text).toBe("một");
  expect(nextLine(first, [cue(1.5, 4, "mới")], 2.2)?.text).toBe("mới");
});
