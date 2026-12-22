import { useCallback, useEffect, useRef, useState } from "react";
import { pluginSettings, setPluginSettings, type PluginSettingField, type SettingText } from "../api";
import { errorText, useI18n } from "../i18n";

type Value = string | number | boolean;

/** Text an extension gave in one language or several: the app's language,
 * else English, else the first one. */
function pick(text: SettingText | undefined, lang: string): string {
  if (text === undefined) return "";
  if (typeof text === "string") return text;
  return text[lang] ?? text.en ?? Object.values(text)[0] ?? "";
}

/** The form an extension's manifest declares (`settings`), saved for its
 * script to read with `annn.settings`. A saved key or token is never shown
 * again: its field stays empty and says it is set. */
export function ExtensionSettings({ id }: { id: string }) {
  const { t, lang } = useI18n();
  const [fields, setFields] = useState<PluginSettingField[]>([]);
  const [values, setValues] = useState<Record<string, Value>>({});
  const [secretsSet, setSecretsSet] = useState<string[]>([]);
  // Secrets typed in this form; the others stay as saved.
  const [secrets, setSecrets] = useState<Record<string, string>>({});
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState("");
  const shownId = useRef(id);

  const load = useCallback(async () => {
    const s = await pluginSettings(id);
    // Another extension may have been opened meanwhile.
    if (shownId.current !== id) return;
    setFields(s.fields);
    setValues(s.values as Record<string, Value>);
    setSecretsSet(s.secrets_set);
    setSecrets({});
    setDirty(false);
  }, [id]);
  useEffect(() => {
    shownId.current = id;
    setError("");
    load().catch((e) => setError(errorText(String(e))));
  }, [id, load]);

  const change = (key: string, v: Value) => {
    setValues((old) => ({ ...old, [key]: v }));
    setDirty(true);
    setSaved(false);
  };

  const save = async () => {
    setSaving(true);
    setError("");
    try {
      const out: Record<string, Value | null> = {};
      for (const f of fields) {
        if (f.type === "secret") {
          out[f.key] = f.key in secrets ? secrets[f.key] : null;
        } else if (f.type === "number" && values[f.key] === "") {
          out[f.key] = null;
        } else {
          out[f.key] = values[f.key] ?? null;
        }
      }
      await setPluginSettings(id, out);
      await load();
      setSaved(true);
    } catch (e) {
      setError(errorText(String(e)));
    } finally {
      setSaving(false);
    }
  };

  if (fields.length === 0) return error ? <p className="setting-desc" role="alert">{error}</p> : null;

  return (
    <form
      className="ext-settings"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <p className="setting-desc">{t("ext.settingsHint")}</p>
      {fields.map((f) => {
        const label = pick(f.label, lang);
        const desc = pick(f.description, lang);
        const inputId = `ext-setting-${id}-${f.key}`;
        const value = values[f.key];
        return (
          <div className="ext-setting" key={f.key}>
            <label className="setting-label" htmlFor={inputId}>
              {label}
            </label>
            {desc && <div className="setting-desc">{desc}</div>}
            {f.type === "toggle" ? (
              <input
                id={inputId}
                type="checkbox"
                checked={value === true}
                onChange={(e) => change(f.key, e.target.checked)}
              />
            ) : f.type === "select" ? (
              <select
                id={inputId}
                className="setting-select"
                value={typeof value === "string" ? value : ""}
                onChange={(e) => change(f.key, e.target.value)}
              >
                {typeof value !== "string" && <option value="">—</option>}
                {f.options?.map((o) => (
                  <option key={o.value} value={o.value}>
                    {pick(o.label, lang)}
                  </option>
                ))}
              </select>
            ) : f.type === "secret" ? (
              <input
                id={inputId}
                className="field-input"
                type="password"
                autoComplete="off"
                placeholder={secretsSet.includes(f.key) ? t("ext.settingsSecretSet") : (f.placeholder ?? "")}
                value={secrets[f.key] ?? ""}
                onChange={(e) => {
                  setSecrets((old) => ({ ...old, [f.key]: e.target.value }));
                  setDirty(true);
                  setSaved(false);
                }}
              />
            ) : (
              <input
                id={inputId}
                className="field-input"
                type={f.type === "number" ? "number" : "text"}
                min={f.min}
                max={f.max}
                placeholder={f.placeholder ?? ""}
                value={value === undefined || typeof value === "boolean" ? "" : String(value)}
                onChange={(e) =>
                  change(
                    f.key,
                    f.type === "number" && e.target.value !== "" ? Number(e.target.value) : e.target.value,
                  )
                }
              />
            )}
            {f.type === "secret" && secretsSet.includes(f.key) && (
              <button
                type="button"
                className="btn ext-setting-forget"
                onClick={() => {
                  setSecrets((old) => ({ ...old, [f.key]: "" }));
                  setSecretsSet((old) => old.filter((k) => k !== f.key));
                  setDirty(true);
                  setSaved(false);
                }}
              >
                {t("ext.settingsForget")}
              </button>
            )}
          </div>
        );
      })}
      <div className="setting-actions">
        <button type="submit" className="btn accent" disabled={!dirty || saving}>
          {saving ? "..." : t("ext.settingsSave")}
        </button>
        {error && (
          <span className="ext-settings-error" role="alert">
            {error}
          </span>
        )}
        {saved && !dirty && !error && (
          <span className="setting-desc" role="status">
            {t("ext.settingsSaved")}
          </span>
        )}
      </div>
    </form>
  );
}
