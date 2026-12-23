// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { beforeEach, describe, expect, it } from "vitest";
import { autoLevel, levelBelow, limitAuto, PaceWatch, sizeClass, storedEnhance } from "../enhance";
import { ENHANCE_KEY, onPref, setPref } from "../prefs";

const DAY = 86_400_000;

beforeEach(() => localStorage.clear());

describe("picking the enhancement by itself", () => {
  it("is on until the user picks a mode", () => {
    expect(storedEnhance()).toBe("auto");
    localStorage.setItem(ENHANCE_KEY, "off");
    expect(storedEnhance()).toBe("off");
    localStorage.setItem(ENHANCE_KEY, "nonsense");
    expect(storedEnhance()).toBe("auto");
  });

  it("starts at the best level and keeps a limit per picture size", () => {
    expect(autoLevel(1920, 1080)).toBe("anime4k");
    limitAuto(1920, 1080, "sharp");
    expect(autoLevel(1920, 1080)).toBe("sharp");
    expect(autoLevel(1080, 1920)).toBe("sharp");
    expect(autoLevel(640, 360)).toBe("anime4k");
  });

  it("tries again after a week, and survives broken storage", () => {
    limitAuto(1280, 720, "off", 0);
    expect(autoLevel(1280, 720, 6 * DAY)).toBe("off");
    expect(autoLevel(1280, 720, 8 * DAY)).toBe("anime4k");
    localStorage.setItem("annntube_enhance_limits", "{oops");
    expect(autoLevel(1280, 720)).toBe("anime4k");
  });

  it("leaves a picture finer than what is drawn as it is", () => {
    expect(autoLevel(3840, 2160)).toBe("off");
    expect(autoLevel(2160, 3840)).toBe("off");
    expect(autoLevel(2560, 1440)).toBe("anime4k");
    expect(sizeClass(2560, 1440)).toBe("large");
  });

  it("goes down one level at a time", () => {
    expect(["anime4k", "vivid", "sharp", "off"].map((l) => levelBelow(l as "off"))).toEqual([
      "vivid",
      "sharp",
      "off",
      "off",
    ]);
  });
});

describe("a preference set elsewhere", () => {
  it("reaches who watches it, until they stop", () => {
    mockIPC(() => null);
    const seen: string[] = [];
    const stop = onPref(ENHANCE_KEY, (v) => seen.push(v));
    setPref(ENHANCE_KEY, "vivid");
    setPref("another", "x");
    stop();
    setPref(ENHANCE_KEY, "off");
    expect(seen).toEqual(["vivid"]);
    clearMocks();
  });
});

describe("whether the computer keeps up", () => {
  const run = (watch: PaceWatch, frames: number, late: (i: number) => boolean) => {
    for (let i = 0; i < frames; i++) if (watch.frame(late(i))) return i;
    return -1;
  };
  it("forgives the start and a few late frames", () => {
    expect(run(new PaceWatch(), 2000, (i) => i < 90 || i % 5 === 0)).toBe(-1);
  });
  it("gives up when many are late, soon", () => {
    const at = run(new PaceWatch(), 2000, (i) => i % 2 === 0);
    expect(at).toBeGreaterThan(90);
    expect(at).toBeLessThan(200);
  });
  it("starts over after a jump", () => {
    const w = new PaceWatch();
    run(w, 120, () => true);
    w.reset();
    expect(run(w, 90, () => true)).toBe(-1);
  });
});
