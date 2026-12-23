// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { act, renderHook, waitFor } from "@testing-library/react";
import { useMiniWindow } from "../../hooks/useMiniWindow";
import { fakeBackend } from "./harness";

const slowly = () => new Promise((r) => setTimeout(r, 5));

describe("useMiniWindow", () => {
  it("does one change after another, however fast they are asked for", async () => {
    const backend = fakeBackend({ set_mini_window: slowly });
    const { result, rerender } = renderHook(({ playing }) => useMiniWindow(playing, vi.fn()), {
      initialProps: { playing: true },
    });
    act(() => {
      result.current.toggle(null);
      result.current.toggle(null);
    });
    const asked = () => backend.of("set_mini_window").map((a) => a.aspect);
    await waitFor(() => expect(asked()).toEqual([16 / 9, null]));
    await waitFor(() => expect(result.current.on).toBe(false));

    // What plays ends while the window is still getting small.
    act(() => result.current.toggle(null));
    rerender({ playing: false });
    await waitFor(() => expect(asked()).toEqual([16 / 9, null, 16 / 9, null]));
    await waitFor(() => expect(result.current.on).toBe(false));
  });

  it("stays as it was when the window cannot be changed", async () => {
    fakeBackend({ set_mini_window: () => Promise.reject("no") });
    const onError = vi.fn();
    const { result } = renderHook(() => useMiniWindow(true, onError));
    act(() => result.current.toggle(null));
    await waitFor(() => expect(onError).toHaveBeenCalledWith("no"));
    expect(result.current.on).toBe(false);
  });
});
