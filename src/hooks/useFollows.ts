import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useMemo, useState } from "react";
import {
  checkFollows,
  followCollection,
  listFollows,
  markFollowsSeen,
  unfollowCollection,
  type FollowProgress,
} from "../api";
import { useI18n } from "../i18n";
import { sameLinkKey } from "../mediaFormat";
import type { CollectionKind, FollowFeed } from "../types";

/** After the app opened, once Home has what it asks the sources for. */
const FIRST_LOOK_MS = 30_000;
/** How often to see whether some are due; the core knows which are. */
const LOOK_EVERY_MS = 30 * 60 * 1000;

const NOTHING: FollowFeed = { follows: [], items: [], as_of: 0 };

export interface Follows {
  feed: FollowFeed;
  /** Links of the videos that are new on this visit of the page. */
  fresh: Set<string>;
  /** How many new videos wait, while the page is not open. */
  waiting: number;
  /** A look for new videos under way. */
  progress: { done: number; total: number } | null;
  has: (url: string) => boolean;
  toggle: (url: string, kind: CollectionKind | null, title: string, thumbnail?: string | null) => void;
  /** Looks at all of them now. */
  refresh: () => void;
  /** Reads again what is kept of them. */
  reload: () => Promise<void>;
}

/** What the user follows and the new videos there. `open`: their page is in
 * view, so what is new has been seen; it stays marked until it is left. */
export function useFollows(
  open: boolean,
  changed: unknown,
  showToast: (message: string) => void,
  showError: (message: string) => void,
): Follows {
  const { t } = useI18n();
  const [feed, setFeed] = useState<FollowFeed>(NOTHING);
  const [fresh, setFresh] = useState<Set<string>>(new Set());
  const [progress, setProgress] = useState<Follows["progress"]>(null);

  const reload = useCallback(
    () =>
      listFollows()
        .then(setFeed)
        .catch(() => undefined),
    [],
  );
  useEffect(() => void reload(), [reload, changed]);

  const look = useCallback(
    async (byHand: boolean) => {
      if (!navigator.onLine) return;
      try {
        // Not when another look is under way: that one tells when it is done.
        if (await checkFollows(byHand)) setProgress(null);
      } catch {
        setProgress(null);
      }
      await reload();
    },
    [reload],
  );

  useEffect(() => {
    let timer = 0;
    const unlisten = listen<FollowProgress>("follows://update", ({ payload: { done, total, changed: more } }) => {
      setProgress(done < total ? { done, total } : null);
      // Several may answer at once: shown together.
      if (more && !timer) {
        timer = window.setTimeout(() => {
          timer = 0;
          void reload();
        }, 1000);
      }
    });
    const first = window.setTimeout(() => void look(false), FIRST_LOOK_MS);
    const every = window.setInterval(() => void look(false), LOOK_EVERY_MS);
    return () => {
      window.clearTimeout(timer);
      window.clearTimeout(first);
      window.clearInterval(every);
      void unlisten.then((stop) => stop());
    };
  }, [look, reload]);

  useEffect(() => {
    if (!open) {
      setFresh((f) => (f.size > 0 ? new Set() : f));
      return;
    }
    const links = feed.items.filter((i) => i.is_new).map((i) => i.webpage_url);
    if (links.length === 0) return;
    setFresh((f) => new Set([...f, ...links]));
    setFeed((f) => ({
      ...f,
      follows: f.follows.map((x) => ({ ...x, fresh: 0 })),
      items: f.items.map((i) => ({ ...i, is_new: false })),
    }));
    void markFollowsSeen(feed.as_of).catch(() => undefined);
  }, [open, feed]);

  const followed = useMemo(() => new Set(feed.follows.map((f) => sameLinkKey(f.url))), [feed.follows]);
  const has = (url: string) => followed.has(sameLinkKey(url));

  const toggle = async (url: string, kind: CollectionKind | null, title: string, thumbnail?: string | null) => {
    const on = has(url);
    try {
      await (on ? unfollowCollection(url) : followCollection(url, kind, title, thumbnail ?? null));
      showToast(t(on ? "follow.unfollowed" : "follow.followed", { name: title }));
    } catch (e) {
      showError(String(e));
    }
    await reload();
    if (!on) await look(false);
  };

  return {
    feed,
    fresh,
    waiting: open ? 0 : feed.follows.reduce((n, f) => n + f.fresh, 0),
    progress,
    has,
    toggle: (...args) => void toggle(...args),
    refresh: () => void look(true),
    reload,
  };
}
