import { useCallback, useEffect, useMemo, useState } from "react";
import {
  clearHistory,
  clearThumbsCache,
  clearWorkCache,
  fmtSize,
  getAppPaths,
  getStorageStats,
  setPref,
} from "../api";
import { THEMES, type ThemeId } from "../theme";
import type { CompressPreset, StorageStats, VideoItem } from "../types";
import {
  CheckIcon,
  FolderIcon,
  HardDriveIcon,
  PaletteIcon,
  RefreshIcon,
  SparklesIcon,
  TrashIcon,
} from "./Icons";

interface Props {
  theme: ThemeId;
  onChangeTheme: (t: ThemeId) => void;
  root: string;
  videos: VideoItem[];
  onChooseFolder: () => void;
  onRescan: () => void;
  onDeleteVideo: (item: VideoItem) => void;
  onResetAll: () => void;
}

const ENHANCE_KEY = "annntube_enhance";
const VOLUME_KEY = "annntube_volume";
const PRESET_KEY = "annntube_compress_preset";

export default function SettingsPanel({
  theme,
  onChangeTheme,
  root,
  videos,
  onChooseFolder,
  onRescan,
  onDeleteVideo,
  onResetAll,
}: Props) {
  const [dbDir, setDbDir] = useState("");
  const [stats, setStats] = useState<StorageStats | null>(null);
  const [showFiles, setShowFiles] = useState(false);
  const [enhance, setEnhance] = useState(() => {
    try { return localStorage.getItem(ENHANCE_KEY) || "off"; } catch { return "off"; }
  });
  const [volume, setVolume] = useState(() => {
    try {
      const v = Number(localStorage.getItem(VOLUME_KEY));
      return Number.isFinite(v) && v >= 0 && v <= 1 ? v : 0.8;
    } catch { return 0.8; }
  });
  const [preset, setPreset] = useState<CompressPreset>(() => {
    try {
      const p = localStorage.getItem(PRESET_KEY) as CompressPreset | null;
      if (p === "light" || p === "balanced" || p === "quality") return p;
    } catch { /* ignore */ }
    return "balanced";
  });
  const [histCleared, setHistCleared] = useState(false);
  const [cacheMsg, setCacheMsg] = useState("");

  const refreshStats = useCallback(() => {
    if (!root) return;
    void getStorageStats(root).then(setStats).catch(() => undefined);
  }, [root]);

  useEffect(() => {
    void getAppPaths().then((p) => setDbDir(p.db_dir)).catch(() => undefined);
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
        <h3>Cài đặt AnnnTube</h3>
        <p className="settings-sub">Tuỳ chỉnh giao diện, trình phát, dung lượng lưu trữ và nén video.</p>
      </div>

      {/* 1. Theme Mode */}
      <section className="settings-card">
        <div className="settings-card-title">
          <PaletteIcon size={18} />
          <span>Giao diện &amp; Chủ đề (Theme Mode)</span>
        </div>
        <div className="theme-grid">
          {THEMES.map((t) => {
            const active = theme === t.id;
            return (
              <button
                key={t.id}
                className={`theme-swatch${active ? " active" : ""}`}
                onClick={() => onChangeTheme(t.id)}
              >
                <div className="theme-preview" style={{ background: t.bg }}>
                  <span className="theme-bar" style={{ background: t.surface }} />
                  <span className="theme-dots">
                    <i style={{ background: t.accent }} />
                    <i style={{ background: t.accent2 }} />
                  </span>
                </div>
                <div className="theme-meta">
                  <span className="theme-name">{t.name}</span>
                  <span className="theme-kind">{t.kind}</span>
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

      {/* 2. Quản lý Dung lượng (Zalo-style) */}
      <section className="settings-card">
        <div className="settings-card-title">
          <HardDriveIcon size={18} />
          <span>Quản lý dung lượng</span>
          <span className="storage-total">{stats ? fmtSize(totalBytes) : "Đang tính…"}</span>
        </div>

        {stats && (
          <>
            <div className="storage-bar" title={`Tổng cộng: ${fmtSize(totalBytes)}`}>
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
                <span>Video gốc ({stats.raw_count})</span>
                <b>{fmtSize(stats.raw_bytes)}</b>
              </div>
              <div className="legend-item">
                <i className="dot seg-av1" />
                <span>Đã nén AV1 ({stats.compressed_count})</span>
                <b>{fmtSize(stats.compressed_bytes)}</b>
              </div>
              <div className="legend-item">
                <i className="dot seg-work" />
                <span>File tạm nén dở</span>
                <b>{fmtSize(stats.work_bytes)}</b>
              </div>
              <div className="legend-item">
                <i className="dot seg-cache" />
                <span>Bộ nhớ đệm (Ảnh &amp; DB)</span>
                <b>{fmtSize(stats.thumbs_bytes + stats.db_bytes)}</b>
              </div>
            </div>

            <div className="storage-actions-grid">
              <div className="setting-row">
                <div>
                  <div className="setting-label">Dọn bộ nhớ đệm thumbnail ({fmtSize(stats.thumbs_bytes)})</div>
                  <div className="setting-desc">Xoá ảnh xem trước cũ (sẽ tự tạo lại khi quét lại thư viện)</div>
                </div>
                <button
                  className="ghost-btn"
                  disabled={stats.thumbs_bytes === 0}
                  onClick={async () => {
                    await clearThumbsCache();
                    setCacheMsg("Đã dọn bộ nhớ đệm");
                    refreshStats();
                    setTimeout(() => setCacheMsg(""), 2500);
                  }}
                >
                  {cacheMsg || "Dọn bộ nhớ đệm"}
                </button>
              </div>

              {stats.work_bytes > 0 && (
                <div className="setting-row">
                  <div>
                    <div className="setting-label">Dọn file tạm nén dở ({fmtSize(stats.work_bytes)})</div>
                    <div className="setting-desc">Xoá các đoạn video tạm trong .annntube-work</div>
                  </div>
                  <button
                    className="danger-btn"
                    onClick={async () => {
                      try {
                        await clearWorkCache(root);
                        refreshStats();
                      } catch (e) {
                        alert(String(e));
                      }
                    }}
                  >
                    <TrashIcon size={14} />
                    <span>Dọn file tạm</span>
                  </button>
                </div>
              )}

              <div className="setting-row">
                <div>
                  <div className="setting-label">Dọn dẹp từng video ({videos.length} file)</div>
                  <div className="setting-desc">Xem các video chiếm nhiều dung lượng nhất để xoá bớt (vào Thùng rác)</div>
                </div>
                <button className="ghost-btn" onClick={() => setShowFiles((s) => !s)}>
                  {showFiles ? "Thu gọn danh sách" : "Quản lý video"}
                </button>
              </div>
            </div>

            {showFiles && (
              <div className="storage-file-list">
                {sortedBySize.length === 0 ? (
                  <div className="setting-desc">Không có video nào trong thư viện.</div>
                ) : (
                  sortedBySize.map((v) => (
                    <div className="storage-file-row" key={v.path}>
                      <div className="storage-file-info">
                        <div className="storage-file-name" title={v.path}>{v.name}</div>
                        <div className="storage-file-meta">
                          {fmtSize(v.size)} · {v.ext.toUpperCase()}
                          {v.path.endsWith(".annntube.mp4") ? " · AV1" : ""}
                        </div>
                      </div>
                      <button
                        className="danger-btn slim-btn"
                        onClick={() => onDeleteVideo(v)}
                        title="Đưa vào Thùng rác"
                      >
                        <TrashIcon size={13} />
                        <span>Xoá</span>
                      </button>
                    </div>
                  ))
                )}
              </div>
            )}
          </>
        )}
      </section>

      {/* 3. Thư viện Video */}
      <section className="settings-card">
        <div className="settings-card-title">
          <FolderIcon size={18} />
          <span>Thư mục thư viện</span>
        </div>
        <div className="setting-row">
          <div>
            <div className="setting-label">Thư mục đang quét</div>
            <div className="setting-desc mono">{root || "..."}</div>
          </div>
          <div className="setting-actions">
            <button className="ghost-btn" onClick={onRescan}>
              <RefreshIcon size={14} />
              <span>Quét lại</span>
            </button>
            <button className="primary-btn" onClick={onChooseFolder}>
              <FolderIcon size={14} />
              <span>Đổi thư mục</span>
            </button>
          </div>
        </div>
      </section>

      {/* 4. Trình phát & Nén */}
      <section className="settings-card">
        <div className="settings-card-title">
          <SparklesIcon size={18} />
          <span>Trình phát &amp; Nén AV1</span>
        </div>
        <div className="setting-row">
          <div>
            <div className="setting-label">Chế độ Nét mặc định</div>
            <div className="setting-desc">Áp dụng tự động mỗi khi mở video</div>
          </div>
          <select
            className="setting-select"
            value={enhance}
            onChange={(e) => {
              const v = e.target.value;
              setEnhance(v);
              setPref(ENHANCE_KEY, v);
            }}
          >
            <option value="off">Tắt (Gốc)</option>
            <option value="sharp">Nhẹ</option>
            <option value="vivid">Mạnh</option>
            <option value="anime4k">Siêu nét (Anime4K)</option>
          </select>
        </div>

        <div className="setting-row">
          <div>
            <div className="setting-label">Âm lượng mặc định ({Math.round(volume * 100)}%)</div>
            <div className="setting-desc">Lưu tự động khi điều chỉnh trên trình phát</div>
          </div>
          <input
            type="range"
            min={0}
            max={1}
            step={0.05}
            value={volume}
            onChange={(e) => {
              const val = Number(e.target.value);
              setVolume(val);
              setPref(VOLUME_KEY, String(val));
            }}
            className="vol-slider"
          />
        </div>

        <div className="setting-row">
          <div>
            <div className="setting-label">Mức nén AV1 mặc định</div>
            <div className="setting-desc">Tự động chọn GPU (NVENC / AMF / QSV / D3D12) hoặc CPU AV1</div>
          </div>
          <select
            className="setting-select"
            value={preset}
            onChange={(e) => {
              const v = e.target.value as CompressPreset;
              setPreset(v);
              setPref(PRESET_KEY, v);
            }}
          >
            <option value="light">Nhẹ nhất (400 kbps @ 720p)</option>
            <option value="balanced">Cân bằng (750 kbps @ 720p)</option>
            <option value="quality">Chất lượng (1350 kbps @ 720p)</option>
          </select>
        </div>
      </section>

      {/* 5. Dữ liệu ứng dụng */}
      <section className="settings-card">
        <div className="settings-card-title">
          <TrashIcon size={18} />
          <span>Dữ liệu ứng dụng</span>
        </div>
        <div className="setting-row">
          <div>
            <div className="setting-label">Thư mục cơ sở dữ liệu</div>
            <div className="setting-desc mono">{dbDir || "..."}</div>
          </div>
        </div>
        <div className="setting-row">
          <div>
            <div className="setting-label">Xoá lịch sử xem</div>
            <div className="setting-desc">Giữ nguyên tiến độ xem dở và hàng đợi nén</div>
          </div>
          <button
            className="ghost-btn"
            onClick={async () => {
              await clearHistory();
              setHistCleared(true);
              setTimeout(() => setHistCleared(false), 2000);
            }}
          >
            {histCleared ? "Đã xoá lịch sử" : "Xoá lịch sử"}
          </button>
        </div>
        <div className="setting-row">
          <div>
            <div className="setting-label">Đặt lại toàn bộ dữ liệu</div>
            <div className="setting-desc">Xoá toàn bộ tiến độ, lịch sử, thumbnail và hàng đợi (không đụng file video)</div>
          </div>
          <button className="danger-btn" onClick={onResetAll}>
            <TrashIcon size={14} />
            <span>Đặt lại dữ liệu</span>
          </button>
        </div>
      </section>
    </div>
  );
}
