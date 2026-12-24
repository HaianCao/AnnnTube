import { describe, expect, it } from "vitest";
import { currentStep, noteAt, Pace, TOUR, type TourState } from "../tour";

const start: TourState = { view: "home", hasSource: false, playing: false, online: false, shortsOpen: false, mini: false };
const id = (index: number, s: Partial<TourState>) => TOUR[currentStep(index, { ...start, ...s })].id;
const from = (step: string) => TOUR.findIndex((s) => s.id === step);

describe("the guided tour", () => {
  it("follows what the user does", () => {
    expect(id(0, {})).toBe("extensions");
    expect(id(0, { view: "extensions" })).toBe("source");
    expect(id(1, { view: "extensions", hasSource: true })).toBe("home");
    expect(id(2, { hasSource: true })).toBe("watch");
    expect(id(3, { hasSource: true, playing: true, online: true })).toBe("picture");
  });

  it("passes what does not apply", () => {
    // A source is there already.
    expect(id(0, { hasSource: true })).toBe("watch");
    // A file of the user's own is not downloaded.
    expect(id(from("download"), { playing: true })).toBe("shorts");
    // Nor has it a channel to follow, but it can be watched later.
    expect(id(from("follow"), { playing: true })).toBe("later");
    // The player was closed before its steps were read.
    expect(id(from("picture"), { hasSource: true })).toBe("shorts");
    // The small window was tried instead of read about.
    expect(id(from("mini"), { playing: true, online: true, mini: true })).toBe("follow");
    // A Short was opened from Home instead of a video.
    expect(id(from("watch"), { shortsOpen: true })).toBe("swipe");
  });

  it("always ends", () => {
    expect(id(TOUR.length - 1, {})).toBe("end");
    for (const s of TOUR) if (!s.read) expect(s.done, s.id).toBeTruthy();
  });

  it("points only at things the app has", () => {
    const files = import.meta.glob<string>("../components/*.tsx", { query: "?raw", import: "default", eager: true });
    const code = Object.values(files).join("\n");
    const names = TOUR.flatMap((s) => s.spots).flatMap((s) => s.selector.match(/data-tour="([^"]+)"/)?.[1] ?? []);
    expect(names.length).toBeGreaterThan(8);
    // The sidebar's are made from its pages' names.
    for (const n of names) expect(code, n).toContain(`"${n.replace(/^nav-/, "")}"`);
  });

  /** What is shown over time: `spots` says which spot of the step is on screen
   * from when on. */
  const play = (pace: Pace, step: string, spots: [number, number][], start: number, end: number) => {
    const seen: string[] = [];
    for (let now = start; now <= end; now += 50) {
      const spot = spots.filter(([at]) => at <= now).pop()![1];
      const what = pace.look(from(step), spot, now);
      const s = what === "show" ? `${step} ${spot}` : what;
      if (seen[seen.length - 1] !== s) seen.push(s);
    }
    return seen;
  };

  it("waits for the videos instead of pointing at the search box first", () => {
    const pace = new Pace();
    play(pace, "home", [[0, 0]], 0, 500);
    // The search box is there at once, the first video 600 ms later.
    expect(play(pace, "watch", [[550, 2], [1150, 0]], 550, 3000)).toEqual(["keep", "hide", "watch 0"]);
  });

  it("points at the search box when no video comes", () => {
    const pace = new Pace();
    play(pace, "home", [[0, 0]], 0, 500);
    expect(play(pace, "watch", [[550, 2]], 550, 4000)).toEqual(["keep", "hide", "watch 2"]);
    // Late ones are pointed at, once the note could be read.
    expect(play(pace, "watch", [[4050, 0]], 4050, 6000).pop()).toBe("watch 0");
  });

  it("does not go back to choosing a source while one is being added", () => {
    const pace = new Pace();
    play(pace, "source", [[0, 2], [500, 1], [1000, 0]], 0, 2000);
    // Its button is gone before the app knows the source.
    expect(play(pace, "source", [[2050, 2]], 2050, 2800)).toEqual(["keep"]);
    expect(play(pace, "home", [[2850, 0]], 2850, 3500)).toEqual(["keep", "home 0"]);
  });

  it("does not follow what holds only for a moment", () => {
    const pace = new Pace();
    play(pace, "picture", [[0, 0]], 0, 500);
    // The player is closed and there again with the next video.
    expect(play(pace, "shorts", [[550, 0]], 550, 700)).toEqual(["keep"]);
    expect(play(pace, "picture", [[750, 0]], 750, 1500)).toEqual(["picture 0"]);
  });

  it("goes on at once when Next is pressed", () => {
    const pace = new Pace();
    play(pace, "picture", [[0, 0]], 0, 500);
    pace.press();
    expect(pace.look(from("mini"), 0, 501)).toBe("show");
  });

  it("keeps its note beside the target and inside the window", () => {
    const win = { width: 1080, height: 680 };
    const note = { width: 310, height: 170 };
    // The sidebar on the left: to its right.
    expect(noteAt({ left: 10, top: 300, width: 200, height: 40 }, note, win)).toEqual({ left: 226, top: 235 });
    // Buttons at the bottom right: above them.
    expect(noteAt({ left: 980, top: 620, width: 40, height: 40 }, note, win)).toEqual({ left: 758, top: 434 });
    // Something that fills the window: a corner.
    expect(noteAt({ left: 0, top: 0, width: 1080, height: 680 }, note, win)).toEqual({ left: 758, top: 498 });
  });
});
