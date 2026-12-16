import { useLayoutEffect, useRef, useState } from "react";

/**
 * One-line card title. When it does not fit, the end fades out, and hovering the
 * card scrolls the text so the rest can be read (see `.card-title` in styles.css).
 */
export function CardTitle({ text }: { text: string }) {
  const boxRef = useRef<HTMLDivElement>(null);
  const textRef = useRef<HTMLSpanElement>(null);
  const [shift, setShift] = useState(0);

  useLayoutEffect(() => {
    const box = boxRef.current;
    const inner = textRef.current;
    if (!box || !inner) return;
    const measure = () => setShift(Math.max(0, Math.ceil(inner.scrollWidth - box.clientWidth)));
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(box);
    return () => ro.disconnect();
  }, [text]);

  const overflowing = shift > 1;
  // About 45 px per second, so long titles do not rush past.
  const secs = Math.min(14, Math.max(2.5, shift / 45));
  return (
    <div
      ref={boxRef}
      className={`card-title${overflowing ? " overflowing" : ""}`}
      title={text}
      style={
        overflowing
          ? ({ "--marquee-shift": `-${shift}px`, "--marquee-dur": `${secs}s` } as React.CSSProperties)
          : undefined
      }
    >
      <span ref={textRef} className="card-title-text">
        {text}
      </span>
    </div>
  );
}
