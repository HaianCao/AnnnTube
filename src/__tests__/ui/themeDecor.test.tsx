// @vitest-environment jsdom
import { act, fireEvent } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { DecorPlace, ThemeDecor } from "../../components/ThemeDecor";
import { artUrl, bend, cornerBytes, moveFlake, onThrow, restoreDecor, spreadFlakes, swayFrames, throwFlakes, type DecorParticles } from "../../decor";
import { updateExtensionsAndTheme } from "../../extensionUpdates";
import { DECOR_KEY, setPref } from "../../prefs";
import { applyCustomThemeVars, applyTheme, clearCustomThemeVars, restoreCustomThemeVars } from "../../theme";
import { fakeBackend, renderApp } from "./harness";

const leaves: DecorParticles = { art: ["leaf", "leaf"], count: 40, size: [4, 10], speed: [20, 50], sway: 10 };
const decor = {
  art: { leaf: "<svg xmlns='http://www.w3.org/2000/svg'/>" },
  pieces: [
    { art: "leaf", place: "sidebar" as const, size: 100, tap: true },
  ],
  passers: [{ art: "leaf", size: 40, seconds: [5, 5] as [number, number], every: [10, 10] as [number, number], top: [20, 20] as [number, number] }],
};

afterEach(() => {
  clearCustomThemeVars();
  vi.useRealTimers();
});

it("shows what the theme in use adds, until another one is chosen", () => {
  fakeBackend({ set_setting: () => null });
  const { container } = renderApp(<><ThemeDecor paused={false} /><DecorPlace place="sidebar" /></>);
  expect(container.querySelector(".decor, .decor-place")).toBeNull();

  act(() => applyCustomThemeVars({ "--accent": "#123456" }, "dark", decor));
  expect(container.querySelector(".decor-at-sidebar img")!.getAttribute("src")).toMatch(/^data:image\/svg\+xml,/);

  act(() => setPref(DECOR_KEY, "off"));
  expect(container.querySelector(".decor-place")).toBeNull();
  act(() => setPref(DECOR_KEY, "on"));
  expect(container.querySelector(".decor-place")).not.toBeNull();

  act(() => applyTheme("light"));
  expect(container.querySelector(".decor, .decor-place")).toBeNull();
});

it("sends a picture for the window's corner the way the core reads it", () => {
  expect([...cornerBytes(2)]).toEqual([2, 0, 0, 0]);
  const frames = [new Uint8ClampedArray([1, 2, 3, 4]), new Uint8ClampedArray([5, 6, 7, 8])];
  const bytes = cornerBytes(0, { width: 1, height: 1, x: 0, y: 1, ms: 80, frames });
  expect([...new Uint32Array(bytes.buffer, 0, 6)]).toEqual([0, 1, 1, 0, 1, 80]);
  expect([...bytes.slice(24)]).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
});

it("bends a picture in the wind, but not where it is held", () => {
  // A line that stands upright on the lower edge.
  const [width, height] = [100, 200];
  const data = new Uint8ClampedArray(width * height * 4);
  for (let row = 0; row < height; row++) data.set([200, 60, 90, 255], (row * width + 50) * 4);
  const at = (d: Uint8ClampedArray, row: number) => {
    let [sum, all] = [0, 0];
    for (let c = 0; c < width; c++) {
      sum += c * d[(row * width + c) * 4 + 3];
      all += d[(row * width + c) * 4 + 3];
    }
    return sum / all;
  };
  const moved = Array.from({ length: 16 }, (_, i) => bend({ width, height, data }, i / 16, 50, 100).data);
  const spread = (row: number) => Math.max(...moved.map((d) => at(d, row))) - Math.min(...moved.map((d) => at(d, row)));
  expect(spread(198)).toBeLessThan(0.2);
  expect(spread(20)).toBeGreaterThan(5);
  // The loop closes, and the colour stays.
  expect([...bend({ width, height, data }, 1, 50, 100).data]).toEqual([...moved[0]]);
  const seen = moved[3].findIndex((v, i) => i % 4 === 3 && v > 120) - 3;
  expect([...moved[3].slice(seen, seen + 3)]).toEqual([200, 60, 90]);
  expect(swayFrames(300, 200)).toBe(64);
  expect(swayFrames(1000, 1000)).toBe(6);
});

it("can hold a picture still that moves by itself", () => {
  expect(decodeURIComponent(artUrl("<svg></svg>"))).not.toContain("paused");
  expect(decodeURIComponent(artUrl("<svg></svg>", true))).toMatch(/paused!important}<\/style><\/svg>$/);
});

it("clears the window's corners when the theme goes", () => {
  const calls: number[][] = [];
  fakeBackend({ set_window_corner: (bytes: unknown) => void calls.push([...(bytes as Uint8Array)]) });
  const pieces = [{ art: "leaf", place: "window-bottom-left" as const, size: 40 }];
  applyCustomThemeVars({ "--accent": "#123456" }, "dark", { ...decor, pieces });
  renderApp(<ThemeDecor paused={false} />);
  expect(calls).toEqual([]);
  act(() => clearCustomThemeVars());
  expect(calls).toEqual([[2, 0, 0, 0]]);
});

