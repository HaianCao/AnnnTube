import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  addToPlaylist,
  createPlaylist,
  deletePlaylist,
  listPlaylists,
  moveInPlaylist,
  movePlaylist,
  removeFromPlaylist,
  renamePlaylist,
  type SavedVideo,
} from "../api";
import { useI18n } from "../i18n";
import { sameLinkKey } from "../mediaFormat";
import type { Playlist } from "../types";
import { reordered } from "./useDragOrder";

/** The id of Watch Later, the list that is always there. */
export const LATER = "later";

export interface Playlists {
  /** Watch Later, then the user's own in the order they were put. */
  lists: Playlist[];
  nameOf: (list: Playlist) => string;
  /** Whether a video is in the list `id`, or in any when there is none. */
  has: (uri: string, id?: string) => boolean;
  /** Puts a video in a list or takes it out; false when it failed. */
  toggle: (id: string, video: SavedVideo) => Promise<boolean>;
  /** Makes a list, with `video` in it; gives its id, or null when it failed. */
  create: (name: string, video?: SavedVideo) => Promise<string | null>;
  rename: (id: string, name: string) => Promise<void>;
  /** False when it failed. */
  drop: (id: string) => Promise<boolean>;
  /** Out of one list, or out of all of them (null). */
  remove: (id: string | null, uris: string[]) => Promise<void>;
  /** Puts a video before another of the list, or last (null). */
  move: (id: string, uri: string, before: string | null) => Promise<void>;
  /** Puts one of the user's own lists before another, or last (null). */
  moveList: (id: string, before: string | null) => Promise<void>;
}

/** The user's lists of videos. Read again whenever `changed` is another
 * value: the place reached in the videos is part of them. */
export function usePlaylists(changed: unknown, showError: (message: string) => void): Playlists {
  const { t } = useI18n();
  const [lists, setLists] = useState<Playlist[]>([]);
  /** Changes on their way, done one after another. */
  const waiting = useRef(0);
  const last = useRef<Promise<unknown>>(Promise.resolve());
  const asked = useRef(0);
  const reload = useCallback(() => {
    const ask = ++asked.current;
    return listPlaylists()
      .then((found) => {
        // What was read before a change would undo it on screen.
        if (ask === asked.current && waiting.current === 0) setLists(found);
      })
      .catch(() => undefined);
  }, []);
  useEffect(() => void reload(), [reload, changed]);
  const kept = useMemo(
    () => new Map(lists.map((l) => [l.id, new Set(l.videos.map((v) => sameLinkKey(v.uri)))])),
    [lists],
  );
  const has = (uri: string, id?: string) => {
    const link = sameLinkKey(uri);
    return id === undefined ? [...kept.values()].some((s) => s.has(link)) : !!kept.get(id)?.has(link);
  };
  /** Null when it failed. */
  const change = async <T>(work: () => Promise<T>): Promise<T | null> => {
    waiting.current++;
    const done = last.current.then(work);
    last.current = done.catch(() => undefined);
    try {
      return await done;
    } catch (e) {
      showError(String(e));
      return null;
    } finally {
      waiting.current--;
      if (waiting.current === 0) await reload();
    }
  };
  const done = async (work: () => Promise<void>) => (await change(() => work().then(() => true))) === true;
  return {
    lists,
    nameOf: (list) => (list.id === LATER ? t("nav.later") : list.name),
    has,
    toggle: async (id, video) => {
      const on = has(video.uri, id);
      return done(() => (on ? removeFromPlaylist(id, [video.uri]) : addToPlaylist(id, video)));
    },
    create: (name, video) => change(() => createPlaylist(name, video ?? null)),
    rename: async (id, name) => void (await done(() => renamePlaylist(id, name))),
    drop: (id) => done(() => deletePlaylist(id)),
    remove: async (id, uris) => void (await done(() => removeFromPlaylist(id, uris))),
    move: async (id, uri, before) => {
      // Shown in its new place at once.
      setLists((all) => all.map((l) => (l.id === id ? { ...l, videos: reordered(l.videos, (v) => v.uri, uri, before) } : l)));
      await done(() => moveInPlaylist(id, uri, before));
    },
    moveList: async (id, before) => {
      setLists((all) => reordered(all, (l) => l.id, id, before));
      await done(() => movePlaylist(id, before));
    },
  };
}
