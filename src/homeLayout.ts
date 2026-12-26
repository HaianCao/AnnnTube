/** How many of `n` items to show so that a grid never ends on a half row while
 * more can load; a first load too small for one row is shown as it is. */
export const fullRows = (n: number, cols: number, hasMore: boolean): number =>
  hasMore && n >= cols ? Math.floor(n / cols) * cols : n;

export type RecBlock = { kind: "videos" | "shorts"; start: number; count: number };

/**
 * Lays out Home recommendations as video blocks (`rowsPerBlock` full rows) with
 * one Shorts shelf after each full block.
 *
 * `from` is the layout already on screen. It is kept as it is and only extended
 * below, so loading more never pushes new rows in above something the user has
 * seen; only a last video block that is not full yet may grow, and its shelf
 * comes once it is full. Pass [] after a refresh or when the column count or
 * the list changes.
 *
 * Shelves are only placed after a video block: the feed often brings more Shorts
 * than videos, and placing every full shelf used to leave the bottom of the page
 * as Shorts only once the videos ran out. While more items can load, only full
 * rows and full shelves are shown so the grid never ends on a half row.
 */
export function planRecBlocks(
  videos: number,
  shorts: number,
  cols: number,
  shortCols: number,
  hasMore: boolean,
  rowsPerBlock = 3,
  from: RecBlock[] = [],
): RecBlock[] {
  const perBlock = cols * rowsPerBlock;
  const out = from.slice();
  const tail = out[out.length - 1];
  const grows = tail?.kind === "videos" && tail.count < perBlock;
  if (grows) out.pop();
  let v = 0;
  let s = 0;
  for (const b of out) {
    if (b.kind === "videos") v += b.count;
    else s += b.count;
  }
  if (v > videos || s > shorts) {
    return from.length > 0 ? planRecBlocks(videos, shorts, cols, shortCols, hasMore, rowsPerBlock) : [];
  }
  const placeShelf = () => {
    const remS = shorts - s;
    const takeS = remS >= shortCols ? shortCols : hasMore ? 0 : remS;
    if (takeS > 0) {
      out.push({ kind: "shorts", start: s, count: takeS });
      s += takeS;
    }
  };
  // A full block kept from before whose shelf could not be filled then, unless
  // videos already follow it: a shelf would push those down.
  if (!grows && out.length > 0 && out[out.length - 1].kind === "videos") placeShelf();
  for (;;) {
    const remV = videos - v;
    let takeV = remV >= perBlock ? perBlock : hasMore ? Math.floor(remV / cols) * cols : remV;
    // A first load that is too small for a full row still shows what it has.
    if (takeV === 0 && out.length === 0) takeV = remV;
    if (takeV === 0) {
      // No videos to place. A feed with no videos at all still shows one shelf.
      if (out.length === 0 && videos === 0) placeShelf();
      break;
    }
    out.push({ kind: "videos", start: v, count: takeV });
    v += takeV;
    // A block that is not full yet stays last, so it can grow without moving
    // anything below it; its shelf waits until it is full.
    if (takeV < perBlock && hasMore) break;
    placeShelf();
    if (takeV < perBlock) break;
  }
  return out;
}

/**
 * Lays out search results as `planRecBlocks` does, two rows of videos at a
 * time, but leaves nothing out: they are what the user asked for. Shorts found
 * alone fill the page, and those left once all has loaded end it.
 */
export function planSearchBlocks(
  videos: number,
  shorts: number,
  cols: number,
  shortCols: number,
  hasMore: boolean,
  from: RecBlock[] = [],
): RecBlock[] {
  if (videos === 0) {
    return shorts > 0 ? [{ kind: "shorts", start: 0, count: fullRows(shorts, shortCols, hasMore) }] : [];
  }
  const blocks = planRecBlocks(videos, shorts, cols, shortCols, hasMore, 2, from);
  const placed = blocks.reduce((n, b) => (b.kind === "shorts" ? n + b.count : n), 0);
  if (hasMore || placed >= shorts) return blocks;
  const last = blocks[blocks.length - 1];
  const start = last?.kind === "shorts" ? last.start : placed;
  return [...blocks.filter((b) => b.start !== start || b.kind !== "shorts"), { kind: "shorts", start, count: shorts - start }];
}
