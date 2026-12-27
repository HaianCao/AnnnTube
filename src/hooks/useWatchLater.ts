import { useCallback, useEffect, useMemo, useState } from "react";
import { addToPlaylist, listPlaylists, removeFromPlaylist, type SavedVideo } from "../api";
import { useI18n } from "../i18n";
import { sameLinkKey } from "../mediaFormat";
import type { RemoteMediaMeta } from "../types";

/** The list that is always there. */
const LATER = "later";

export interface WatchLater {
  /** The latest added first; `updated_at` is when it was. */
  videos: RemoteMediaMeta[];
  has: (uri: string) => boolean;
  toggle: (video: SavedVideo) => void;
  remove: (uris: string[]) => Promise<void>;
}

/** The videos set aside for later. Read again whenever `changed` is another
 * value: the place reached in them is part of it. */
export function useWatchLater(
  changed: unknown,
  showToast: (message: string) => void,
  showError: (message: string) => void,
): WatchLater {
  const { t } = useI18n();
  const [videos, setVideos] = useState<RemoteMediaMeta[]>([]);
  const reload = useCallback(
    () =>
      listPlaylists()
        .then((lists) => setVideos(lists.find((l) => l.id === LATER)?.videos ?? []))
        .catch(() => undefined),
    [],
  );
  useEffect(() => void reload(), [reload, changed]);
  const kept = useMemo(() => new Set(videos.map((v) => sameLinkKey(v.uri))), [videos]);
  const has = (uri: string) => kept.has(sameLinkKey(uri));
  const change = async (work: Promise<unknown>, said?: string) => {
    try {
      await work;
      if (said) showToast(said);
    } catch (e) {
      showError(String(e));
    }
    await reload();
  };
  return {
    videos,
    has,
    toggle: (video) =>
      void (has(video.uri)
        ? change(removeFromPlaylist(LATER, [video.uri]), t("later.removed"))
        : change(addToPlaylist(LATER, video), t("later.added"))),
    remove: (uris) => change(removeFromPlaylist(LATER, uris)),
  };
}
