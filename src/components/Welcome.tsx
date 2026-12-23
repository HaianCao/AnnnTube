import { useEffect, useRef } from "react";
import { useEscape } from "../a11y";
import { useI18n, type I18nKey } from "../i18n";
import { BrandLogo, MiniWindowIcon, PuzzleIcon, SparklesIcon, ClockPlayIcon } from "./Icons";

const POINTS: [typeof PuzzleIcon, I18nKey][] = [
  [PuzzleIcon, "welcome.sources"],
  [SparklesIcon, "welcome.picture"],
  [MiniWindowIcon, "welcome.mini"],
  [ClockPlayIcon, "welcome.resume"],
];

/** The first page a new user sees: what the app is for, and whether they want
 * to be shown around. */
export function Welcome({ onGuide, onSkip }: { onGuide: () => void; onSkip: () => void }) {
  const { t, lang, setLang, availableLangs } = useI18n();
  const guideRef = useRef<HTMLButtonElement>(null);
  useEffect(() => guideRef.current?.focus(), []);
  useEscape(onSkip);
  return (
    <div className="welcome" role="dialog" aria-modal="true" aria-labelledby="welcome-title">
      <div className="welcome-card">
        <select
          className="setting-select welcome-lang"
          aria-label={t("settings.language")}
          value={lang}
          onChange={(e) => setLang(e.target.value)}
        >
          {availableLangs.map((l) => (
            <option key={l.code} value={l.code}>{l.name}</option>
          ))}
        </select>
        <BrandLogo size={64} />
        <h2 id="welcome-title">{t("welcome.title")}</h2>
        <ul className="welcome-points">
          {POINTS.map(([Icon, key]) => (
            <li key={key}>
              <Icon size={20} />
              <span>{t(key)}</span>
            </li>
          ))}
        </ul>
        <div className="welcome-choices">
          <button ref={guideRef} className="welcome-choice main" onClick={onGuide}>
            <strong>{t("welcome.new")}</strong>
            <span>{t("welcome.newDesc")}</span>
          </button>
          <button className="welcome-choice" onClick={onSkip}>
            <strong>{t("welcome.known")}</strong>
            <span>{t("welcome.knownDesc")}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
