import { describe, expect, it } from "vitest";
import { currentStep, noteAt, TOUR, type TourState } from "../tour";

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
