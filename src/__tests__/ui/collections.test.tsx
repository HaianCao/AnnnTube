// @vitest-environment jsdom
//
// Lists read page by page: when there is more to load.
import { expect, it } from "vitest";
import { act, renderHook } from "@testing-library/react";
import { useCollections } from "../../hooks/useCollections";
import { fakeBackend } from "./harness";

const entries = (from: number, n: number) =>
  Array.from({ length: n }, (_, i) => ({ webpage_url: `https://t.test/${from + i}`, title: `V${from + i}`, media_kind: "video" }));

/** Loads one page after another; gives how many entries show and whether more follow. */
async function load(pages: { items: unknown[]; has_more: boolean }[]) {
  let asked = 0;
  fakeBackend({ plugin_collection: () => ({ kind: "playlist", title: "L", plugin_name: "T", ...pages[asked++] }) });
  const { result } = renderHook(() => useCollections(true));
  for (let i = 0; i < pages.length; i++) {
    await act(async () => void (await result.current.loadCollection("u", "playlist", i === 0 ? "replace" : "append")));
  }
  return [result.current.collection?.items.length, result.current.collection?.hasMore];
}

it("goes on after a page with entries left out, even all of them", async () => {
  expect(await load([{ items: entries(0, 20), has_more: true }])).toEqual([20, true]);
  expect(await load([{ items: entries(0, 24), has_more: true }, { items: [], has_more: true }])).toEqual([24, true]);
});

it("ends with the source's last page, or when a page only repeats", async () => {
  expect(await load([{ items: entries(0, 24), has_more: false }])).toEqual([24, false]);
  const same = { items: entries(0, 24), has_more: true };
  expect(await load([same, same])).toEqual([24, false]);
});
