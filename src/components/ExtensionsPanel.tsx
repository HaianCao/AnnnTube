import { useCallback, useEffect, useMemo, useState } from "react";
import { pickText, useI18n, type I18nKey } from "../i18n";
import { useCapabilities } from "../capabilities";
import { askConfirm } from "../dialogs";
import {
  fetchMarketplaceExtensions,
  getEngineStatus,
  getSetting,
  installMarketplaceExtension,
  installYtdlpEngine,
  listPlugins,
  setPluginEnabled,
  uninstallMarketplaceExtension,
} from "../api";
import { setPref } from "../prefs";
import { applyExtensionTheme, useThemeInUse } from "../theme";
import { chooseSubtitleStyle, useSubtitleStyles } from "../subtitleStyle";
import { AccountCard } from "./AccountCard";
import { ExtAvatar } from "./ExtAvatar";
import { MarkdownView } from "./MarkdownView";
import { SubtitlePreview } from "./SubtitlePreview";
import { ExtensionLogs } from "./ExtensionLogs";
import { ExtensionSettings } from "./ExtensionSettings";
import { sharedDomains } from "../extensionDomains";
import type { ExtensionKind, MarketplaceItem, PluginInfo } from "../types";
import {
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

/** A registry's tag for a source that suits someone who has none yet. */
const STARTER_TAG = "starter";

/** A theme of subtitles only, or one of the app that has them too. */
const subtitlesLabel = (e: Pick<PluginInfo, "theme_vars">): I18nKey =>
  e.theme_vars ? "ext.withSubtitles" : "ext.themeSubtitles";

type SelectedItem =
  | { origin: "installed"; plugin: PluginInfo; market?: MarketplaceItem }
  | { origin: "marketplace"; market: MarketplaceItem };

export function ExtensionsPanel({ onPluginsChanged, onOpenSettings }: Props) {
  const { lang, setLang, registerLocale, removeLocale, t } = useI18n();
  const caps = useCapabilities();
  const themeInUse = useThemeInUse();
  const subStyles = useSubtitleStyles();
  const [plugins, setPlugins] = useState<PluginInfo[]>([]);
  const [market, setMarket] = useState<MarketplaceItem[]>([]);
  const [marketError, setMarketError] = useState("");
  const [query, setQuery] = useState("");
  const [kindFilter, setKindFilter] = useState<"all" | ExtensionKind>("all");
  /** Of the themes: those for the app, or those for subtitles. */
  const [themePart, setThemePart] = useState<"all" | "app" | "subtitles">("all");
  const [loadingMarket, setLoadingMarket] = useState(false);
  const [busyId, setBusyId] = useState("");
  const [statusMsg, setStatusMsg] = useState("");
  const [selectedId, setSelectedId] = useState<string>("local");
  const [detailTab, setDetailTab] = useState<"details" | "features" | "changelog" | "logs" | "settings">("details");
  const [installedOpen, setInstalledOpen] = useState(true);
  const [marketOpen, setMarketOpen] = useState(true);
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

  /** Installs or updates it. A theme or language is put to use when new; the
   * theme in use follows an update by itself (see `syncExtensionTheme`). */
  async function handleInstallExt(item: MarketplaceItem) {
    const old = plugins.find((p) => p.id === item.id);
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
      if (!old && item.kind === "theme") {
        // Subtitles that come with a theme show by themselves, unless another
        // style was chosen for them.
        if (item.theme_vars) applyExtensionTheme(item);
        else if (item.subtitle_style) chooseSubtitleStyle(`ext:${item.id}`);
      }
      if ((item.kind ?? "source") === "language" && item.locale_code && item.locale_name && item.locale_dict) {
        registerLocale(item.locale_code, item.locale_name, item.locale_dict);
        if (!old || old.locale_code === lang) setLang(item.locale_code);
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
    if (!(await askConfirm(t("ext.confirmUninstall", { name })))) return;
    setBusyId(id);
    setStatusMsg("");
    try {
      await uninstallMarketplaceExtension(id);
      // What it gave the app goes with it.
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
    (e: PluginInfo | MarketplaceItem, name: string, desc: string) => {
      if (kindFilter !== "all" && (e.kind ?? "source") !== kindFilter) return false;
      if (kindFilter === "theme" && themePart !== "all" && !(themePart === "app" ? e.theme_vars : e.subtitle_style)) return false;
      const q = query.trim().toLowerCase();
      if (!q) return true;
      return `${name} ${desc} ${e.author} ${e.domains.join(" ")} ${(e.tags ?? []).join(" ")}`.toLowerCase().includes(q);
    },
    [query, kindFilter, themePart],
  );

  // In the user's language where the extension has it; one installed before it
  // had is told by the registry.
  const describe = useCallback(
    (e: { id: string; description: string; description_i18n?: Record<string, string> }) =>
      pickText({ en: e.description, ...(e.description_i18n ?? marketById.get(e.id)?.description_i18n) }, lang),
    [marketById, lang],
  );

  const filteredInstalled = useMemo(
    () =>
      plugins.filter((p) => {
        const displayName = p.id === "local" ? t("ext.localName") : p.name;
        const displayDesc = p.id === "local" ? t("ext.localDesc") : describe(p);
        return matchQuery(p, displayName, displayDesc);
      }),
    [plugins, matchQuery, describe, t],
  );

  const filteredMarketplace = useMemo(
    () =>
      market.filter(
        (m) =>
          !installedIds.has(m.id) &&
          matchQuery(m, m.name, describe(m)),
      ),
    [market, installedIds, matchQuery, describe],
  );

  // The source the guided tour points a new user at: the registry marks it, else
  // the first one that can be searched.
  const starterId = useMemo(() => {
    const sources = filteredMarketplace.filter((m) => (m.kind ?? "source") === "source" && m.compatible !== false);
    return (sources.find((m) => m.tags?.includes(STARTER_TAG)) ?? sources.find((m) => m.search_prefix) ?? sources[0])?.id;
  }, [filteredMarketplace]);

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

  /** Whether subtitles look as this extension has them. */
  const subtitlesOf = (id: string) =>
    subStyles.chosen.id === `ext:${id}` || (subStyles.chosen.id === "theme" && subStyles.themed === id);

  /** What the list says of an installed one. Of the themes and languages one is
   * in use, which matters more than that the others are on. */
  const statusOf = (p: PluginInfo): I18nKey | null => {
    if (p.id === "local") return "ext.alwaysOn";
    if (!p.enabled) return "ext.disabledBadge";
    if (["source", "captions"].includes(p.kind ?? "source")) return "ext.enabledBadge";
    const inUse =
      p.kind === "theme" ? ("extension" in themeInUse && themeInUse.extension === p.id) || subtitlesOf(p.id) : p.locale_code === lang;
    return inUse ? "ext.inUse" : null;
  };

  const kindLabel = (k: ExtensionKind) =>
    k === "theme" ? t("ext.kindTheme") : k === "language" ? t("ext.kindLanguage") : k === "captions" ? t("ext.kindCaptions") : t("ext.kindSource");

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
                ["captions", t("ext.filterCaptions")],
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
          {kindFilter === "theme" && (
            <div className="ext-filter-pills ext-filter-sub" role="group" aria-label={t("ext.filterTheme")}>
              {(
                [
                  ["all", t("ext.filterAll")],
                  ["app", t("ext.themeApp")],
                  ["subtitles", t("ext.themeSubtitles")],
                ] as const
              ).map(([k, label]) => (
                <button
                  key={k}
                  className={`ext-pill${themePart === k ? " active" : ""}`}
                  aria-pressed={themePart === k}
                  onClick={() => setThemePart(k)}
                >
                  {label}
                </button>
              ))}
            </div>
          )}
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
                const displayDesc = p.id === "local" ? t("ext.localDesc") : describe(p);
                const active = selected?.origin === "installed" && selected.plugin.id === p.id;
                const status = statusOf(p);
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
                        {p.subtitle_style && <span>· {t(subtitlesLabel(p))}</span>}
                        {status && <span>· {t(status)}</span>}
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
                      data-tour={m.id === starterId ? "source" : undefined}
                      data-tour-name={m.name}
                      onClick={() => select(m.id)}
                    >
                      <ExtAvatar id={m.id} name={m.name} kind={m.kind ?? "source"} iconSvg={m.icon_svg} />
                      <div className="ext-row-body">
                        <div className="ext-row-title">
                          <span>{m.name}</span>
                        </div>
                        <div className="ext-row-desc">{describe(m)}</div>
                        <div className="ext-row-meta">
                          <span>{m.author}</span>
                          <span>· v{m.version}</span>
                          {m.subtitle_style && <span>· {t(subtitlesLabel(m))}</span>}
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
          const desc = id === "local" ? t("ext.localDesc") : describe(isInst ? selected.plugin : selected.market);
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
          const subtitleStyle = (isInst ? selected.plugin.subtitle_style : selected.market.subtitle_style) ?? null;
          const themeInUseHere = "extension" in themeInUse && themeInUse.extension === id;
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
          // Nothing to browse: videos of this source open by their link. What a
          // script offers is known once it is installed.
          const linkOnly =
            kind === "source" && id !== "local" && !canSearch && !canRecommend && !hasFeed && (isInst || !marketItem?.main_url);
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
                    {subtitleStyle && <span className="pill-tag">{t(subtitlesLabel({ theme_vars: themeVars }))}</span>}
                    {id === "local" && <span className="pill-tag">{t("ext.defaultTag")}</span>}
                    {linkOnly && <span className="pill-tag">{t("ext.linkOnly")}</span>}
                  </div>
                  <div className="ext-detail-author">
                    {author}{license ? ` · ${license}` : ""}
                  </div>
                  <p className="ext-detail-desc">{desc}</p>
                  {linkOnly && <p className="ext-review-note">{t("ext.linkOnlyNote")}</p>}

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
                          (kind === "source" || kind === "captions" || !selected.plugin.enabled) && (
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
                        {kind === "theme" && themeVars && (
                          <button
                            className="btn accent"
                            disabled={themeInUseHere}
                            onClick={() => applyExtensionTheme(selected.plugin)}
                          >
                            {themeInUseHere ? <CheckIcon size={14} /> : <PaletteIcon size={14} />}
                            <span>{t(themeInUseHere ? "ext.inUse" : "ext.applyTheme")}</span>
                          </button>
                        )}
                        {subtitleStyle && (
                          <button
                            className="btn accent"
                            disabled={!selected.plugin.enabled || subtitlesOf(id)}
                            onClick={() => chooseSubtitleStyle(`ext:${id}`)}
                          >
                            {subtitlesOf(id) ? <CheckIcon size={14} /> : <PaletteIcon size={14} />}
                            <span>{t(subtitlesOf(id) ? "ext.subtitlesInUse" : "ext.applySubtitles")}</span>
                          </button>
                        )}
                        {kind === "language" && localeCode && localeName && localeDict && (
                          <button
                            className="btn accent"
                            disabled={localeCode === lang}
                            onClick={() => {
                              registerLocale(localeCode, localeName, localeDict);
                              setLang(localeCode);
                            }}
                          >
                            {localeCode === lang ? <CheckIcon size={14} /> : <GlobeIcon size={14} />}
                            <span>{t(localeCode === lang ? "ext.inUse" : "ext.applyLang")}</span>
                          </button>
                        )}
                      </>
                    ) : (
                      <button
                        className="btn accent"
                        data-tour={kind !== "source" ? undefined : busyId ? "installing" : "install"}
                        data-tour-name={name}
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
                {isInst && (kind === "source" || kind === "captions") && id !== "local" && (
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
                      <AccountCard
                        id={id}
                        name={name}
                        loginUrl={loginUrl}
                        inApp={!!selected.plugin.login_cookie}
                        justInstalled={justInstalledId === id}
                      />
                    )}
                    {themeVars && (
                      <div className="ext-detail-block" style={{ marginBottom: 18 }}>
                        <h4>{t("ext.themePalette")}</h4>
                        <div className="ext-domain-list">
                          {Object.entries(themeVars).sort().map(([k, v]) => (
                            <span key={k} className="ext-domain-chip" style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                              <i style={{ width: 12, height: 12, borderRadius: "50%", background: v, display: "inline-block", border: "1px solid var(--border)" }} />
                              <span>{k}</span>
                            </span>
                          ))}
                        </div>
                      </div>
                    )}
                    {subtitleStyle && (
                      <div className="ext-detail-block" style={{ marginBottom: 18 }}>
                        <h4>{t("subs.title")}</h4>
                        <SubtitlePreview style={subtitleStyle} large />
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
                          {permissions.includes("account") && (
                            <li><CheckIcon size={14} /> <span>{t("ext.permAccount")}</span></li>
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
