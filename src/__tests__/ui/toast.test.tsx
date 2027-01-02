// @vitest-environment jsdom
//
// The messages at the bottom of the window: a failure stays to be read.
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { act, renderHook } from "@testing-library/react";
import { useToast } from "../../hooks/useToast";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const open = () => {
  const { result } = renderHook(() => useToast());
  return {
    shown: () => result.current.toast,
    say: (f: (t: ReturnType<typeof useToast>) => void) => act(() => f(result.current)),
    pass: (ms: number) => act(() => void vi.advanceTimersByTime(ms)),
  };
};

it("shows the newest message when nothing failed", () => {
  const { shown, say, pass } = open();
  say((t) => t.showToast("added"));
  say((t) => t.showWork("loading", false));
  expect(shown()).toBe("loading");
  say((t) => t.showToast("removed"));
  pass(2900);
  expect(shown()).toBe("removed");
  pass(200);
  expect(shown()).toBe("");
});

it("keeps a failure for its whole time, then says what waited", () => {
  const { shown, say, pass } = open();
  say((t) => t.showError("failed"));
  say((t) => t.showToast("added"));
  say((t) => t.showToast("removed"));
  say((t) => t.showWork("loading", false));
  pass(6900);
  expect(shown()).toBe("failed");
  pass(200);
  expect(shown()).toBe("removed");
  pass(3000);
  expect(shown()).toBe("");
});

it("gives way to a newer failure and to what the user asks for next", () => {
  const { shown, say, pass } = open();
  say((t) => t.showError("failed"));
  say((t) => t.showError("failed again"));
  expect(shown()).toBe("failed again");
  say((t) => t.showWork("loading", true));
  expect(shown()).toBe("loading");
  pass(3000);
  expect(shown()).toBe("");
});
