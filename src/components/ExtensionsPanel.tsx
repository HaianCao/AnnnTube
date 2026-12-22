import { confirm as askConfirm } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useI18n } from "../i18n";
import { useCapabilities } from "../capabilities";
import {
  fetchMarketplaceExtensions,
  getEngineStatus,
  getSetting,
  installMarketplaceExtension,
  installYtdlpEngine,
  listPlugins,
  openExternalUrl,
  setPluginEnabled,
  uninstallMarketplaceExtension,
} from "../api";
import { setPref } from "../prefs";
import { applyCustomThemeVars, applyTheme, isCustomThemeApplied, loadTheme } from "../theme";
import { MarkdownView } from "./MarkdownView";
import { ExtensionLogs } from "./ExtensionLogs";
import { ExtensionSettings } from "./ExtensionSettings";
import { sharedDomains } from "../extensionDomains";
import type { ExtensionKind, MarketplaceItem, PluginInfo } from "../types";
import {
  BrandLogo,
  CheckIcon,
  DownloadIcon,
  GlobeIcon,
  PaletteIcon,
  PuzzleIcon,
  RefreshIcon,
  SearchIcon,
  SettingsIcon,
  TrashIcon,
} from "./Icons";

interface Props {
  onPluginsChanged: () => void;
  onOpenSettings: () => void;
}

const BUILTIN_IDS = new Set(["local"]);

type SelectedItem =
  | { origin: "installed"; plugin: PluginInfo; market?: MarketplaceItem }
  | { origin: "marketplace"; market: MarketplaceItem };

const BADGE_COLORS = [
  "#e11d48",
  "#2563eb",
  "#059669",
  "#d97706",
  "#7c3aed",
  "#0891b2",
  "#db2777",
  "#4f46e5",
];

function badgeColor(id: string): string {
  let h = 0;
  for (let i = 0; i < id.length; i++) h = (h * 31 + id.charCodeAt(i)) >>> 0;
  return BADGE_COLORS[h % BADGE_COLORS.length];
}

function ExtAvatar({
  id,
  name,
  kind,
  iconSvg,
  large = false,
}: {
  id: string;
  name: string;
  kind: ExtensionKind;
  iconSvg?: string | null;
  large?: boolean;
}) {
  if (id === "local") {
    return (
      <div
        className={large ? "ext-avatar lg" : "ext-avatar"}
        style={{ background: "transparent" }}
        aria-hidden="true"
      >
        <BrandLogo size={large ? 64 : 34} />
      </div>
    );
  }
  if (iconSvg && iconSvg.trim().startsWith("<svg")) {
    const uri = `data:image/svg+xml;utf8,${encodeURIComponent(iconSvg.trim())}`;
    return (
      <img
        className={large ? "ext-avatar lg" : "ext-avatar"}
        src={uri}
        alt=""
        style={{ background: "transparent", objectFit: "cover" }}
      />
    );
  }
  const initials = name
    .split(/\s+/)
    .map((w) => w[0])
    .join("")
    .slice(0, 2)
    .toUpperCase();
  const bg = id === "local" ? "var(--accent)" : badgeColor(id);
  return (
    <div
      className={large ? "ext-avatar lg" : "ext-avatar"}
      style={{ background: bg }}
      aria-hidden="true"
    >
      {kind === "theme" ? <PaletteIcon size={large ? 28 : 16} /> : kind === "language" ? <GlobeIcon size={large ? 28 : 16} /> : initials}
    </div>
  );
}

