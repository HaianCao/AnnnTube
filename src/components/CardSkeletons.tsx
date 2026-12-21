import { useI18n } from "../i18n";

/** Grey cards in the shape of video cards, shown while a list loads, so the
 * page does not jump when the videos come. */
export function CardSkeletons({ cols, rows = 2 }: { cols: number; rows?: number }) {
  const { t } = useI18n();
  return (
    <div
      className="grid"
      style={cols > 0 ? { gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))` } : undefined}
      role="status"
      aria-label={t("common.loading")}
    >
      {Array.from({ length: Math.max(1, cols) * rows }, (_, i) => (
        <div key={i} className="card skeleton" aria-hidden="true">
          <div className="thumb-wrap skeleton-block" />
          <div className="card-meta">
            <div className="skeleton-line skeleton-block" />
            <div className="skeleton-line short skeleton-block" />
          </div>
        </div>
      ))}
    </div>
  );
}
