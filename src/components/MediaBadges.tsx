import { useI18n } from "../i18n";
import { fmtCompact, fmtUploadAgo, qualityLabel } from "../mediaFormat";
import type { MediaDetails } from "../types";

/** LIVE / UPCOMING and resolution badges shown over a thumbnail. Renders nothing without data. */
export function ThumbBadges({ details }: { details?: MediaDetails | null }) {
  const { t } = useI18n();
  const live = details?.live_status;
  const quality = qualityLabel(details?.width, details?.height);
  if (live !== "is_live" && live !== "is_upcoming" && !quality) return null;
  return (
    <div className="thumb-badges">
      {live === "is_live" && <span className="live-badge">{t("card.live")}</span>}
      {live === "is_upcoming" && <span className="live-badge upcoming">{t("card.upcoming")}</span>}
      {quality && <span className="quality-badge">{quality}</span>}
    </div>
  );
}

/** Check mark after a channel name when the source marks it verified. */
export function VerifiedMark({ details }: { details?: MediaDetails | null }) {
  const { t } = useI18n();
  if (!details?.channel_verified) return null;
  return (
    <span className="verified-mark" title={t("card.verified")} aria-label={t("card.verified")}>
      ✓
    </span>
  );
}

/** "455 N lượt xem · 1 tuần trước", or "8,6 N đang xem" for a live stream. */
export function useStatsLine(details?: MediaDetails | null): string | null {
  const { t, lang } = useI18n();
  if (!details) return null;
  const parts: string[] = [];
  if (details.live_status === "is_live") {
    const n = fmtCompact(details.concurrent_viewers, lang);
    if (n) parts.push(t("card.watching", { n }));
  } else {
    const n = fmtCompact(details.view_count, lang);
    if (n) parts.push(t("card.views", { n }));
    const ago = fmtUploadAgo(details.upload_date, lang);
    if (ago) parts.push(ago);
  }
  return parts.length > 0 ? parts.join(" · ") : null;
}

export function StatsLine({ details }: { details?: MediaDetails | null }) {
  const line = useStatsLine(details);
  return line ? <div className="card-stats">{line}</div> : null;
}
