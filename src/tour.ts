// The guided tour for someone new: what to press, in the order they need it.
// Each step points at a real button and moves on when the user has pressed it,
// so nothing here plays or installs anything by itself.

import type { I18nKey } from "./i18n";

/** What the app is doing, as far as the tour cares. */
export interface TourState {
  view: string;
  /** A source of online videos is installed and on. */
  hasSource: boolean;
  playing: boolean;
  /** What plays is an online video, which can be downloaded. */
  online: boolean;
  shortsOpen: boolean;
  /** The app is the small window, which has no room for the tour. */
  mini: boolean;
}

export interface TourSpot {
  selector: string;
  text: I18nKey;
}

export interface TourStep {
  id: string;
  title: I18nKey;
  /** Where to point: the first one on screen. */
  spots: TourSpot[];
  /** Shown when none of the spots is on screen. */
  text: I18nKey;
  /** The user has done it, or it does not apply. */
  done?: (s: TourState) => boolean;
  /** Only something to read: a "Next" button instead of "Skip this step". */
  read?: boolean;
}

const at = (name: string) => `[data-tour="${name}"]`;
/** The videos of a page, not the grey cards shown while it loads. */
const CARD = ".main .card:not(.skeleton) .thumb-wrap";

export const TOUR: TourStep[] = [
  {
    id: "extensions",
    title: "tour.extTitle",
    spots: [{ selector: at("nav-extensions"), text: "tour.ext" }],
    text: "tour.ext",
    done: (s) => s.hasSource || s.view === "extensions",
  },
  {
    id: "source",
    title: "tour.sourceTitle",
    spots: [
      { selector: at("installing"), text: "tour.installing" },
      { selector: at("install"), text: "tour.install" },
      { selector: at("source"), text: "tour.source" },
    ],
    text: "tour.sourceNone",
    done: (s) => s.hasSource,
  },
  {
    id: "home",
    title: "tour.homeTitle",
    spots: [{ selector: at("nav-home"), text: "tour.home" }],
    text: "tour.home",
    done: (s) => s.playing || s.shortsOpen || s.view === "home",
  },
  {
    id: "watch",
    title: "tour.watchTitle",
    spots: [
      { selector: `${CARD}:not(.short-thumb)`, text: "tour.watch" },
      { selector: ".main .skeleton", text: "tour.watchWait" },
      { selector: at("search"), text: "tour.watchSearch" },
    ],
    text: "tour.watchSearch",
    done: (s) => s.playing || s.shortsOpen,
  },
  {
    id: "picture",
    title: "tour.pictureTitle",
    spots: [{ selector: at("player-settings"), text: "tour.picture" }],
    text: "tour.picture",
    done: (s) => !s.playing,
    read: true,
  },
  {
    id: "mini",
    title: "tour.miniTitle",
    spots: [{ selector: at("mini"), text: "tour.mini" }],
    text: "tour.mini",
    done: (s) => !s.playing || s.mini,
    read: true,
  },
  {
    id: "follow",
    title: "tour.followTitle",
    spots: [
      { selector: at("follow"), text: "tour.follow" },
      // Not every source tells whose the video is.
      { selector: at("nav-following"), text: "tour.followNav" },
    ],
    text: "tour.followNav",
    done: (s) => !s.playing || !s.online,
    read: true,
  },
  {
    id: "later",
    title: "tour.laterTitle",
    spots: [{ selector: at("later"), text: "tour.later" }],
    text: "tour.later",
    done: (s) => !s.playing,
    read: true,
  },
  {
    id: "download",
    title: "tour.downloadTitle",
    spots: [{ selector: at("download"), text: "tour.download" }],
    text: "tour.download",
    done: (s) => !s.playing || !s.online,
    read: true,
  },
  {
    id: "shorts",
    title: "tour.shortsTitle",
    spots: [{ selector: at("nav-shorts"), text: "tour.shorts" }],
    text: "tour.shorts",
    done: (s) => s.shortsOpen || (s.view === "shorts" && !s.playing),
  },
  {
    id: "openShort",
    title: "tour.openShortTitle",
    spots: [{ selector: `${CARD}.short-thumb`, text: "tour.openShort" }],
    text: "tour.openShortWait",
    done: (s) => s.shortsOpen,
  },
  {
    id: "swipe",
    title: "tour.swipeTitle",
    spots: [{ selector: at("shorts-buttons"), text: "tour.swipe" }],
    text: "tour.swipe",
    done: (s) => !s.shortsOpen,
    read: true,
  },
  {
    id: "library",
    title: "tour.libraryTitle",
    spots: [{ selector: at("nav-all"), text: "tour.library" }],
    text: "tour.library",
    done: (s) => s.view === "all" && !s.playing && !s.shortsOpen,
  },
  {
    id: "add",
    title: "tour.addTitle",
    spots: [{ selector: at("add"), text: "tour.add" }],
    text: "tour.add",
    read: true,
  },
  { id: "end", title: "tour.endTitle", spots: [], text: "tour.end", read: true },
];

/** The step to show from `index` on, passing those already done. */
export function currentStep(index: number, state: TourState): number {
  let i = index;
  while (i < TOUR.length - 1 && TOUR[i].done?.(state)) i++;
  return i;
}

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** Where the note goes: beside the thing it is about where there is room, and
 * always inside the window. */
export function noteAt(target: Box, note: { width: number; height: number }, win: { width: number; height: number }) {
  const gap = 16;
  const edge = 12;
  const right = target.left + target.width;
  const bottom = target.top + target.height;
  const keep = (v: number, size: number, room: number) => Math.max(edge, Math.min(v, room - size - edge));
  const midTop = keep(target.top + target.height / 2 - note.height / 2, note.height, win.height);
  const midLeft = keep(target.left + target.width / 2 - note.width / 2, note.width, win.width);
  if (win.width - right >= note.width + gap + edge) return { left: right + gap, top: midTop };
  if (win.height - bottom >= note.height + gap + edge) return { left: midLeft, top: bottom + gap };
  if (target.top >= note.height + gap + edge) return { left: midLeft, top: target.top - gap - note.height };
  if (target.left >= note.width + gap + edge) return { left: target.left - gap - note.width, top: midTop };
  // No room beside it: a corner of the window.
  return { left: win.width - note.width - edge, top: win.height - note.height - edge };
}
