export type RecBlock = { kind: "videos" | "shorts"; start: number; count: number };

/**
 * Lays out Home recommendations as video blocks (`rowsPerBlock` full rows) with
 * one Shorts shelf after each block.
 *
 * Shelves are only placed after a video block. The feed often brings more Shorts
 * than videos, and placing every shelf that was full used to leave the bottom of
 * the page as Shorts only once the videos ran out. Shorts beyond that wait for
 * more videos (or appear in the Shorts page). While more items can load, only
 * full rows and full shelves are shown so the grid never ends on a half row.
 */
export function planRecBlocks(
  videos: number,
  shorts: number,
  cols: number,
  shortCols: number,
  hasMore: boolean,
  rowsPerBlock = 3,
): RecBlock[] {
  const perBlock = cols * rowsPerBlock;
  const out: RecBlock[] = [];
  let v = 0;
  let s = 0;
  for (;;) {
    const remV = videos - v;
    let takeV = remV >= perBlock ? perBlock : hasMore ? Math.floor(remV / cols) * cols : remV;
    // A first load that is too small for a full row still shows what it has.
    if (takeV === 0 && out.length === 0 && remV > 0 && shorts < shortCols) takeV = remV;
    if (takeV > 0) {
      out.push({ kind: "videos", start: v, count: takeV });
      v += takeV;
    } else if (!(out.length === 0 && videos === 0)) {
      // No videos to place: stop, unless the feed has no videos at all, where
      // one shelf is better than an empty section.
      break;
    }
    const remS = shorts - s;
    const takeS = remS >= shortCols ? shortCols : hasMore ? 0 : remS;
    if (takeS > 0) {
      out.push({ kind: "shorts", start: s, count: takeS });
      s += takeS;
    }
    if (takeV === 0) break;
  }
  return out;
}
