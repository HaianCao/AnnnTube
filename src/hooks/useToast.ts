import { useEffect, useRef, useState } from "react";

/** A short message at the bottom of the window, gone after `ms` (3 seconds
 * unless told otherwise; failures stay longer, so they can be read). */
export function useToast() {
  const [toast, setToast] = useState("");
  const toastTimer = useRef<number | null>(null);
  const showToast = (msg: string, ms = 3000) => {
    setToast(msg);
    if (toastTimer.current != null) window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => {
      toastTimer.current = null;
      setToast("");
    }, ms);
  };
  useEffect(
    () => () => {
      if (toastTimer.current != null) window.clearTimeout(toastTimer.current);
    },
    [],
  );
  return { toast, showToast };
}
