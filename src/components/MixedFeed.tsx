import { Fragment, type ReactNode } from "react";
import type { RecBlock } from "../homeLayout";
import { useI18n } from "../i18n";
import { ShortsIcon } from "./Icons";
import { VirtualGrid } from "./VirtualGrid";

/** Videos with shelves of Shorts between them, laid out as `blocks` say. */
export function MixedFeed<T>({
  blocks,
  videos,
  shorts,
  cols,
  renderVideo,
  renderShort,
  shelf,
}: {
  blocks: RecBlock[];
  videos: T[];
  shorts: T[];
  cols: { video: number; short: number };
  renderVideo: (item: T) => ReactNode;
  /** `index` is the Short's place in `shorts`. */
  renderShort: (item: T, index: number) => ReactNode;
  /** Goes under the first videos, or on top when there are none. */
  shelf?: ReactNode;
}) {
  const { t } = useI18n();
  const videosFirst = blocks[0]?.kind === "videos";
  return (
    <>
      {!videosFirst && shelf}
      {blocks.map((b, i) => (
        <Fragment key={`${b.kind}-${b.start}`}>
          {b.kind === "videos" ? (
            <VirtualGrid
              className="grid"
              cols={cols.video}
              style={b.start > 0 ? { marginTop: 22 } : undefined}
              items={videos.slice(b.start, b.start + b.count)}
              render={renderVideo}
            />
          ) : (
            <div style={{ marginTop: 22 }}>
              <h4 className="rec-sub-title" style={{ display: "flex", alignItems: "center", gap: 6 }}>
                <ShortsIcon size={15} />
                <span>{t("lib.treeShorts")}</span>
              </h4>
              <VirtualGrid
                className="grid shorts-grid"
                cols={cols.short}
                estimateRowHeight={330}
                items={shorts.slice(b.start, b.start + b.count)}
                render={(it, n) => renderShort(it, b.start + n)}
              />
            </div>
          )}
          {i === 0 && videosFirst && shelf}
        </Fragment>
      ))}
    </>
  );
}
