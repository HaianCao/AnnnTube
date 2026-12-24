import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useI18n, type I18nKey } from "../i18n";
import { currentStep, noteAt, Pace, TOUR, type Box, type TourState } from "../tour";
import { CloseIcon } from "./Icons";

interface Note {
  /** The step it belongs to, in `TOUR`. */
  index: number;
  text: I18nKey;
  /** The name of what it points at, for the text. */
  name: string;
  box: Box | null;
}

const PAD = 6;
const LOOK_MS = 100;

/** The first of the step's spots that is on screen. */
function findSpot(index: number): { el: HTMLElement | null; spot: number } {
  const { spots } = TOUR[index];
  for (const [spot, { selector }] of spots.entries()) {
    for (const el of document.querySelectorAll<HTMLElement>(selector)) {
      if (el.getClientRects().length > 0) return { el, spot };
    }
  }
  return { el: null, spot: spots.length };
}

/** Points at one button after another and says what it is for. The app stays
 * usable underneath: the user presses the real buttons. */
export function Tour({ state, onEnd }: { state: TourState; onEnd: () => void }) {
  const { t } = useI18n();
  /** What is on screen: title, text and place always belong together. */
  const [note, setNote] = useState<Note | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  const noteRef = useRef<HTMLDivElement>(null);
  const stateRef = useRef(state);
  stateRef.current = state;
  const lookRef = useRef<() => void>(() => undefined);
  /** Never back to a step that was passed, e.g. when a source is turned off. */
  const fromRef = useRef(0);
  const [pace] = useState(() => new Pace());

  // The page moves and changes under it, so it is looked at again and again.
  useEffect(() => {
    let pointed: HTMLElement | null = null;
    let before = "";
    const put = (next: Note | null) => {
      const key = JSON.stringify(next);
      if (key === before) return;
      before = key;
      setNote(next);
    };
    const look = () => {
      const index = currentStep(fromRef.current, stateRef.current);
      const { el, spot } = findSpot(index);
      const what = pace.look(index, spot, performance.now());
      if (what === "hide") put(null);
      if (what !== "show") return;
      fromRef.current = index;
      if (el && el !== pointed) el.scrollIntoView?.({ block: "nearest" });
      pointed = el;
      const r = el?.getBoundingClientRect();
      put({
        index,
        text: TOUR[index].spots[spot]?.text ?? TOUR[index].text,
        name: el?.dataset.tourName ?? "",
        box: r
          ? { left: r.left - PAD, top: r.top - PAD, width: r.width + PAD * 2, height: r.height + PAD * 2 }
          : null,
      });
    };
    lookRef.current = look;
    look();
    const timer = window.setInterval(look, LOOK_MS);
    window.addEventListener("resize", look);
    window.addEventListener("scroll", look, true);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("resize", look);
      window.removeEventListener("scroll", look, true);
    };
  }, [pace]);

  const last = note?.index === TOUR.length - 1;
  useLayoutEffect(() => {
    const el = noteRef.current;
    if (!note || !el) {
      setPos(null);
      return;
    }
    const size = { width: el.offsetWidth, height: el.offsetHeight };
    const win = { width: window.innerWidth, height: window.innerHeight };
    setPos(
      note.box
        ? noteAt(note.box, size, win)
        : last
          ? { left: (win.width - size.width) / 2, top: (win.height - size.height) / 2 }
          : { left: win.width - size.width - 12, top: win.height - size.height - 12 },
    );
  }, [note, last, state.mini]);

  const step = note && TOUR[note.index];
  // The player hides its buttons; the steps about them need to show them.
  const showControls = step?.id === "picture" || step?.id === "mini";
  useEffect(() => {
    document.documentElement.classList.toggle("tour-controls", showControls);
    return () => document.documentElement.classList.remove("tour-controls");
  }, [showControls]);

  // Kept, not removed: it goes on where it was once the window is big again.
  if (state.mini || !note || !step) return null;
  return (
    <div className="tour">
      {note.box ? <div className="tour-spot" style={note.box} /> : last && <div className="tour-dim" />}
      <div
        ref={noteRef}
        className="tour-note"
        role="dialog"
        aria-label={t(step.title)}
        style={pos ?? { left: 0, top: 0, visibility: "hidden" }}
      >
        <div className="tour-bar" aria-hidden="true">
          <i style={{ width: `${((note.index + 1) / TOUR.length) * 100}%` }} />
        </div>
        <button className="tour-close" onClick={onEnd} title={t("tour.quit")} aria-label={t("tour.quit")}>
          <CloseIcon size={14} />
        </button>
        <div aria-live="polite">
          <h4>{t(step.title)}</h4>
          <p>{t(note.text, { name: note.name })}</p>
        </div>
        <div className="tour-actions">
          {last ? (
            <button className="btn accent" onClick={onEnd}>{t("tour.finish")}</button>
          ) : (
            <button
              className={step.read ? "btn accent" : "btn"}
              onClick={() => {
                fromRef.current = note.index + 1;
                pace.press();
                lookRef.current();
              }}
            >
              {t(step.read ? "tour.next" : "tour.skip")}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