it("puts the decorations up again when the app opens, and none that are broken", () => {
  const { container } = renderApp(<DecorPlace place="sidebar" />);
  localStorage.setItem("annntube_custom_theme_decor", JSON.stringify(decor));
  act(() => restoreCustomThemeVars());
  expect(container.querySelector(".decor-place")).not.toBeNull();
  act(() => clearCustomThemeVars());
  localStorage.setItem("annntube_custom_theme_decor", '{"art":5}');
  act(() => restoreDecor());
  expect(container.querySelector(".decor-place")).toBeNull();
});

it("lays a light behind the page instead of in the sidebar", () => {
  const pieces = [...decor.pieces, { art: "leaf", place: "sidebar" as const, size: 100, spread: 300, y: 25 }];
  applyCustomThemeVars({ "--accent": "#123456" }, "dark", { ...decor, pieces });
  const { container } = renderApp(<><ThemeDecor paused={false} /><DecorPlace place="sidebar" /></>);
  expect(container.querySelectorAll(".decor-at-sidebar")).toHaveLength(1);
  const light = container.querySelector<HTMLElement>(".decor-spread")!;
  expect(light.style.getPropertyValue("--spread")).toBe("3");
  expect(light.style.getPropertyValue("--y")).toBe("0.25");
});

it("draws nothing while a video fills the window", () => {
  applyCustomThemeVars({ "--accent": "#123456" }, "dark", decor);
  const { container } = renderApp(<ThemeDecor paused />);
  expect(container.querySelector(".decor")).toBeNull();
});

it("lets a picture pass by after its pause, and again after the next", () => {
  vi.useFakeTimers();
  applyCustomThemeVars({ "--accent": "#123456" }, "dark", decor);
  const { container } = renderApp(<ThemeDecor paused={false} />);
  const passer = () => container.querySelector(".decor-passer");
  expect(passer()).toBeNull();
  act(() => void vi.advanceTimersByTime(10_000));
  expect(passer()).not.toBeNull();
  // jsdom has no AnimationEvent, so React listens for the older name there.
  fireEvent(passer()!, new Event("webkitAnimationEnd", { bubbles: true }));
  expect(passer()).toBeNull();
  act(() => void vi.advanceTimersByTime(10_000));
  expect(passer()).not.toBeNull();
});

it("throws pictures from what is clicked", () => {
  applyCustomThemeVars({ "--accent": "#123456" }, "dark", decor);
  const thrown = vi.fn();
  const stop = onThrow(thrown);
  const { container } = renderApp(<DecorPlace place="sidebar" />);
  fireEvent.click(container.querySelector(".decor-tap")!);
  expect(thrown).toHaveBeenCalledTimes(1);
  expect(container.querySelector(".decor-hop")).not.toBeNull();
  stop();
});

it("keeps falling pictures in the window and ends the thrown ones", () => {
  const [w, h] = [1280, 800];
  for (const speed of [[20, 50], [-50, -20]] as [number, number][]) {
    const flakes = spreadFlakes({ ...leaves, speed }, w, h);
    expect(flakes).toHaveLength(40);
    for (let i = 0; i < 4000; i++) for (const f of flakes) expect(moveFlake(f, 0.05, w, h)).toBe(true);
    expect(flakes.every((f) => f.y > -20 && f.y < h + 20 && f.x >= 0 && f.x <= w)).toBe(true);
  }
  // A very large window does not get thousands of them.
  expect(spreadFlakes({ ...leaves, count: 80 }, 7680, 4320)).toHaveLength(200);
  const thrown = throwFlakes(2, 100, 100);
  let left = thrown;
  for (let i = 0; i < 40; i++) left = left.filter((f) => moveFlake(f, 0.05, w, h));
  expect(left).toHaveLength(0);
});

it("shows the new look of the theme in use when it was updated by itself", async () => {
  const theme = (accent: string) => ({ id: "leaves", name: "Leaves", kind: "theme", theme_vars: { "--accent": accent }, decor });
  let installed = theme("#111111");
  fakeBackend({
    list_plugins: () => [installed],
    auto_update_extensions: () => {
      installed = theme("#222222");
      return ["Leaves"];
    },
  });
  const accent = () => document.documentElement.style.getPropertyValue("--accent");
  applyCustomThemeVars({ "--accent": "#999999" }, "dark");
  await updateExtensionsAndTheme();
  expect(accent()).toBe("#999999");

  installed = theme("#111111");
  applyCustomThemeVars(installed.theme_vars, "dark");
  await updateExtensionsAndTheme();
  expect(accent()).toBe("#222222");
});
