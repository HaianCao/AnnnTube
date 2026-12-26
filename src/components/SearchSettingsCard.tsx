import { useState } from "react";
import { useI18n } from "../i18n";
import { KEEP_SEARCHES_KEY, ONLINE_SUGGESTIONS_KEY, prefOn, setPref } from "../prefs";
import { forgetSearches } from "../recentSearches";
import { SearchIcon } from "./Icons";

/** Settings: what the search box may suggest from. */
export function SearchSettingsCard() {
  const { t } = useI18n();
  const [keep, setKeep] = useState(() => prefOn(KEEP_SEARCHES_KEY));
  const [online, setOnline] = useState(() => prefOn(ONLINE_SUGGESTIONS_KEY));
  const row = (label: string, desc: string, on: boolean, onChange: (on: boolean) => void) => (
    <div className="setting-row">
      <div>
        <div className="setting-label">{label}</div>
        <div className="setting-desc">{desc}</div>
      </div>
      <input
        type="checkbox"
        className="setting-check"
        aria-label={label}
        checked={on}
        onChange={(e) => onChange(e.target.checked)}
      />
    </div>
  );
  return (
    <section className="settings-card">
      <div className="settings-card-title">
        <SearchIcon size={18} />
        <span>{t("settings.search")}</span>
      </div>
      {row(t("settings.keepSearches"), t("settings.keepSearchesDesc"), keep, (on) => {
        setKeep(on);
        setPref(KEEP_SEARCHES_KEY, on ? "on" : "off");
        if (!on) forgetSearches();
      })}
      {row(t("settings.onlineSuggest"), t("settings.onlineSuggestDesc"), online, (on) => {
        setOnline(on);
        setPref(ONLINE_SUGGESTIONS_KEY, on ? "on" : "off");
      })}
    </section>
  );
}
