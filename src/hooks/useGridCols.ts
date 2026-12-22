import { useEffect, useState, type RefObject } from "react";

/** How many video and Shorts cards fit across the element. */
export function useGridCols(ref: RefObject<HTMLElement | null>) {
  const [gridCols, setGridCols] = useState<{ video: number; short: number }>({ video: 4, short: 5 });
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const calc = () => {
      const style = window.getComputedStyle(el);
      const pad = parseFloat(style.paddingLeft || "24") + parseFloat(style.paddingRight || "24");
      const inner = Math.max(240, el.clientWidth - pad);
      const gap = window.innerWidth <= 720 ? 14 : 18;
      const vMin = window.innerWidth <= 500 ? inner : window.innerWidth <= 720 ? 170 : 252;
      const sMin = 150;
      const vCols = Math.max(1, Math.floor((inner + gap) / (vMin + gap)));
      const sCols = Math.max(2, Math.floor((inner + gap) / (sMin + gap)));
      setGridCols((prev) => (prev.video === vCols && prev.short === sCols ? prev : { video: vCols, short: sCols }));
    };
    calc();
    const ro = new ResizeObserver(calc);
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return gridCols;
}
