import { useEffect, useState, type CSSProperties, type ReactNode } from "react";
import { useI18n } from "../i18n";
import { ArrowLeftIcon, ArrowRightIcon } from "./Icons";

/** Number of pages and the clamped page for `count` items shown `perPage` at a time. */
export function pageInfo(count: number, perPage: number, page: number) {
  const pages = Math.max(1, Math.ceil(count / Math.max(1, perPage)));
  return { pages, page: Math.min(Math.max(0, page), pages - 1) };
}

/** One row of cards with buttons to page left and right through the rest. */
export function PagedRow<T>({
  items,
  perPage,
  render,
}: {
  items: T[];
  perPage: number;
  render: (item: T) => ReactNode;
}) {
  const { t } = useI18n();
  const [rawPage, setPage] = useState(0);
  const { pages, page } = pageInfo(items.length, perPage, rawPage);
  // Keep the page in range when the list shrinks or the window gets wider.
  useEffect(() => {
    if (page !== rawPage) setPage(page);
  }, [page, rawPage]);
  const start = page * perPage;
  return (
    <div className="paged-row" style={{ "--cols": perPage } as CSSProperties}>
      <div className="grid" style={{ gridTemplateColumns: `repeat(${perPage}, minmax(0, 1fr))` }}>
        {items.slice(start, start + perPage).map(render)}
      </div>
      {page > 0 && (
        <button
          className="paged-row-btn left"
          onClick={() => setPage(page - 1)}
          aria-label={t("lib.pagePrev")}
          title={t("lib.pagePrev")}
        >
          <ArrowLeftIcon size={20} />
        </button>
      )}
      {page < pages - 1 && (
        <button
          className="paged-row-btn right"
          onClick={() => setPage(page + 1)}
          aria-label={t("lib.pageNext")}
          title={t("lib.pageNext")}
        >
          <ArrowRightIcon size={20} />
        </button>
      )}
    </div>
  );
}
