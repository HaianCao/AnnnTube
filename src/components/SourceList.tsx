import { useEffect, useRef, useState } from "react";
import { setPluginEnabled } from "../api";
import { useI18n } from "../i18n";
import type { PluginInfo } from "../types";
import { ExtAvatar } from "./ExtAvatar";
import { ExtensionSettings } from "./ExtensionSettings";
import { SettingsIcon } from "./Icons";

interface Props {
  sources: PluginInfo[];
  onChanged: () => void;
  onError: (msg: string) => void;
}

/** The installed sources in Settings: each can be turned on or off, and the
 * options its extension declares opened, as on the extension's own page. */
export function SourceList({ sources, onChanged, onError }: Props) {
  const { t } = useI18n();
  const [openId, setOpenId] = useState("");
  // What was just clicked, until the list says the same.
  const [pending, setPending] = useState<Record<string, boolean>>({});

  const isOn = (p: PluginInfo) => pending[p.id] ?? p.enabled;
  const open = sources.find((p) => p.id === openId && isOn(p));

  // They open under the list, often below the edge of the window.
  const optionsRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (openId) optionsRef.current?.scrollIntoView?.({ block: "center", behavior: "smooth" });
  }, [openId]);

  const toggle = async (p: PluginInfo, on: boolean) => {
    setPending((old) => ({ ...old, [p.id]: on }));
    try {
      await setPluginEnabled(p.id, on);
      onChanged();
    } catch (e) {
      setPending(({ [p.id]: _failed, ...rest }) => rest);
      onError(String(e));
    }
  };

  return (
    <div>
      <div className="setting-label">{t("settings.sources")}</div>
      <div className="setting-desc">{t("settings.sourcesDesc")}</div>
      <div className="source-grid" role="group" aria-label={t("settings.sources")}>
        {sources.map((p) => (
          <div className={`source-item${isOn(p) ? "" : " off"}`} key={p.id}>
            <label className="source-name">
              <input
                type="checkbox"
                className="setting-check"
                checked={isOn(p)}
                onChange={(e) => void toggle(p, e.target.checked)}
              />
              <ExtAvatar id={p.id} name={p.name} kind="source" iconSvg={p.icon_svg} />
              <span>{p.name}</span>
            </label>
            {isOn(p) && !!p.settings?.length && (
              <button
                className="ghost-btn icon-only"
                title={t("settings.sourceOptions", { name: p.name })}
                aria-label={t("settings.sourceOptions", { name: p.name })}
                aria-expanded={openId === p.id}
                onClick={() => setOpenId(openId === p.id ? "" : p.id)}
              >
                <SettingsIcon size={15} />
              </button>
            )}
          </div>
        ))}
      </div>
      {open && (
        <div className="source-options" ref={optionsRef}>
          <div className="setting-label">{t("settings.sourceOptions", { name: open.name })}</div>
          <ExtensionSettings key={open.id} id={open.id} />
        </div>
      )}
    </div>
  );
}
