import { useCallback, useEffect, useRef, useState } from "react";

const NOTE_MS = 3000;
/** A failure stays longer, so it can be read. */
const ERROR_MS = 7000;

/** One short message at a time at the bottom of the window. A failure is not
 * covered by what the app has to say of its own accord meanwhile. */
export function useToast() {
  const [toast, setToast] = useState("");
  const timer = useRef<number | null>(null);
  const failing = useRef(false);
  /** The last thing to say once the failure was read. */
  const waiting = useRef("");

  const show = useCallback((msg: string, error = false) => {
    if (timer.current != null) window.clearTimeout(timer.current);
    failing.current = error;
    setToast(msg);
    timer.current = window.setTimeout(() => {
      timer.current = null;
      failing.current = false;
      const next = waiting.current;
      waiting.current = "";
      if (next) show(next);
      else setToast("");
    }, error ? ERROR_MS : NOTE_MS);
  }, []);

  const showToast = useCallback(
    (msg: string) => {
      if (failing.current) waiting.current = msg;
      else show(msg);
    },
    [show],
  );
  const showError = useCallback((msg: string) => show(msg, true), [show]);
  /** What is being done right now, of no use later. One the user just `asked`
   * for takes the place of a failure, which is of something before it. */
  const showWork = useCallback(
    (msg: string, asked: boolean) => {
      if (asked || !failing.current) show(msg);
    },
    [show],
  );

  useEffect(
    () => () => {
      if (timer.current != null) window.clearTimeout(timer.current);
    },
    [],
  );
  return { toast, showToast, showError, showWork };
}
