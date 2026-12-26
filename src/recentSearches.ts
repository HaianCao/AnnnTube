// What the user searched for, newest first. It stays on this computer.
import { KEEP_SEARCHES_KEY, prefOn, RECENT_SEARCHES_KEY, setPref } from "./prefs";

const MOST = 50;

export function recentSearches(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(RECENT_SEARCHES_KEY) ?? "[]");
    return Array.isArray(saved) ? saved.filter((s) => typeof s === "string") : [];
  } catch {
    return [];
  }
}

const save = (list: string[]) => setPref(RECENT_SEARCHES_KEY, JSON.stringify(list.slice(0, MOST)));

/** Puts `query` first, unless the user does not want searches kept. */
export function rememberSearch(query: string): void {
  if (!prefOn(KEEP_SEARCHES_KEY)) return;
  const q = query.trim();
  // The same words typed without accents are another search, so both stay.
  if (q) save([q, ...recentSearches().filter((s) => s.toLowerCase() !== q.toLowerCase())]);
}

export const forgetSearch = (query: string) => save(recentSearches().filter((s) => s !== query));
export const forgetSearches = () => save([]);
