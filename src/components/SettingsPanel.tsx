import { useCallback, useEffect, useMemo, useState, type CSSProperties } from "react";
import {
  clearHistory,
  clearThumbsCache,
  clearWorkCache,
  fmtSize,
  getAppPaths,
  getEngineStatus,
  getSetting,
  getStorageStats,
  setRegistryUrl as saveRegistryUrl,
  updateYtdlpEngine,
} from "../api";
import { saveEnhance, storedEnhance, type EnhanceMode } from "../enhance";
import { artUrl, decorIsOn, useThemeDecor } from "../decor";
import { chooseSubtitleStyle, useSubtitleStyles } from "../subtitleStyle";
import { SubtitlePreview } from "./SubtitlePreview";
import { COMPRESS_PRESET_KEY, DECOR_KEY, MUTED_KEY, setPref, storedPreset, storedVolume, VOLUME_KEY } from "../prefs";
import { applyExtensionTheme, applyTheme, baseTheme, safeThemeVars, THEMES, useThemeInUse } from "../theme";
import { useI18n } from "../i18n";
import { isCompressed } from "../paths";
import { useCapabilities } from "../capabilities";
import { askConfirm } from "../dialogs";
import type { CompressPreset, EngineStatus, PluginInfo, StorageStats, VideoItem } from "../types";
import { BackupCard } from "./BackupCard";
import { BrowserCookies } from "./BrowserCookies";
import { HiddenRecsCard } from "./HiddenRecsCard";
import { SearchSettingsCard } from "./SearchSettingsCard";
import { SourceList } from "./SourceList";
import {
  CheckIcon,
  FolderIcon,
  GlobeIcon,
  HardDriveIcon,
  PaletteIcon,
  RefreshIcon,
  SparklesIcon,
  TrashIcon,
} from "./Icons";

interface Props {
  /** The themes of extensions, beside the app's own. */
  themes: PluginInfo[];
  /** The sources that extensions add, on or off. */
  sources: PluginInfo[];
  onSourcesChanged: () => void;
  root: string;
  videos: VideoItem[];
  onChooseFolder: () => void;
  onResetFolder: () => void;
  onRescan: () => void;
  onDeleteVideo: (item: VideoItem) => void;
  onResetAll: () => void;
  /** Opens the welcome page and the guided tour again. */
  onShowGuide: () => void;
  /** Shows a failure in the app's own message line. */
  onError: (msg: string) => void;
}

const COOKIES_KEY = "plugin.cookies_browser";
const REGISTRY_KEY = "plugin.registry_url";
/** Most yt-dlp searches at once; "" means no limit (see providers.rs). */
const SEARCH_LIMIT_KEY = "ytdlp_max_parallel";

/** A theme to choose, in its own colours: those of `base` with `colours`. */
function ThemeSwatch({
  name,
  note,
  base,
  colours,
  icon,
  active,
  onChoose,
}: {
  name: string;
  note: string;
  base: string;
  colours?: CSSProperties;
  icon?: string | null;
  active: boolean;
  onChoose: () => void;
}) {
  return (
    <button className={`theme-swatch${active ? " active" : ""}`} aria-pressed={active} onClick={onChoose}>
      <div className="theme-preview" data-theme={base} style={colours}>
        <span className="theme-bar" />
        <span className="theme-dots">
          <i />
          <i />
        </span>
        {icon && <img src={artUrl(icon)} alt="" />}
      </div>
      <div className="theme-meta">
        <span className="theme-name">{name}</span>
        <span className="theme-kind">{note}</span>
      </div>
      {active && (
        <span className="theme-check">
          <CheckIcon size={13} />
        </span>
      )}
    </button>
  );
}

