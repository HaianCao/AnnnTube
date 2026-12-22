import { useEffect, useState } from "react";
import { getCapabilities } from "./api";
import type { Capabilities } from "./types";

const MOBILE_UA_RE = /android|iphone|ipad|ipod/i;

/**
 * Best guess used until the backend answers (and if it fails), so the first
 * render does not flash desktop-only controls on phones and TV boxes.
 */
export function guessCapabilities(userAgent: string): Capabilities {
  const mobile = MOBILE_UA_RE.test(userAgent);
  return {
    os: mobile ? (/android/i.test(userAgent) ? "android" : "ios") : "unknown",
    desktop: !mobile,
    media_tools: !mobile,
    compress: !mobile,
    external_engine: !mobile,
    browser_cookies: !mobile,
    // Not on every desktop: wait for the backend to say so.
    sign_in_window: false,
    reveal_in_folder: !mobile,
    trash: !mobile,
    folder_picker: !mobile,
    drag_drop: !mobile,
    window_controls: !mobile,
  };
}

const currentUA = () => (typeof navigator !== "undefined" ? navigator.userAgent : "");

let cached: Capabilities | null = null;
let pending: Promise<Capabilities> | null = null;

export function loadCapabilities(): Promise<Capabilities> {
  if (cached) return Promise.resolve(cached);
  if (!pending) {
    pending = getCapabilities()
      .catch(() => guessCapabilities(currentUA()))
      .then((c) => {
        cached = c;
        return c;
      });
  }
  return pending;
}

/** Device capabilities; components hide features the device cannot run. */
export function useCapabilities(): Capabilities {
  const [caps, setCaps] = useState<Capabilities>(() => cached ?? guessCapabilities(currentUA()));
  useEffect(() => {
    let alive = true;
    void loadCapabilities().then((c) => {
      if (alive) setCaps(c);
    });
    return () => {
      alive = false;
    };
  }, []);
  return caps;
}
