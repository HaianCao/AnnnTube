import { useEffect, useState } from "react";
import { listHiddenRecommendations, unhideRecommendation } from "../api";
import { useI18n } from "../i18n";
import { sourceLabel } from "../media/adapter";
import type { HiddenRecommendation } from "../types";
import { EyeOffIcon } from "./Icons";

/** Settings: the videos and channels marked Not interested, each of which
 * can be shown again. */
export function HiddenRecsCard() {
  const { t } = useI18n();
  const [items, setItems] = useState<HiddenRecommendation[] | null>(null);

  useEffect(() => {
    let alive = true;
    void listHiddenRecommendations()
      .then((list) => alive && setItems(list))
      .catch(() => alive && setItems([]));
    return () => {
      alive = false;
    };
  }, []);

  const unhide = async (h: HiddenRecommendation) => {
    try {
      await unhideRecommendation(h.kind, h.source_id, h.value);
      setItems((list) => list?.filter((x) => !(x.kind === h.kind && x.source_id === h.source_id && x.value === h.value)) ?? null);
    } catch {
      /* stays in the list, so it can be tried again */
    }
  };

  return (
    <section className="settings-card">
      <div className="settings-card-title">
        <EyeOffIcon size={18} />
        <span>{t("settings.recs")}</span>
      </div>
      <div className="setting-desc">{t("settings.hiddenDesc")}</div>
      {items === null ? (
        <div className="setting-desc">...</div>
      ) : items.length === 0 ? (
        <div className="setting-row">
          <div className="setting-desc">{t("settings.hiddenEmpty")}</div>
        </div>
      ) : (
        items.map((h) => (
          <div className="setting-row" key={`${h.kind}:${h.source_id}:${h.value}`}>
            <div style={{ minWidth: 0 }}>
              <div className="setting-label" title={h.kind === "video" ? h.value : undefined}>
                {h.label || h.value}
              </div>
              <div className="setting-desc">
                {h.kind === "video" ? t("settings.hiddenVideo") : t("settings.hiddenChannel")}
                {h.source_id ? ` · ${sourceLabel(h.source_id)}` : ""}
              </div>
            </div>
            <button className="ghost-btn" onClick={() => void unhide(h)}>
              {t("settings.unhide")}
            </button>
          </div>
        ))
      )}
    </section>
  );
}
