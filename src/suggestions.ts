import type { VideoItem } from "./types";
import { fold, matcher } from "./textMatch";

/** One line under the search box: words to search for, or a video to open. */
export type Suggestion =
  | { kind: "recent" | "online"; key: string; text: string }
  | { kind: "video"; key: string; text: string; video: VideoItem };

const RECENT_ALONE = 8;
const RECENT = 3;
const VIDEOS = 3;
const ALL = 10;

/** Whether `text` is a link, which is opened and not searched for. */
export const isLink = (text: string) => /^\s*(https?:\/\/|www\.)/i.test(text);

/** Whether there is enough of a word to look for: two letters, or one of a
 * script that writes syllables or words with one. */
export const isEnough = (query: string) => {
  const q = query.trim();
  return q.length > 1 || /[^\p{Script=Latin}\p{Script=Cyrillic}\p{Script=Greek}\p{N}\p{P}\p{S}]/u.test(q);
};

/** What to show for `query`: with nothing typed the last searches; else the
 * searches, the words the sources offer and the videos that fit it. */
export function suggestionsFor(query: string, recent: string[], online: string[], videos: VideoItem[]): Suggestion[] {
  if (isLink(query)) return [];
  const words = (kind: "recent" | "online", list: string[]) =>
    list.map((text): Suggestion => ({ kind, key: `${kind}:${text}`, text }));
  if (!query.trim()) return words("recent", recent.slice(0, RECENT_ALONE));

  const fits = matcher(query);
  const typed = query.trim().toLowerCase();
  const searched = recent.filter((r) => fits(r) && r.toLowerCase() !== typed).slice(0, RECENT);
  const known = new Set([typed, ...searched.map((r) => r.toLowerCase())]);
  const offered = online.filter((o) => !known.has(o.toLowerCase()));

  const found: Suggestion[] = [];
  if (isEnough(query)) {
    const start = fold(query.trim());
    // A video that is both in the library and watched online shows once.
    const byTitle = new Map(videos.filter((v) => fits(v.name)).reverse().map((v) => [fold(v.name), v]));
    const fitting = [...byTitle.values()].reverse();
    const first = fitting.filter((v) => fold(v.name).startsWith(start));
    for (const video of [...first, ...fitting.filter((v) => !first.includes(v))].slice(0, VIDEOS)) {
      found.push({ kind: "video", key: `video:${video.mediaKey ?? video.path}`, text: video.name, video });
    }
  }
  const room = ALL - searched.length - found.length;
  return [...words("recent", searched), ...words("online", offered.slice(0, room)), ...found];
}
