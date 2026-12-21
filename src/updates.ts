import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { checkAppUpdate, fmtDuration, type UpdateInfo } from "./api";

const CACHE_KEY = "annntube_update";
/** How often a running app looks for a new release. */
const CHECK_EVERY_MS = 6 * 60 * 60 * 1000;
/** Wait after start so the check does not compete with the first screen. */
const FIRST_CHECK_DELAY_MS = 4000;

/** Notes in the UI language, else English, else Vietnamese, else any. */
export function pickNotes(notes: Record<string, string[]> | undefined, lang: string): string[] {
  if (!notes) return [];
  for (const code of [lang, "en", "vi"]) {
    const list = notes[code];
    if (list && list.length) return list;
  }
  return Object.values(notes).find((l) => l && l.length) ?? [];
}

export function formatBytes(n: number | null | undefined): string {
  if (!n || n <= 0) return "";
  if (n < 1024 * 1024) return `${Math.max(1, Math.round(n / 1024))} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

/** A video download's progress line: "312.0 MB / 812.0 MB · 2.1 MB/s · 3:58 left",
 * with only the parts the download reported. */
export function downloadAmount(
  d: { downloaded?: number | null; total?: number | null; speed?: number | null; eta?: number | null },
  etaText: (clock: string) => string,
): string {
  const done = formatBytes(d.downloaded);
  const total = formatBytes(d.total);
  const size = done && total ? `${done} / ${total}` : done || (total ? `~ ${total}` : "");
  const speed = d.speed ? `${formatBytes(d.speed)}/s` : "";
  const eta = d.eta != null && d.eta > 0 ? etaText(fmtDuration(d.eta)) : "";
  return [size, speed, eta].filter(Boolean).join(" · ");
}

export function progressPercent(received: number, total: number | null | undefined): number | null {
  if (!total || total <= 0) return null;
  return Math.min(100, Math.max(0, Math.round((received / total) * 100)));
}

/**
 * The last known update, kept so a required update still blocks the app when
 * it starts offline. Dropped once the app is on another version than the one
 * it was checked from (the update was installed).
 */
export function usableCachedUpdate(cached: UpdateInfo | null, current: string): UpdateInfo | null {
  if (!cached || !cached.available || cached.current !== current) return null;
  return cached;
}

function loadCache(): UpdateInfo | null {
  try {
    const raw = localStorage.getItem(CACHE_KEY);
    return raw ? (JSON.parse(raw) as UpdateInfo) : null;
  } catch {
    return null;
  }
}

function saveCache(info: UpdateInfo) {
  try {
    if (info.available) localStorage.setItem(CACHE_KEY, JSON.stringify(info));
    else localStorage.removeItem(CACHE_KEY);
  } catch {
    /* storage full or blocked: the next check finds it again */
  }
}

/**
 * Looks for a new release shortly after start, whenever the network comes
 * back, and every few hours. A failed check (offline, manifest not published)
 * keeps what was known before.
 */
export function useAppUpdate(): UpdateInfo | null {
  const [info, setInfo] = useState<UpdateInfo | null>(null);

  useEffect(() => {
    let alive = true;
    void getVersion()
      .then((current) => {
        const cached = usableCachedUpdate(loadCache(), current);
        if (alive && cached) setInfo((prev) => prev ?? cached);
      })
      .catch(() => undefined);

    let running = false;
    const check = async () => {
      if (running || !navigator.onLine) return;
      running = true;
      try {
        const next = await checkAppUpdate();
        if (!alive) return;
        saveCache(next);
        setInfo(next.available ? next : null);
      } catch {
        /* offline or nothing published: keep the last answer */
      } finally {
        running = false;
      }
    };
    const first = window.setTimeout(() => void check(), FIRST_CHECK_DELAY_MS);
    const timer = window.setInterval(() => void check(), CHECK_EVERY_MS);
    const onOnline = () => void check();
    window.addEventListener("online", onOnline);
    return () => {
      alive = false;
      window.clearTimeout(first);
      window.clearInterval(timer);
      window.removeEventListener("online", onOnline);
    };
  }, []);

  return info;
}
