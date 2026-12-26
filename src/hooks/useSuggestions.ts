import { useEffect, useMemo, useRef, useState } from "react";
import { searchSuggestions } from "../api";
import { ONLINE_SUGGESTIONS_KEY, onPref, prefOn, RECENT_SEARCHES_KEY } from "../prefs";
import { recentSearches } from "../recentSearches";
import { isEnough, isLink, suggestionsFor } from "../suggestions";
import type { VideoItem } from "../types";

/** The user is still typing until this long after a letter. */
const PAUSE = 200;
const KEPT_ANSWERS = 50;

/** What to show under the search box while it is `open`. `source` is the one
 * to ask for words, null for those watched most, and undefined for none. */
export function useSuggestions(open: boolean, query: string, source: string | null | undefined, videos: VideoItem[]) {
  const [recent, setRecent] = useState(recentSearches);
  useEffect(() => onPref(RECENT_SEARCHES_KEY, () => setRecent(recentSearches())), []);

  const answers = useRef(new Map<string, string[]>());
  // The last answer stays until the next is there: the list does not jump.
  const [online, setOnline] = useState<string[]>([]);
  useEffect(() => {
    const q = query.trim();
    if (!open || source === undefined || !isEnough(q) || isLink(q) || !prefOn(ONLINE_SUGGESTIONS_KEY)) {
      setOnline((had) => (had.length > 0 ? [] : had));
      return;
    }
    const key = `${source ?? ""}\n${q.toLowerCase()}`;
    const known = answers.current.get(key);
    if (known) {
      setOnline(known);
      return;
    }
    let current = true;
    const wait = window.setTimeout(() => {
      if (!navigator.onLine) return setOnline([]);
      void searchSuggestions(q, source)
        .then((words) => {
          if (answers.current.size >= KEPT_ANSWERS) answers.current.clear();
          answers.current.set(key, words);
          return words;
        })
        .catch((): string[] => [])
        .then((words) => current && setOnline(words));
    }, PAUSE);
    return () => {
      current = false;
      window.clearTimeout(wait);
    };
  }, [open, query, source]);

  return useMemo(
    () => (open ? suggestionsFor(query, recent, online, videos) : []),
    [open, query, recent, online, videos],
  );
}
