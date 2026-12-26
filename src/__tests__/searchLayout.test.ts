import { describe, expect, it } from "vitest";
import { fullRows, planRecBlocks, planSearchBlocks, type RecBlock } from "../homeLayout";

const total = (blocks: RecBlock[], kind: RecBlock["kind"]) =>
  blocks.reduce((n, b) => (b.kind === kind ? n + b.count : n), 0);

describe("the layout of search results", () => {
  it("shows full rows only while more can load", () => {
    expect(fullRows(14, 4, true)).toBe(12);
    expect(fullRows(14, 4, false)).toBe(14);
    expect(fullRows(3, 4, true)).toBe(3);
    expect(fullRows(0, 4, true)).toBe(0);
  });

  it("leaves nothing out once all has loaded, each once and in order", () => {
    for (let videos = 0; videos < 30; videos++) {
      for (let shorts = 0; shorts < 25; shorts++) {
        const blocks = planSearchBlocks(videos, shorts, 4, 6, false);
        expect([total(blocks, "videos"), total(blocks, "shorts")]).toEqual([videos, shorts]);
        for (const kind of ["videos", "shorts"] as const) {
          let at = 0;
          for (const b of blocks.filter((x) => x.kind === kind)) {
            expect(b.start).toBe(at);
            at += b.count;
          }
        }
      }
    }
  });

  it("fills the page with Shorts found alone", () => {
    expect(planSearchBlocks(0, 20, 4, 6, true)).toEqual([{ kind: "shorts", start: 0, count: 18 }]);
    expect(planSearchBlocks(0, 0, 4, 6, true)).toEqual([]);
  });

  it("only adds below what is on screen", () => {
    const first = planSearchBlocks(8, 6, 4, 6, true);
    expect(first.map((b) => b.kind)).toEqual(["videos", "shorts"]);
    const second = planSearchBlocks(20, 20, 4, 6, true, first);
    expect(second.slice(0, 2)).toEqual(first);
    const late = planSearchBlocks(16, 0, 4, 6, true);
    expect(planSearchBlocks(24, 12, 4, 6, true, late).slice(0, 2)).toEqual(late);
  });

  it("shows a few first videos even when many Shorts came with them", () => {
    expect(planRecBlocks(2, 12, 4, 6, true)).toEqual([{ kind: "videos", start: 0, count: 2 }]);
  });
});