export default function SettingsPanel({
  themes,
  sources,
  onSourcesChanged,
  root,
  videos,
  onChooseFolder,
  onResetFolder,
  onRescan,
  onDeleteVideo,
  onResetAll,
  onShowGuide,
  onError,
}: Props) {
  const { lang, setLang, availableLangs, t } = useI18n();
  const caps = useCapabilities();
  const themeDecor = useThemeDecor();
  const themeInUse = useThemeInUse();
  const subStyles = useSubtitleStyles();
  const [decorOn, setDecorOn] = useState(decorIsOn);
  const [dbDir, setDbDir] = useState("");
  const [defaultRoot, setDefaultRoot] = useState("");
  const [stats, setStats] = useState<StorageStats | null>(null);
  const [showFiles, setShowFiles] = useState(false);
  const [cookiesBrowser, setCookiesBrowser] = useState("none");
  const [registryUrl, setRegistryUrl] = useState("");
  // The registry in use: what the field goes back to when a change is declined.
  const [savedRegistryUrl, setSavedRegistryUrl] = useState("");
  const [searchLimit, setSearchLimit] = useState("");
  const [engine, setEngine] = useState<EngineStatus | null>(null);
  const [updatingEngine, setUpdatingEngine] = useState(false);

  function commitRegistryUrl() {
    const next = registryUrl.trim();
    if (next === savedRegistryUrl.trim()) return;
    void saveRegistryUrl(next)
      .then((agreed) => {
        const kept = agreed ? next : savedRegistryUrl;
        setSavedRegistryUrl(kept);
        setRegistryUrl(kept);
      })
      .catch((e) => {
        setRegistryUrl(savedRegistryUrl);
        onError(String(e));
      });
  }

  useEffect(() => {
    void getSetting(COOKIES_KEY).then((v) => setCookiesBrowser(v || "none")).catch(() => undefined);
    void getSetting(REGISTRY_KEY)
      .then((v) => {
        setRegistryUrl(v || "");
        setSavedRegistryUrl(v || "");
      })
      .catch(() => undefined);
    void getSetting(SEARCH_LIMIT_KEY)
      .then((v) => setSearchLimit(["2", "3", "4"].includes(v.trim()) ? v.trim() : ""))
      .catch(() => undefined);
    void getEngineStatus().then(setEngine).catch(() => undefined);
  }, []);
  const [enhance, setEnhance] = useState<EnhanceMode>(storedEnhance);
  const [volume, setVolume] = useState(storedVolume);
  const [preset, setPreset] = useState<CompressPreset>(storedPreset);
  const [histCleared, setHistCleared] = useState(false);
  const [cacheMsg, setCacheMsg] = useState("");

  const refreshStats = useCallback(() => {
    if (!root) return;
    void getStorageStats(root).then(setStats).catch(() => undefined);
  }, [root]);

  useEffect(() => {
    void getAppPaths().then((p) => {
      setDbDir(p.db_dir);
      setDefaultRoot(p.default_root);
    }).catch(() => undefined);
  }, []);

  useEffect(() => {
    refreshStats();
  }, [refreshStats, videos]);

  const totalBytes = useMemo(() => {
    if (!stats) return 0;
    return (
      stats.raw_bytes +
      stats.compressed_bytes +
      stats.work_bytes +
      stats.thumbs_bytes +
      stats.db_bytes
    );
  }, [stats]);

  const sortedBySize = useMemo(
    () => [...videos].sort((a, b) => b.size - a.size),
    [videos],
  );

  const pct = (bytes: number) => (totalBytes > 0 ? (bytes / totalBytes) * 100 : 0);

  return (
    <div className="settings-panel">
      <div className="settings-head">
        <h3>{t("settings.title")}</h3>
        <p className="settings-sub">{t("settings.sub")}</p>
      </div>

      {/* 1. Theme Mode & Language */}
      <section className="settings-card">
        <div className="settings-card-title">
          <PaletteIcon size={18} />
          <span>{t("settings.appearance")}</span>
        </div>
        <div>
          <div className="setting-label">{t("settings.language")}</div>
          <div className="setting-desc">{t("settings.languageDesc")}</div>
        </div>
        <div className="theme-grid lang-grid" role="group" aria-label={t("settings.language")}>
          {availableLangs.map((opt) => (
            <button
              key={opt.code}
              className={`theme-swatch lang-swatch${opt.code === lang ? " active" : ""}`}
              aria-pressed={opt.code === lang}
              onClick={() => setLang(opt.code)}
            >
              <span className="lang-code" aria-hidden="true">{opt.code.split("-")[0].toUpperCase()}</span>
              <span className="lang-text">
                <span className="theme-name" lang={opt.code}>{opt.name}</span>
                <span className="theme-kind">{t(opt.fromExtension ? "theme.fromExtension" : "settings.builtin")}</span>
              </span>
              {opt.code === lang && (
                <span className="theme-check">
                  <CheckIcon size={13} />
                </span>
              )}
            </button>
          ))}
        </div>
        <div className="setting-row" style={{ marginBottom: 12 }}>
          <div>
            <div className="setting-label">{t("settings.guide")}</div>
            <div className="setting-desc">{t("settings.guideDesc")}</div>
          </div>
          <button className="ghost-btn" onClick={onShowGuide}>{t("settings.guideBtn")}</button>
        </div>
        <div className="theme-grid" role="group" aria-label={t("settings.theme")}>
          {THEMES.map(({ id, kind }) => (
            <ThemeSwatch
              key={id}
              name={t(`theme.${id}`)}
              note={t(kind === "dark" ? "theme.kindDark" : "theme.kindLight")}
              base={id}
              active={"own" in themeInUse && themeInUse.own === id}
              onChoose={() => applyTheme(id)}
            />
          ))}
          {themes.map((th) => (
            <ThemeSwatch
              key={`ext:${th.id}`}
              name={th.name}
              note={t("theme.fromExtension")}
              base={baseTheme(th.color_scheme)}
              colours={safeThemeVars(th.theme_vars)}
              icon={th.icon_svg}
              active={"extension" in themeInUse && themeInUse.extension === th.id}
              onChoose={() => applyExtensionTheme(th)}
            />
          ))}
        </div>
        {themeDecor && (
          <div className="setting-row" style={{ marginTop: 14 }}>
            <div>
              <div className="setting-label">{t("settings.decor")}</div>
              <div className="setting-desc">{t("settings.decorDesc")}</div>
            </div>
            <input
              type="checkbox"
              className="setting-check"
              aria-label={t("settings.decor")}
              checked={decorOn}
              onChange={(e) => {
                setDecorOn(e.target.checked);
                setPref(DECOR_KEY, e.target.checked ? "on" : "off");
              }}
            />
          </div>
        )}
        <div style={{ marginTop: 14 }}>
          <div className="setting-label">{t("subs.title")}</div>
          <div className="setting-desc">{t("subs.desc")}</div>
        </div>
        <div className="theme-grid" role="group" aria-label={t("subs.title")}>
          {subStyles.options.map((o) => {
            const active = o.id === subStyles.chosen.id;
            return (
              <button
                key={o.id}
                className={`theme-swatch${active ? " active" : ""}`}
                aria-pressed={active}
                onClick={() => chooseSubtitleStyle(o.id)}
              >
                <SubtitlePreview style={o.style} />
                <div className="theme-meta">
                  <span className="theme-name">{"key" in o.label ? t(o.label.key) : o.label.name}</span>
                  {"name" in o.label && <span className="theme-kind">{t("theme.fromExtension")}</span>}
                </div>
                {active && (
                  <span className="theme-check">
                    <CheckIcon size={13} />
                  </span>
                )}
              </button>
            );
          })}
        </div>
      </section>

      {/* 2. Storage */}
      <section className="settings-card">
        <div className="settings-card-title">
          <HardDriveIcon size={18} />
          <span>{t("settings.storage")}</span>
          <span className="storage-total">{stats ? fmtSize(totalBytes) : t("settings.calculating")}</span>
        </div>

        {stats && (
          <>
            <div className="storage-bar" title={fmtSize(totalBytes)}>
              {stats.raw_bytes > 0 && (
                <div
                  className="storage-seg seg-raw"
                  style={{ width: `${Math.max(1.5, pct(stats.raw_bytes))}%` }}
                />
              )}
              {stats.compressed_bytes > 0 && (
                <div
                  className="storage-seg seg-av1"
                  style={{ width: `${Math.max(1.5, pct(stats.compressed_bytes))}%` }}
                />
              )}
              {stats.work_bytes > 0 && (
                <div
                  className="storage-seg seg-work"
                  style={{ width: `${Math.max(1.5, pct(stats.work_bytes))}%` }}
                />
              )}
              {stats.thumbs_bytes + stats.db_bytes > 0 && (
                <div
                  className="storage-seg seg-cache"
                  style={{ width: `${Math.max(1.5, pct(stats.thumbs_bytes + stats.db_bytes))}%` }}
                />
              )}
            </div>

            <div className="storage-legend">
              <div className="legend-item">
                <i className="dot seg-raw" />
                <span>{t("settings.rawVideos")} ({stats.raw_count})</span>
                <b>{fmtSize(stats.raw_bytes)}</b>
              </div>
              <div className="legend-item">
                <i className="dot seg-av1" />
                <span>{t("settings.compressedVideos")} ({stats.compressed_count})</span>
                <b>{fmtSize(stats.compressed_bytes)}</b>
              </div>
              <div className="legend-item">
                <i className="dot seg-work" />
                <span>{t("settings.workFiles")}</span>
                <b>{fmtSize(stats.work_bytes)}</b>
              </div>
              <div className="legend-item">
                <i className="dot seg-cache" />
                <span>{t("settings.cacheDb")}</span>
                <b>{fmtSize(stats.thumbs_bytes + stats.db_bytes)}</b>
              </div>
            </div>

            <div className="storage-actions-grid">
              <div className="setting-row">
                <div>
                  <div className="setting-label">{t("settings.clearThumbs")} ({fmtSize(stats.thumbs_bytes)})</div>
                  <div className="setting-desc">{t("settings.clearThumbsDesc")}</div>
                </div>
                <button
                  className="ghost-btn"
                  disabled={stats.thumbs_bytes === 0}
                  onClick={async () => {
                    try {
                      await clearThumbsCache();
                      setCacheMsg(t("settings.clearThumbsDone"));
                      refreshStats();
                      window.setTimeout(() => setCacheMsg(""), 2500);
                    } catch (e) {
                      onError(String(e));
                    }
                  }}
                >
                  {cacheMsg || t("settings.clearThumbsBtn")}
                </button>
              </div>

              {caps.compress && stats.work_bytes > 0 && (
                <div className="setting-row">
                  <div>
                    <div className="setting-label">{t("settings.clearWork")} ({fmtSize(stats.work_bytes)})</div>
                    <div className="setting-desc">{t("settings.clearWorkDesc")}</div>
                  </div>
                  <button
                    className="danger-btn"
                    onClick={async () => {
                      try {
                        await clearWorkCache(root);
                        refreshStats();
                      } catch (e) {
                        onError(String(e));
                      }
                    }}
                  >
                    <TrashIcon size={14} />
                    <span>{t("settings.clearWorkBtn")}</span>
                  </button>
                </div>
              )}

              <div className="setting-row">
                <div>
                  <div className="setting-label">{t("settings.manageVideos")} ({videos.length})</div>
                  <div className="setting-desc">{t("settings.manageVideosDesc")}</div>
                </div>
                <button className="ghost-btn" onClick={() => setShowFiles((s) => !s)}>
                  {showFiles ? t("settings.hideVideos") : t("settings.showVideos")}
                </button>
              </div>
            </div>

            {showFiles && (
              <div className="storage-file-list">
                {sortedBySize.length === 0 ? (
                  <div className="setting-desc">{t("settings.noVideos")}</div>
                ) : (
                  sortedBySize.map((v) => (
                    <div className="storage-file-row" key={v.path}>
                      <div className="storage-file-info">
                        <div className="storage-file-name" title={v.path}>{v.name}</div>
                        <div className="storage-file-meta">
                          {fmtSize(v.size)} · {v.ext.toUpperCase()}
                          {isCompressed(v.path) ? " · AV1" : ""}
                        </div>
                      </div>
                      {caps.trash && (
                        <button
                          className="danger-btn slim-btn"
                          onClick={() => onDeleteVideo(v)}
                          title={t("ctx.delete")}
                        >
                          <TrashIcon size={13} />
                          <span>{t("settings.deleteBtn")}</span>
                        </button>
                      )}
                    </div>
                  ))
                )}
              </div>
            )}
          </>
        )}
      </section>

      {/* 3. Video library */}
      <section className="settings-card">
        <div className="settings-card-title">
          <FolderIcon size={18} />
          <span>{t("settings.library")}</span>
        </div>
        <div className="setting-row">
          <div>
            <div className="setting-label">{t("nav.scanningDir")}</div>
            <div className="setting-desc mono">{root || "..."}</div>
          </div>
          <div className="setting-actions">
            <button className="ghost-btn" onClick={onRescan}>
              <RefreshIcon size={14} />
              <span>{t("topbar.rescan")}</span>
            </button>
            {caps.folder_picker && defaultRoot && root !== defaultRoot && (
              <button className="ghost-btn" onClick={onResetFolder}>
                <FolderIcon size={14} />
                <span>{t("settings.defaultFolder")}</span>
              </button>
            )}
            {caps.folder_picker && (
              <button className="primary-btn" onClick={onChooseFolder}>
                <FolderIcon size={14} />
                <span>{t("settings.changeFolder")}</span>
              </button>
            )}
          </div>
        </div>
      </section>

      {/* 4. Player and compression */}
      <section className="settings-card">
        <div className="settings-card-title">
          <SparklesIcon size={18} />
          <span>{t("settings.playback")}</span>
        </div>
        <div className="setting-row">
          <div>
            <div className="setting-label">{t("settings.defaultEnhance")}</div>
            <div className="setting-desc">{t("settings.defaultEnhanceDesc")}</div>
          </div>
          <select
            className="setting-select"
            aria-label={t("settings.defaultEnhance")}
            value={enhance}
            onChange={(e) => {
              const v = e.target.value as EnhanceMode;
              setEnhance(v);
              saveEnhance(v);
            }}
          >
            <option value="auto">{t("settings.enhanceAutoOpt")}</option>
            <option value="off">{t("settings.enhanceOffOpt")}</option>
            <option value="sharp">{t("settings.enhanceSharpOpt")}</option>
            <option value="vivid">{t("settings.enhanceVividOpt")}</option>
            <option value="anime4k">{t("settings.enhanceUltraOpt")}</option>
          </select>
        </div>

        <div className="setting-row">
          <div>
            <div className="setting-label">{t("settings.defaultVolume")} ({Math.round(volume * 100)}%)</div>
            <div className="setting-desc">{t("settings.defaultVolumeDesc")}</div>
          </div>
          <input
            type="range"
            aria-label={t("settings.defaultVolume")}
            min={0}
            max={1}
            step={0.05}
            value={volume}
            onChange={(e) => {
              const val = Number(e.target.value);
              setVolume(val);
              setPref(VOLUME_KEY, String(val));
              setPref(MUTED_KEY, val === 0 ? "1" : "0");
            }}
            className="vol-slider"
          />
        </div>

        {caps.compress && (
        <div className="setting-row">
          <div>
            <div className="setting-label">{t("settings.defaultPreset")}</div>
            <div className="setting-desc">{t("settings.defaultPresetDesc")}</div>
          </div>
          <select
            className="setting-select"
            aria-label={t("settings.defaultPreset")}
            value={preset}
            onChange={(e) => {
              const v = e.target.value as CompressPreset;
              setPreset(v);
              setPref(COMPRESS_PRESET_KEY, v);
            }}
          >
            <option value="light">{t("settings.presetLight")}</option>
            <option value="balanced">{t("settings.presetBalanced")}</option>
            <option value="quality">{t("settings.presetQuality")}</option>
          </select>
        </div>
        )}
      </section>

      {/* 5. Online sources and extensions */}
      <section className="settings-card">
        <div className="settings-card-title">
          <GlobeIcon size={18} />
          <span>{t("settings.online")}</span>
        </div>
        {sources.length > 0 && <SourceList sources={sources} onChanged={onSourcesChanged} onError={onError} />}
        <div className="setting-row">
          <div style={{ flex: 1, minWidth: 200 }}>
            <div className="setting-label">{t("settings.registryUrl")}</div>
            <div className="setting-desc">{t("settings.registryUrlDesc")}</div>
          </div>
          <input
            className="field-input"
            style={{ width: 280, maxWidth: "100%" }}
            aria-label={t("settings.registryUrl")}
            placeholder={t("ext.registryPlaceholder")}
            value={registryUrl}
            onChange={(e) => setRegistryUrl(e.target.value)}
            // Saved when the field is left, not per keystroke: the app asks the
            // user in a system dialog before using another registry.
            onBlur={commitRegistryUrl}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.currentTarget.blur();
            }}
          />
        </div>
        {caps.browser_cookies && (
        <div className="setting-row">
          <div>
            <div className="setting-label">{t("ext.cookiesLabel")}</div>
            <div className="setting-desc">{t("settings.cookiesDesc")}</div>
          </div>
          <BrowserCookies
            value={cookiesBrowser}
            onChange={(v) => {
              setCookiesBrowser(v);
              setPref(COOKIES_KEY, v);
            }}
          />
        </div>
        )}
        <div className="setting-row">
          <div style={{ flex: 1, minWidth: 200 }}>
            <div className="setting-label">{t("settings.searchLimit")}</div>
            <div className="setting-desc">{t("settings.searchLimitDesc")}</div>
          </div>
          <select
            className="setting-select"
            aria-label={t("settings.searchLimit")}
            value={searchLimit}
            onChange={(e) => {
              const v = e.target.value;
              setSearchLimit(v);
              setPref(SEARCH_LIMIT_KEY, v);
            }}
          >
            <option value="">{t("settings.searchLimitAuto")}</option>
            <option value="4">{t("settings.searchLimitN", { n: 4 })}</option>
            <option value="3">{t("settings.searchLimitN", { n: 3 })}</option>
            <option value="2">{t("settings.searchLimitMin")}</option>
          </select>
        </div>
        {caps.external_engine && (
        <div className="setting-row">
          <div>
            <div className="setting-label">
              {t("settings.engineUpdate")} ({engine?.installed ? `${t("settings.engineReady")} ${engine.version ?? ""}`.trim() : t("settings.engineAuto")})
            </div>
            <div className="setting-desc">{t("settings.engineUpdateDesc")}</div>
          </div>
          {engine?.installed && (
            <button
              className="ghost-btn"
              disabled={updatingEngine}
              onClick={async () => {
                setUpdatingEngine(true);
                try {
                  setEngine(await updateYtdlpEngine());
                } catch {
                  // The corner note says that it failed.
                } finally {
                  setUpdatingEngine(false);
                }
              }}
            >
              <RefreshIcon size={14} className={updatingEngine ? "spin" : ""} />
              <span>{updatingEngine ? "..." : t("ext.update")}</span>
            </button>
          )}
        </div>
        )}
      </section>

      <SearchSettingsCard />
      <HiddenRecsCard />
      {caps.folder_picker && <BackupCard onError={onError} />}

      {/* 6. App data */}
      <section className="settings-card">
        <div className="settings-card-title">
          <TrashIcon size={18} />
          <span>{t("settings.data")}</span>
        </div>
        <div className="setting-row">
          <div>
            <div className="setting-label">{t("settings.dbDir")}</div>
            <div className="setting-desc mono">{dbDir || "..."}</div>
          </div>
        </div>
        <div className="setting-row">
          <div>
            <div className="setting-label">{t("lib.clearHistory")}</div>
            <div className="setting-desc">{t("settings.clearHistDesc")}</div>
          </div>
          <button
            className="ghost-btn"
            onClick={async () => {
              if (!(await askConfirm(t("app.confirmClearHistory")))) return;
              try {
                await clearHistory();
                setHistCleared(true);
                setTimeout(() => setHistCleared(false), 2000);
              } catch (e) {
                onError(String(e));
              }
            }}
          >
            {histCleared ? t("settings.clearHistDone") : t("lib.clearHistory")}
          </button>
        </div>
        <div className="setting-row">
          <div>
            <div className="setting-label">{t("settings.reset")}</div>
            <div className="setting-desc">{t("settings.resetDesc")}</div>
          </div>
          <button className="danger-btn" onClick={onResetAll}>
            <TrashIcon size={14} />
            <span>{t("settings.resetBtn")}</span>
          </button>
        </div>
      </section>
    </div>
  );
}
