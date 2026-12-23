import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useI18n, type I18nKey } from "../i18n";
import { currentStep, noteAt, TOUR, type Box, type TourState } from "../tour";
import { CloseIcon } from "./Icons";

interface Spot {
  text: I18nKey;
  /** The name of what it points at, for the text. */
  name: string;
  box: Box | null;
}

const PAD = 6;

/** The first of the step's spots that is on screen. */
function findSpot(index: number): { el: HTMLElement | null; text: I18nKey } {
  const step = TOUR[index];
  for (const spot of step.spots) {
    for (const el of document.querySelectorAll<HTMLElement>(spot.selector)) {
      if (el.getClientRects().length > 0) return { el, text: spot.text };
    }
  }
  return { el: null, text: step.text };
}

/** Points at one button after another and says what it is for. The app stays
 * usable underneath: the user presses the real buttons. */
export function Tour({ state, onEnd }: { state: TourState; onEnd: () => void }) {
  const { t } = useI18n();
  const [from, setFrom] = useState(0);
  const index = currentStep(from, state);
  const step = TOUR[index];
  const last = index === TOUR.length - 1;
  const [spot, setSpot] = useState<Spot>({ text: step.text, name: "", box: null });
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  const noteRef = useRef<HTMLDivElement>(null);

  // Never back to a step that was passed, e.g. when a source is turned off.
  useEffect(() => setFrom((n) => Math.max(n, index)), [index]);

  // The page moves and changes under it, so it is looked at again and again.
  useEffect(() => {
    let shown: HTMLElement | null = null;
    let before = "";
    const look = () => {
      const { el, text } = findSpot(index);
      if (el && el !== shown) el.scrollIntoView({ block: "nearest" });
      shown = el;
      const r = el?.getBoundingClientRect();
      const box = r
        ? { left: r.left - PAD, top: r.top - PAD, width: r.width + PAD * 2, height: r.height + PAD * 2 }
        : null;
      const next = { text, name: el?.dataset.tourName ?? "", box };
      const key = JSON.stringify(next);
      if (key === before) return;
      before = key;
      setSpot(next);
    };
    look();
    const timer = window.setInterval(look, 150);
    window.addEventListener("resize", look);
    window.addEventListener("scroll", look, true);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("resize", look);
      window.removeEventListener("scroll", look, true);
    };
  }, [index]);

  useLayoutEffect(() => {
    const note = noteRef.current;
    if (!note) return;
    const size = { width: note.offsetWidth, height: note.offsetHeight };
    const win = { width: window.innerWidth, height: window.innerHeight };
    setPos(
      spot.box
        ? noteAt(spot.box, size, win)
        : last
          ? { left: (win.width - size.width) / 2, top: (win.height - size.height) / 2 }
          : { left: win.width - size.width - 12, top: win.height - size.height - 12 },
    );
  }, [spot, last, state.mini]);

  // The player hides its buttons; the steps about them need to show them.
  const showControls = step.id === "picture" || step.id === "mini";
  useEffect(() => {
    document.documentElement.classList.toggle("tour-controls", showControls);
    return () => document.documentElement.classList.remove("tour-controls");
  }, [showControls]);

  // Kept, not removed: it goes on where it was once the window is big again.
  if (state.mini) return null;
  return (
    <div className="tour">
      {spot.box ? <div className="tour-spot" style={spot.box} /> : last && <div className="tour-dim" />}
      <div
        ref={noteRef}
        className="tour-note"
        role="dialog"
        aria-label={t(step.title)}
        style={pos ?? { left: 0, top: 0, visibility: "hidden" }}
      >
        <div className="tour-bar" aria-hidden="true">
          <i style={{ width: `${((index + 1) / TOUR.length) * 100}%` }} />
        </div>
        <button className="tour-close" onClick={onEnd} title={t("tour.quit")} aria-label={t("tour.quit")}>
          <CloseIcon size={14} />
        </button>
        <div aria-live="polite">
          <h4>{t(step.title)}</h4>
          <p>{t(spot.text, { name: spot.name })}</p>
        </div>
        <div className="tour-actions">
          {last ? (
            <button className="btn accent" onClick={onEnd}>{t("tour.finish")}</button>
          ) : (
            <button className={step.read ? "btn accent" : "btn"} onClick={() => setFrom(index + 1)}>
              {t(step.read ? "tour.next" : "tour.skip")}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
