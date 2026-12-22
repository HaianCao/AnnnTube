import { useEffect, useState } from "react";
import { checkBrowserCookies, type BrowserCheck } from "../api";
import { useI18n } from "../i18n";

/** Firefox first: on Windows, Chrome-based browsers often keep theirs to themselves. */
const BROWSERS: [string, string][] = [
  ["firefox", "Firefox"],
  ["edge", "Microsoft Edge"],
  ["chrome", "Google Chrome"],
  ["brave", "Brave"],
];

interface Props {
  value: string;
  /** Offers "as in Settings" too, for one source's own choice. */
  withDefault?: boolean;
  onChange: (browser: string) => void;
}

/** Picks the browser whose cookies sources use, and says whether they can be read. */
export function BrowserCookies({ value, withDefault = false, onChange }: Props) {
  const { t } = useI18n();
  const [check, setCheck] = useState<BrowserCheck | "checking" | null>(null);
  const picked = BROWSERS.find(([id]) => id === value);

  useEffect(() => {
    if (!BROWSERS.some(([id]) => id === value)) {
      setCheck(null);
      return;
    }
    let alive = true;
    setCheck("checking");
    void checkBrowserCookies(value)
      .catch((): BrowserCheck => "unknown")
      .then((r) => {
        if (alive) setCheck(r);
      });
    return () => {
      alive = false;
    };
  }, [value]);

  return (
    <div className="browser-cookies">
      <select
        className="setting-select"
        aria-label={t("ext.cookiesLabel")}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      >
        {withDefault && <option value="default">{t("ext.useDefaultBrowser")}</option>}
        <option value="none">{t("ext.cookiesNone")}</option>
        {BROWSERS.map(([id, name]) => (
          <option key={id} value={id}>{name}</option>
        ))}
      </select>
      {picked && check && (
        <div className={`setting-desc browser-check ${check}`} role="status">
          {t(`cookies.${check}`, { browser: picked[1] })}
        </div>
      )}
    </div>
  );
}
