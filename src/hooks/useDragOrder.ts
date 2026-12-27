import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent as ReactPointerEvent } from "react";

/** How near an edge of the page what is dragged scrolls it, and how fast. */
const EDGE_PX = 70;
const SCROLL_PX = 14;

/** `list` with the one keyed `moved` before the one keyed `before`, or last. */
export function reordered<T>(list: T[], keyOf: (item: T) => string, moved: string, before: string | null): T[] {
  const item = list.find((v) => keyOf(v) === moved);
  if (!item || moved === before) return list;
  const rest = list.filter((v) => v !== item);
  const at = rest.findIndex((v) => keyOf(v) === before);
  rest.splice(at < 0 ? rest.length : at, 0, item);
  return rest;
}

/** Putting what is shown in another order, by mouse, pen, finger or keyboard.
 * A window of the app takes files dropped on it, which leaves it no drag and
 * drop of its own.
 *
 * Each item has its place in `keys` as `data-row`, and in it a button with
 * the props of `grip`. `cards`: they stand side by side, not one per row. */
export function useDragOrder(keys: string[], onMove: (key: string, before: string | null) => void, cards = false) {
  const listRef = useRef<HTMLDivElement>(null);
  /** What is dragged, and the place it would go before. */
  const [drag, setDrag] = useState<{ key: string; gap: number } | null>(null);
  const now = useRef({ keys, onMove });
  now.current = { keys, onMove };
  const stopRef = useRef<() => void>(() => {});
  useEffect(() => () => stopRef.current(), []);

  // Moved by keyboard, an item keeps the focus in its new place.
  const focusRef = useRef<string | null>(null);
  useEffect(() => {
    if (focusRef.current === null) return;
    const at = keys.indexOf(focusRef.current);
    focusRef.current = null;
    listRef.current?.querySelector<HTMLElement>(`[data-row="${at}"] [data-grip]`)?.focus();
  });
  const step = (key: string, by: -1 | 1) => {
    const to = keys.indexOf(key) + by;
    if (to < 0 || to >= keys.length) return;
    focusRef.current = key;
    onMove(key, keys[by < 0 ? to : to + 1] ?? null);
  };

  const start = (e: ReactPointerEvent, key: string) => {
    if (e.button !== 0) return;
    e.preventDefault();
    stopRef.current();
    const page = listRef.current?.closest("main");
    let x = e.clientX;
    let y = e.clientY;
    let gap = now.current.keys.indexOf(key);
    const look = () => {
      // Of a long list only the part near what is visible is built, and each
      // item knows its place.
      const items = [...(listRef.current?.querySelectorAll<HTMLElement>("[data-row]") ?? [])];
      const next = items.find((item) => {
        const box = item.getBoundingClientRect();
        return cards
          ? y < box.top || (y < box.bottom && x < box.left + box.width / 2)
          : y < box.top + box.height / 2;
      });
      const last = items[items.length - 1];
      gap = next ? Number(next.dataset.row) : last ? Number(last.dataset.row) + 1 : 0;
      setDrag({ key, gap });
    };
    const scroll = window.setInterval(() => {
      if (!page) return;
      const box = page.getBoundingClientRect();
      const by = y < box.top + EDGE_PX ? -SCROLL_PX : y > box.bottom - EDGE_PX ? SCROLL_PX : 0;
      if (by === 0) return;
      page.scrollTop += by;
      look();
    }, 16);
    const onPointerMove = (m: PointerEvent) => {
      x = m.clientX;
      y = m.clientY;
      look();
    };
    const stop = () => {
      window.clearInterval(scroll);
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", stop);
      window.removeEventListener("keydown", onKey, true);
      stopRef.current = () => {};
      setDrag(null);
    };
    const onUp = () => {
      stop();
      const all = now.current.keys;
      const from = all.indexOf(key);
      if (from < 0 || gap === from || gap === from + 1) return;
      now.current.onMove(key, all[gap] ?? null);
    };
    const onKey = (k: globalThis.KeyboardEvent) => {
      if (k.key !== "Escape") return;
      k.stopPropagation();
      stop();
    };
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", stop);
    window.addEventListener("keydown", onKey, true);
    stopRef.current = stop;
    setDrag({ key, gap });
  };

  return {
    listRef,
    dragging: drag !== null,
    /** The classes of the item at `i`: dragged, or beside where it would go. */
    classOf: (i: number) =>
      [
        drag?.key === keys[i] && "dragged",
        drag?.gap === i && "drop-before",
        drag?.gap === keys.length && i === keys.length - 1 && "drop-after",
      ]
        .filter(Boolean)
        .join(" "),
    grip: (key: string) => ({
      "data-grip": true,
      onPointerDown: (e: ReactPointerEvent) => start(e, key),
      onClick: (e: MouseEvent) => e.stopPropagation(),
      onKeyDown: (e: KeyboardEvent) => {
        const back = e.key === "ArrowUp" || (cards && e.key === "ArrowLeft");
        if (!back && e.key !== "ArrowDown" && !(cards && e.key === "ArrowRight")) return;
        e.preventDefault();
        step(key, back ? -1 : 1);
      },
    }),
  };
}
