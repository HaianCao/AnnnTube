import { useEffect, useRef, useState, type CSSProperties, type RefObject } from "react";
import { fmtDuration } from "../api";
import { useI18n } from "../i18n";

const clock = (sec: number) => fmtDuration(sec) || "0:00";

/** Where a Short is, and dragging to another place in it. Shown once its
 * length is known. */
export function ShortsSeekBar({ videoRef }: { videoRef: RefObject<HTMLVideoElement | null> }) {
  const { t } = useI18n();
  const [time, setTime] = useState(0);
  const [length, setLength] = useState(0);
  // The place under the pointer while dragging; the video goes there once let
  // go, as each place asked of a site takes a while.
  const [dragged, setDragged] = useState<number | null>(null);
  const pressed = useRef(false);

  useEffect(() => {
    const v = videoRef.current;
    if (!v) return;
    const read = () => {
      setTime(v.currentTime);
      setLength(Number.isFinite(v.duration) ? v.duration : 0);
    };
    read();
    const events = ["timeupdate", "durationchange", "loadedmetadata", "seeking"];
    for (const e of events) v.addEventListener(e, read);
    return () => {
      for (const e of events) v.removeEventListener(e, read);
    };
  }, [videoRef]);

  const seek = (to: number) => {
    if (videoRef.current) videoRef.current.currentTime = to;
    setTime(to);
  };
  const letGo = (bar: HTMLInputElement) => {
    pressed.current = false;
    if (dragged !== null) seek(dragged);
    setDragged(null);
    // Up and down go on changing the Short, not the place in it.
    bar.blur();
  };

  if (length <= 0) return null;
  const at = Math.min(dragged ?? time, length);
  return (
    <div
      className="shorts-seek"
      // Dragging along the bar is not a swipe to another Short.
      onTouchStart={(e) => e.stopPropagation()}
      onTouchEnd={(e) => e.stopPropagation()}
    >
      <input
        type="range"
        min={0}
        max={length}
        step="any"
        value={at}
        aria-label={t("player.seek")}
        aria-valuetext={clock(at)}
        style={{ "--at": `${(at / length) * 100}%` } as CSSProperties}
        onPointerDown={() => {
          pressed.current = true;
        }}
        onChange={(e) => {
          const to = Number(e.target.value);
          if (pressed.current) setDragged(to);
          else seek(to);
        }}
        onPointerUp={(e) => letGo(e.currentTarget)}
        onPointerCancel={(e) => letGo(e.currentTarget)}
      />
      <span className="shorts-seek-time">
        {clock(at)} / {clock(length)}
      </span>
    </div>
  );
}
