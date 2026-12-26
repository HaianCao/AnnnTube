import { RefreshIcon } from "./Icons";

/** Under a list, while its next items load. */
export function LoadingMore() {
  return (
    <div className="load-more-wrap" style={{ marginTop: 20 }}>
      <span className="muted" style={{ display: "inline-flex", alignItems: "center", gap: 8, fontSize: 13 }}>
        <RefreshIcon size={14} className="spin" />
        <span>...</span>
      </span>
    </div>
  );
}
