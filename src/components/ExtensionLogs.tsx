import { useCallback, useEffect, useState } from "react";
import { clearPluginLogs, pluginLogs, type PluginLogLine } from "../api";
import { errorText, useI18n } from "../i18n";

/** What an extension wrote with `annn.log` and the errors it ran into since
 * the app started, newest last, to see why a source fails or send it to its
 * author. */
export function ExtensionLogs({ id }: { id: string }) {
  const { t } = useI18n();
  const [lines, setLines] = useState<PluginLogLine[]>([]);
  const [copied, setCopied] = useState(false);

  const load = useCallback(() => {
    void pluginLogs(id)
      .then(setLines)
      .catch(() => setLines([]));
  }, [id]);
  useEffect(load, [load]);

  const text = (l: PluginLogLine) => `${new Date(l.at).toLocaleTimeString()} ${l.level === "error" ? "ERROR " : ""}${errorText(l.text)}`;

  return (
    <div className="ext-logs">
      <div className="ext-logs-actions">
        <button className="btn" onClick={load}>{t("ext.logsRefresh")}</button>
        <button
          className="btn"
          disabled={lines.length === 0}
          onClick={() => {
            void navigator.clipboard
              .writeText(lines.map(text).join("\n"))
              .then(() => {
                setCopied(true);
                window.setTimeout(() => setCopied(false), 1500);
              })
              .catch(() => undefined);
          }}
        >
          {copied ? t("ext.logsCopied") : t("ext.logsCopy")}
        </button>
        <button
          className="btn"
          disabled={lines.length === 0}
          onClick={() => void clearPluginLogs(id).then(load)}
        >
          {t("ext.logsClear")}
        </button>
      </div>
      {lines.length === 0 ? (
        <p className="muted">{t("ext.logsEmpty")}</p>
      ) : (
        <ol className="ext-logs-list" aria-label={t("ext.tabLogs")}>
          {lines.map((l, i) => (
            <li key={`${l.at}-${i}`} className={l.level === "error" ? "error" : undefined}>
              {text(l)}
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}