export function ExtensionsPanel({ onPluginsChanged, onOpenSettings }: Props) {
  const { setLang, registerLocale, removeLocale, t } = useI18n();
  const caps = useCapabilities();
  const [plugins, setPlugins] = useState<PluginInfo[]>([]);
  const [market, setMarket] = useState<MarketplaceItem[]>([]);
  const [marketError, setMarketError] = useState("");
  const [query, setQuery] = useState("");
  const [kindFilter, setKindFilter] = useState<"all" | ExtensionKind>("all");
  const [loadingMarket, setLoadingMarket] = useState(false);
  const [busyId, setBusyId] = useState("");
  const [statusMsg, setStatusMsg] = useState("");
  const [selectedId, setSelectedId] = useState<string>("local");
  const [detailTab, setDetailTab] = useState<"details" | "features" | "changelog" | "logs" | "settings">("details");
  const [installedOpen, setInstalledOpen] = useState(true);
  const [marketOpen, setMarketOpen] = useState(true);
  const [extCookies, setExtCookies] = useState<string>("default");
  const [justInstalledId, setJustInstalledId] = useState<string>("");
  // On unless the user turned it off ("0"); see `auto_update_extensions`.
  const [autoUpdate, setAutoUpdate] = useState(true);

  const select = (id: string) => {
    setSelectedId(id);
    setDetailTab("details");
    // It was about the extension shown before.
    setStatusMsg("");
  };

  useEffect(() => {
    if (!selectedId || BUILTIN_IDS.has(selectedId)) return;
    let alive = true;
    void getSetting(`plugin.${selectedId}.auto_update`)
      .then((v) => {
        if (alive) setAutoUpdate(v.trim() !== "0");
      })
      .catch(() => {
        if (alive) setAutoUpdate(true);
      });
    return () => {
      alive = false;
    };
  }, [selectedId]);

  useEffect(() => {
    if (!selectedId || selectedId === "local") {
      setExtCookies("default");
      return;
    }
    let alive = true;
    void getSetting(`plugin.${selectedId}.cookies_browser`)
      .then((v) => {
        if (alive) setExtCookies(v || "default");
      })
      .catch(() => {
        if (alive) setExtCookies("default");
      });
    return () => {
      alive = false;
    };
  }, [selectedId]);

  async function loadAll() {
    setLoadingMarket(true);
    setMarketError("");
    try {
      setPlugins(await listPlugins());
      setMarket(await fetchMarketplaceExtensions());
    } catch (e) {
      setMarket([]);
      setMarketError(`${t("ext.marketErr")} (${String(e)})`);
    } finally {
      setLoadingMarket(false);
    }
  }

  useEffect(() => {
    void loadAll();
    // Once, on opening the page.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function ensureEngineForSource() {
    if (!caps.external_engine) return;
    const st = await getEngineStatus();
    if (st.installed) return;
    setStatusMsg(t("ext.preparingEngine"));
    await installYtdlpEngine();
  }

  async function togglePlugin(id: string, next: boolean) {
    setStatusMsg("");
    try {
      await setPluginEnabled(id, next);
      setPlugins((prev) => prev.map((p) => (p.id === id ? { ...p, enabled: next } : p)));
      onPluginsChanged();
    } catch (e) {
      setStatusMsg(String(e));
    }
  }

  async function handleInstallExt(item: MarketplaceItem) {
    setBusyId(item.id);
    setStatusMsg("");
    try {
      const isSource = (item.kind ?? "source") === "source";
      // yt-dlp source plugins need the engine up front; JS plugins only if they lack resolve().
      if (isSource && !item.main_url) {
        await ensureEngineForSource();
      }
      await installMarketplaceExtension(item.id);
      if (isSource && item.main_url) {
        const info = (await listPlugins()).find((p) => p.id === item.id);
        if (info?.needs_engine) await ensureEngineForSource();
      }
      if ((item.kind ?? "source") === "theme" && item.theme_vars) {
        applyCustomThemeVars(item.theme_vars, item.color_scheme);
      }
      if ((item.kind ?? "source") === "language" && item.locale_code && item.locale_name && item.locale_dict) {
        registerLocale(item.locale_code, item.locale_name, item.locale_dict);
        setLang(item.locale_code);
      }
      await loadAll();
      select(item.id);
      if (item.login_url) setJustInstalledId(item.id);
      onPluginsChanged();
    } catch (e) {
      setStatusMsg(String(e));
    } finally {
      setBusyId("");
    }
  }

  async function handleUninstallExt(id: string) {
    const gone = plugins.find((p) => p.id === id);
    const name = gone?.name ?? id;
    if (!(await askConfirm(t("ext.confirmUninstall", { name }), { kind: "warning" }))) return;
    setBusyId(id);
    setStatusMsg("");
    try {
      await uninstallMarketplaceExtension(id);
      // What it gave the app goes with it.
      if (gone?.theme_vars && isCustomThemeApplied(gone.theme_vars)) applyTheme(loadTheme(), false);
      if (gone?.locale_code) removeLocale(gone.locale_code);
      await loadAll();
      // Shown again from the marketplace, or the app's own when it is not there.
      select(market.some((m) => m.id === id) ? id : "local");
      onPluginsChanged();
    } catch (e) {
      setStatusMsg(String(e));
    } finally {
      setBusyId("");
    }
  }

  const marketById = useMemo(() => new Map(market.map((m) => [m.id, m])), [market]);
  const installedIds = useMemo(() => new Set(plugins.map((p) => p.id)), [plugins]);

  const matchQuery = useCallback(
    (name: string, desc: string, domains: string[], author: string, kind: ExtensionKind, tags: string[] = []) => {
      if (kindFilter !== "all" && kind !== kindFilter) return false;
      const q = query.trim().toLowerCase();
      if (!q) return true;
      return `${name} ${desc} ${author} ${domains.join(" ")} ${tags.join(" ")}`.toLowerCase().includes(q);
    },
    [query, kindFilter],
  );

  const filteredInstalled = useMemo(
    () =>
      plugins.filter((p) => {
        const displayName = p.id === "local" ? t("ext.localName") : p.name;
        const displayDesc = p.id === "local" ? t("ext.localDesc") : p.description;
        return matchQuery(displayName, displayDesc, p.domains, p.author, p.kind ?? "source", p.tags ?? []);
      }),
    [plugins, matchQuery, t],
  );

  const filteredMarketplace = useMemo(
    () =>
      market.filter(
        (m) =>
          !installedIds.has(m.id) &&
          matchQuery(m.name, m.description, m.domains, m.author, m.kind ?? "source", m.tags ?? []),
      ),
    [market, installedIds, matchQuery],
  );

  const selected: SelectedItem | null = useMemo(() => {
    const inst = plugins.find((p) => p.id === selectedId);
    if (inst) return { origin: "installed", plugin: inst, market: marketById.get(inst.id) };
    const mkt = market.find((m) => m.id === selectedId);
    if (mkt) return { origin: "marketplace", market: mkt };
    if (filteredInstalled[0]) {
      const p = filteredInstalled[0];
      return { origin: "installed", plugin: p, market: marketById.get(p.id) };
    }
    if (filteredMarketplace[0]) {
      return { origin: "marketplace", market: filteredMarketplace[0] };
    }
    return null;
  }, [selectedId, plugins, market, marketById, filteredInstalled, filteredMarketplace]);

  const kindLabel = (k: ExtensionKind) =>
    k === "theme" ? t("ext.kindTheme") : k === "language" ? t("ext.kindLanguage") : t("ext.kindSource");

  return (
    <div className="ext-vscode-shell">
      {/* Left Sidebar: Search + Installed + Marketplace */}
      <aside className="ext-list-pane">
        <div className="ext-list-top">
          <div className="ext-search-row">
            <div style={{ position: "relative", flex: 1, minWidth: 0 }}>
              <SearchIcon size={14} className="search-icon" />
              <input
                className="field-input"
                style={{ paddingLeft: 32 }}
                placeholder={t("ext.searchPlaceholder")}
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
            </div>
            <button
              className="ghost-btn icon-only"
              disabled={loadingMarket}
              onClick={() => void loadAll()}
              title={t("ext.refresh")}
            >
              <RefreshIcon size={15} className={loadingMarket ? "spin" : ""} />
            </button>
          </div>

          <div className="ext-filter-pills">
            {(
              [
                ["all", t("ext.filterAll")],
                ["source", t("ext.filterSource")],
                ["theme", t("ext.filterTheme")],
                ["language", t("ext.filterLanguage")],
              ] as const
            ).map(([k, label]) => (
              <button
                key={k}
                className={`ext-pill${kindFilter === k ? " active" : ""}`}
                onClick={() => setKindFilter(k)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        <div className="ext-scroll">
          {/* Installed accordion */}
          <button className="ext-group-head" onClick={() => setInstalledOpen((o) => !o)}>
            <span>{installedOpen ? "▾" : "▸"} {t("ext.installed")}</span>
            <span className="ext-count-badge">{filteredInstalled.length}</span>
          </button>
          {installedOpen && (
            <div className="ext-items">
              {filteredInstalled.map((p) => {
                const displayName = p.id === "local" ? t("ext.localName") : p.name;
                const displayDesc = p.id === "local" ? t("ext.localDesc") : p.description;
                const active = selected?.origin === "installed" && selected.plugin.id === p.id;
                const hasUpdate = marketById.get(p.id)?.has_update;
                return (
                  <button
                    key={p.id}
                    className={`ext-row${active ? " active" : ""}`}
                    onClick={() => select(p.id)}
                  >
                    <ExtAvatar id={p.id} name={displayName} kind={p.kind ?? "source"} iconSvg={p.icon_svg ?? marketById.get(p.id)?.icon_svg} />
                    <div className="ext-row-body">
                      <div className="ext-row-title">
                        <span>{displayName}</span>
                        {hasUpdate && <span className="ext-dot-update" />}
                      </div>
                      <div className="ext-row-desc">{displayDesc}</div>
                      <div className="ext-row-meta">
                        <span>{p.author}</span>
                        <span>· {p.id === "local" ? t("ext.alwaysOn") : p.enabled ? t("ext.enabledBadge") : t("ext.disabledBadge")}</span>
                      </div>
                    </div>
                  </button>
                );
              })}
            </div>
          )}

          {/* Marketplace accordion */}
          <button className="ext-group-head" onClick={() => setMarketOpen((o) => !o)}>
            <span>{marketOpen ? "▾" : "▸"} {t("ext.marketplace")}</span>
            <span className="ext-count-badge">{filteredMarketplace.length}</span>
          </button>
          {marketOpen && (
            <div className="ext-items">
              {marketError ? (
                <div className="ext-market-note">
                  <p>{marketError}</p>
                  <button className="btn" onClick={onOpenSettings}>
                    <SettingsIcon size={13} />
                    <span>{t("ext.openSettingsRegistry")}</span>
                  </button>
                </div>
              ) : filteredMarketplace.length === 0 ? (
                <div className="ext-market-note">
                  <p>{loadingMarket ? "..." : t("ext.emptyMarket")}</p>
                </div>
              ) : (
                filteredMarketplace.map((m) => {
                  const active = selected?.origin === "marketplace" && selected.market.id === m.id;
                  return (
                    <button
                      key={m.id}
                      className={`ext-row${active ? " active" : ""}`}
                      onClick={() => select(m.id)}
                    >
                      <ExtAvatar id={m.id} name={m.name} kind={m.kind ?? "source"} iconSvg={m.icon_svg} />
                      <div className="ext-row-body">
                        <div className="ext-row-title">
                          <span>{m.name}</span>
                        </div>
                        <div className="ext-row-desc">{m.description}</div>
                        <div className="ext-row-meta">
                          <span>{m.author}</span>
                          <span>· v{m.version}</span>
                        </div>
                      </div>
                    </button>
                  );
                })
              )}
            </div>
          )}
        </div>
      </aside>

      {/* Right Detail Pane */}
      <section className="ext-detail-pane">
        {!selected ? (
          <div className="ext-detail-empty">
            <PuzzleIcon size={32} />
            <p>{t("ext.noSelection")}</p>
          </div>
        ) : (() => {
          const isInst = selected.origin === "installed";
          const id = isInst ? selected.plugin.id : selected.market.id;
          const kind: ExtensionKind = isInst
            ? (selected.plugin.kind ?? "source")
            : (selected.market.kind ?? "source");
          const name = id === "local" ? t("ext.localName") : (isInst ? selected.plugin.name : selected.market.name);
          const desc = id === "local" ? t("ext.localDesc") : (isInst ? selected.plugin.description : selected.market.description);
          const author = isInst ? selected.plugin.author : selected.market.author;
          const version = isInst ? selected.plugin.version : selected.market.version;
          const domains = isInst ? selected.plugin.domains : selected.market.domains;
          const loginUrl = isInst
            ? (selected.plugin.login_url ?? selected.market?.login_url ?? null)
            : (selected.market.login_url ?? null);
          const readmeText = isInst
            ? (selected.plugin.readme ?? selected.market?.readme ?? null)
            : (selected.market.readme ?? null);
          const changelogText = isInst
            ? (selected.plugin.changelog ?? selected.market?.changelog ?? null)
            : (selected.market.changelog ?? null);
          const themeVars = isInst
            ? (selected.plugin.theme_vars ?? selected.market?.theme_vars ?? null)
            : (selected.market.theme_vars ?? null);
          const colorScheme = isInst
            ? (selected.plugin.color_scheme ?? selected.market?.color_scheme ?? null)
            : (selected.market.color_scheme ?? null);
          const license = isInst
            ? (selected.plugin.license || selected.market?.license || null)
            : (selected.market.license || null);
          const iconSvg = isInst
            ? (selected.plugin.icon_svg ?? selected.market?.icon_svg ?? null)
            : (selected.market.icon_svg ?? null);
          const localeCode = isInst
            ? (selected.plugin.locale_code ?? selected.market?.locale_code ?? null)
            : (selected.market.locale_code ?? null);
          const localeName = isInst
            ? (selected.plugin.locale_name ?? selected.market?.locale_name ?? null)
            : (selected.market.locale_name ?? null);
          const localeDict = isInst
            ? (selected.plugin.locale_dict ?? selected.market?.locale_dict ?? null)
            : (selected.market.locale_dict ?? null);
          const marketItem = selected.market;
          const canSearch = isInst ? selected.plugin.capabilities.search : !!selected.market.search_prefix;
          const canRecommend = isInst ? selected.plugin.capabilities.recommend : !!selected.market.search_prefix;
          const canDownload = isInst ? selected.plugin.capabilities.download : kind === "source";
          const hasFeed = isInst && !!selected.plugin.capabilities.feed;
          const feedLogin = isInst && !!selected.plugin.capabilities.feed_login;
          // An update waiting for review shows what the new version asks for.
          const showNew = !isInst || !!marketItem?.update_needs_review;
          const permissions = (showNew ? marketItem?.permissions : selected.plugin.permissions) ?? [];
          const extraHosts = (showNew ? marketItem?.hosts : selected.plugin.hosts) ?? [];
          const runtime = isInst
            ? selected.plugin.runtime
            : selected.market.main_url
              ? "js"
              : undefined;

          return (
            <>
              <div className="ext-detail-head">
                <ExtAvatar id={id} name={name} kind={kind} iconSvg={iconSvg} large />
                <div className="ext-detail-head-info">
                  <div className="ext-detail-title-row">
                    <h2>{name}</h2>
                    <span className="pill-tag">v{version}</span>
                    <span className="pill-tag">{kindLabel(kind)}</span>
                    {id === "local" && <span className="pill-tag">{t("ext.defaultTag")}</span>}
                  </div>
                  <div className="ext-detail-author">
                    {author}{license ? ` · ${license}` : ""}
                  </div>
                  <p className="ext-detail-desc">{desc}</p>

                  {isInst && marketItem?.has_update && marketItem.update_needs_review && (
                    <p className="ext-review-note">{t("ext.updateNeedsReview")}</p>
                  )}
                  <div className="ext-detail-actions">
                    {isInst ? (
                      <>
                        {id === "local" ? (
                          <button className="btn" disabled>
                            <CheckIcon size={14} />
                            <span>{t("ext.alwaysOn")}</span>
                          </button>
                        ) : (
                          // Themes and languages are applied, not switched on.
                          (kind === "source" || !selected.plugin.enabled) && (
                            <button
                              className={`btn ${selected.plugin.enabled ? "" : "accent"}`}
                              onClick={() => void togglePlugin(id, !selected.plugin.enabled)}
                            >
                              <span>{selected.plugin.enabled ? t("ext.disable") : t("ext.enable")}</span>
                            </button>
                          )
                        )}
                        {marketItem?.has_update && (
                          <button
                            className="btn accent"
                            disabled={!!busyId || marketItem.compatible === false}
                            title={marketItem.compatible === false ? t("ext.incompatible") : undefined}
                            onClick={() => void handleInstallExt(marketItem)}
                          >
                            <RefreshIcon size={14} />
                            <span>{busyId === id ? "..." : `${t("ext.update")} v${marketItem.version}`}</span>
                          </button>
                        )}
                        {!BUILTIN_IDS.has(id) && (
                          <label className="ext-auto-update" title={t("ext.autoUpdateDesc")}>
                            <input
                              type="checkbox"
                              checked={autoUpdate}
                              onChange={(e) => {
                                const on = e.target.checked;
                                setAutoUpdate(on);
                                setPref(`plugin.${id}.auto_update`, on ? "1" : "0");
                              }}
                            />
                            <span>{t("ext.autoUpdate")}</span>
                          </label>
                        )}
                        {!BUILTIN_IDS.has(id) && (
                          <button
                            className="btn"
                            disabled={!!busyId}
                            onClick={() => void handleUninstallExt(id)}
                          >
                            <TrashIcon size={14} />
                            <span>{busyId === id ? "..." : t("ext.uninstall")}</span>
                          </button>
                        )}
                        {loginUrl && (
                          <button
                            className="btn"
                            onClick={() => void openExternalUrl(loginUrl).catch((e) => setStatusMsg(String(e)))}
                          >
                            <GlobeIcon size={14} />
                            <span>{t("ext.openLoginPage")}</span>
                          </button>
                        )}
                        {kind === "theme" && themeVars && (
                          <>
                            <button
                              className="btn accent"
                              onClick={() => applyCustomThemeVars(themeVars, colorScheme)}
                            >
                              <PaletteIcon size={14} />
                              <span>{t("ext.applyTheme")}</span>
                            </button>
                            <button
                              className="btn"
                              onClick={() => applyTheme(loadTheme(), false)}
                            >
                              <span>{t("ext.revertTheme")}</span>
                            </button>
                          </>
                        )}
                        {kind === "language" && localeCode && localeName && localeDict && (
                          <button
                            className="btn accent"
                            onClick={() => {
                              registerLocale(localeCode, localeName, localeDict);
                              setLang(localeCode);
                            }}
                          >
                            <GlobeIcon size={14} />
                            <span>{t("ext.applyLang")}</span>
                          </button>
                        )}
                      </>
                    ) : (
                      <button
                        className="btn accent"
                        disabled={!!busyId || selected.market.compatible === false}
                        title={selected.market.compatible === false ? t("ext.incompatible") : undefined}
                        onClick={() => void handleInstallExt(selected.market)}
                      >
                        <DownloadIcon size={14} />
                        <span>
                          {busyId === id
                            ? "..."
                            : selected.market.compatible === false
                              ? t("ext.incompatible")
                              : t("ext.install")}
                        </span>
                      </button>
                    )}
                  </div>
                  {statusMsg && <div className="setting-desc" style={{ marginTop: 8 }}>{statusMsg}</div>}
                </div>
              </div>

              <div className="ext-detail-tabs">
                <button
                  className={detailTab === "details" ? "active" : ""}
                  onClick={() => setDetailTab("details")}
                >
                  {t("ext.tabDetails")}
                </button>
                {kind === "source" && (
                  <button
                    className={detailTab === "features" ? "active" : ""}
                    onClick={() => setDetailTab("features")}
                  >
                    {t("ext.tabFeatures")}
                  </button>
                )}
                <button
                  className={detailTab === "changelog" ? "active" : ""}
                  onClick={() => setDetailTab("changelog")}
                >
                  {t("ext.tabChangelog")}
                </button>
                {isInst && (selected.plugin.settings?.length ?? 0) > 0 && (
                  <button
                    className={detailTab === "settings" ? "active" : ""}
                    onClick={() => setDetailTab("settings")}
                  >
                    {t("ext.tabSettings")}
                  </button>
                )}
                {isInst && kind === "source" && id !== "local" && (
                  <button
                    className={detailTab === "logs" ? "active" : ""}
                    onClick={() => setDetailTab("logs")}
                  >
                    {t("ext.tabLogs")}
                  </button>
                )}
              </div>

              <div className="ext-detail-body">
                {detailTab === "details" ? (
                  <>
                    {isInst && loginUrl && (
                      <div className="ext-auth-card">
                        <div className="ext-auth-head">
                          <div>
                            <div className="setting-label" style={{ display: "flex", alignItems: "center", gap: 8 }}>
                              <span>{t("ext.accountTitle")}</span>
                              {caps.browser_cookies && (
                                <span className="pill-tag">
                                  {extCookies !== "default" && extCookies !== "none"
                                    ? t("ext.linkedAs", { browser: extCookies[0].toUpperCase() + extCookies.slice(1) })
                                    : t("ext.notLinked")}
                                </span>
                              )}
                            </div>
                            <div className="setting-desc">
                              {justInstalledId === id ? t("ext.justInstalledAuth") : t("ext.accountHint")}
                            </div>
                          </div>
                        </div>
                        <div className="ext-auth-controls">
                          <button
                            className="btn accent"
                            onClick={() => void openExternalUrl(loginUrl).catch((e) => setStatusMsg(String(e)))}
                          >
                            <GlobeIcon size={14} />
                            <span>{t("ext.openLoginPage")}</span>
                          </button>
                          {caps.browser_cookies && (
                            <select
                              className="setting-select"
                              value={extCookies}
                              onChange={(e) => {
                                const v = e.target.value;
                                setExtCookies(v);
                                setPref(`plugin.${id}.cookies_browser`, v);
                                if (justInstalledId === id) setJustInstalledId("");
                              }}
                            >
                              <option value="default">{t("ext.useDefaultBrowser")}</option>
                              <option value="none">{t("ext.cookiesNone")}</option>
                              <option value="edge">Microsoft Edge</option>
                              <option value="chrome">Google Chrome</option>
                              <option value="brave">Brave</option>
                              <option value="firefox">Firefox</option>
                            </select>
                          )}
                          {caps.browser_cookies && extCookies !== "default" && extCookies !== "none" && (
                            <button
                              className="btn"
                              onClick={() => {
                                setExtCookies("none");
                                setPref(`plugin.${id}.cookies_browser`, "none");
                              }}
                            >
                              {t("ext.disconnect")}
                            </button>
                          )}
                        </div>
                      </div>
                    )}
                    {themeVars && (
                      <div className="ext-detail-block" style={{ marginBottom: 18 }}>
                        <h4>{t("ext.themePalette")}</h4>
                        <div className="ext-domain-list">
                          {Object.entries(themeVars).map(([k, v]) => (
                            <span key={k} className="ext-domain-chip" style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                              <i style={{ width: 12, height: 12, borderRadius: "50%", background: v, display: "inline-block", border: "1px solid var(--border)" }} />
                              <span>{k}</span>
                            </span>
                          ))}
                        </div>
                      </div>
                    )}
                    {readmeText ? (
                      <MarkdownView content={readmeText} />
                    ) : (
                      <p className="ext-body-p">{desc}</p>
                    )}
                    {(permissions.length > 0 || runtime === "js") && (
                      <div className="ext-detail-block">
                        <h4>{t("ext.permissions")}</h4>
                        <ul className="ext-feat-list">
                          {permissions.length === 0 && (
                            <li><CheckIcon size={14} /> <span>{t("ext.permNone")}</span></li>
                          )}
                          {permissions.includes("network") && (
                            <li>
                              <GlobeIcon size={14} />{" "}
                              <span>
                                {t("ext.permNetwork", { hosts: [...((showNew ? marketItem?.domains : null) ?? domains), ...extraHosts].join(", ") })}
                              </span>
                            </li>
                          )}
                          {permissions.includes("storage") && (
                            <li><CheckIcon size={14} /> <span>{t("ext.permStorage")}</span></li>
                          )}
                          {permissions.includes("local_network") && (
                            <li><GlobeIcon size={14} /> <span>{t("ext.permLocalNetwork")}</span></li>
                          )}
                        </ul>
                      </div>
                    )}
                    {domains.length > 0 && (
                      <div className="ext-detail-block">
                        <h4>{t("ext.supportedDomains")}</h4>
                        <div className="ext-domain-list">
                          {domains.map((d) => (
                            <span key={d} className="ext-domain-chip">{d}</span>
                          ))}
                        </div>
                        {(() => {
                          const sources = plugins.filter((p) => (p.kind ?? "source") === "source");
                          const shared = sharedDomains(
                            {
                              id,
                              name,
                              domains,
                              // One not installed yet would be enabled once installed.
                              enabled: isInst ? selected.plugin.enabled : true,
                            },
                            sources,
                          );
                          if (!shared || kind !== "source") return null;
                          return (
                            <p className="ext-shared-domains" role="note">
                              {t("ext.sharedDomains", {
                                others: shared.others
                                  .map((o) => `${o.name} (${o.domains.join(", ")})`)
                                  .join("; "),
                                first: shared.pastedOpensWith ?? "—",
                              })}
                            </p>
                          );
                        })()}
                      </div>
                    )}
                  </>
                ) : detailTab === "changelog" ? (
                  <MarkdownView content={changelogText || `## v${version}`} />
                ) : detailTab === "logs" ? (
                  <ExtensionLogs id={id} />
                ) : detailTab === "settings" ? (
                  <ExtensionSettings key={`${id}@${version}`} id={id} />
                ) : (
                  <ul className="ext-feat-list">
                    <li><CheckIcon size={14} /> <span>{t("ext.featStream")}</span></li>
                    {canSearch && <li><CheckIcon size={14} /> <span>{t("ext.featSearch")}</span></li>}
                    {canRecommend && <li><CheckIcon size={14} /> <span>{t("ext.featRecommend")}</span></li>}
                    {hasFeed && (
                      <li>
                        <CheckIcon size={14} />{" "}
                        <span>{t(feedLogin ? "ext.featFeedLogin" : "ext.featFeed", { name })}</span>
                      </li>
                    )}
                    {canDownload && <li><CheckIcon size={14} /> <span>{t("ext.featDownload")}</span></li>}
                  </ul>
                )}
              </div>
            </>
          );
        })()}
      </section>
    </div>
  );
}
