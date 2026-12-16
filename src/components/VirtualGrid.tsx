import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";

/**
 * How far beyond the visible part of the scroll area rows stay built: about
 * three card rows above and below. Rows further away are replaced by empty
 * space of the same height, so their images leave memory and the number of
 * images in the page stays bounded however far or fast the user scrolls.
 */
const KEEP_MARGIN_PX = 1000;

type Watch = (near: boolean) => void;

/** One IntersectionObserver per scroll area, shared by all its rows. */
const observers = new WeakMap<Element, { io: IntersectionObserver; watchers: Map<Element, Watch> }>();

function watchRow(el: Element, onChange: Watch): () => void {
  // Rows live in the app's scroll area (<main>); without one, the viewport.
  const root = el.closest("main");
  const key = root ?? document.documentElement;
  let entry = observers.get(key);
  if (!entry) {
    const watchers = new Map<Element, Watch>();
    const io = new IntersectionObserver(
      (records) => {
        for (const r of records) watchers.get(r.target)?.(r.isIntersecting);
      },
      { root, rootMargin: `${KEEP_MARGIN_PX}px 0px` },
    );
    entry = { io, watchers };
    observers.set(key, entry);
  }
  const { io, watchers } = entry;
  watchers.set(el, onChange);
  io.observe(el);
  return () => {
    io.unobserve(el);
    watchers.delete(el);
  };
}

/** Whether `el` is within the kept band around the visible part of its scroll area. */
function isNear(el: Element): boolean {
  const root = el.closest("main");
  const box = root ? root.getBoundingClientRect() : { top: 0, bottom: window.innerHeight };
  const r = el.getBoundingClientRect();
  return r.bottom > box.top - KEEP_MARGIN_PX && r.top < box.bottom + KEEP_MARGIN_PX;
}

/** Splits items into rows of `cols`. */
export function chunkRows<T>(items: T[], cols: number): T[][] {
  const n = Math.max(1, Math.floor(cols));
  const rows: T[][] = [];
  for (let i = 0; i < items.length; i += n) rows.push(items.slice(i, i + n));
  return rows;
}

interface RowProps {
  /** Height to hold before the row was ever measured. */
  estimate: number;
  onMeasure: (h: number) => void;
  className?: string;
  cols: number;
  children: ReactNode;
}

function LazyRow({ estimate, onMeasure, className, cols, children }: RowProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState(false);
  const height = useRef(0);

  // Decide before the first paint, so rows on screen never flash empty; the
  // observer takes over from there.
  useLayoutEffect(() => {
    const el = ref.current;
    if (el && isNear(el)) setNear(true);
  }, []);

  useEffect(() => {
    const el = ref.current;
    return el ? watchRow(el, setNear) : undefined;
  }, []);

  // Remember the built height, so the empty space that replaces the row
  // later is exactly as tall and the page does not jump.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!near || !el) return;
    const measure = () => {
      const h = el.getBoundingClientRect().height;
      if (h > 0) {
        height.current = h;
        onMeasure(h);
      }
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [near, onMeasure]);

  return (
    <div
      ref={ref}
      className={near ? className : undefined}
      style={
        near
          ? { gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))` }
          : { height: height.current || estimate }
      }
    >
      {near ? children : null}
    </div>
  );
}

interface Props<T> {
  items: T[];
  cols: number;
  /** Must return an element with its own key. */
  render: (item: T, index: number) => ReactNode;
  /** Classes of each row's grid, e.g. "grid" or "grid shorts-grid". */
  className?: string;
  style?: CSSProperties;
  /** Row height to assume before any row was measured. */
  estimateRowHeight?: number;
}

/**
 * A card grid that builds only the rows near the visible part of the page.
 * Looks the same as `<div className="grid">` with `cols` columns.
 */
export function VirtualGrid<T>({ items, cols, render, className = "grid", style, estimateRowHeight = 300 }: Props<T>) {
  const [rowHeight, setRowHeight] = useState(0);
  const onMeasure = useRef((h: number) => {
    setRowHeight((prev) => (Math.abs(prev - h) < 1 ? prev : h));
  }).current;
  const rows = chunkRows(items, cols);
  const n = Math.max(1, Math.floor(cols));
  return (
    <div className="vgrid" style={style}>
      {rows.map((row, r) => (
        <LazyRow
          // Keyed by position: a row's height stays valid while columns do.
          key={`${n}:${r}`}
          estimate={rowHeight || estimateRowHeight}
          onMeasure={onMeasure}
          className={className}
          cols={n}
        >
          {row.map((item, i) => render(item, r * n + i))}
        </LazyRow>
      ))}
    </div>
  );
}
