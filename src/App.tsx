import { useEffect, useMemo, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { getCurrentWindow } from "@tauri-apps/api/window";
import Player from "./components/Player";
import QueuePanel from "./components/QueuePanel";
import SettingsPanel from "./components/SettingsPanel";
import { applyTheme, loadTheme, type ThemeId } from "./theme";
import {
  BrandLogo,
  CheckIcon,
  ClockPlayIcon,
  CloseIcon,
  CompressIcon,
  FilmIcon,
  FolderIcon,
  GridIcon,
  HistoryIcon,
  HomeIcon,
  MenuIcon,
  PlaySolidIcon,
  PlusIcon,
  RefreshIcon,
  RotateCcwIcon,
  SearchIcon,
  SettingsIcon,
  TrashIcon,
  UploadCloudIcon,
  WinCloseIcon,
  WinMaxIcon,
  WinMinIcon,
  WinRestoreIcon,
} from "./components/Icons";
import {
  checkFfmpeg,
  clearHistory,
  clearProgress,
  deleteVideo,
  fmtDate,
  fmtDuration,
  fmtSize,
  getAppPaths,
  getSetting,
  importVideos,
  listHistory,
  markWatched,
  resetDatabase,
  revealInFolder,
  scanVideos,
  setSetting,
  thumbUrl,
} from "./api";
import type { HistoryEntry, VideoItem } from "./types";

type View = "home" | "continue" | "all" | "history" | "queue" | "settings";
type SortBy = "recent" | "name" | "duration";
type FilterBy = "all" | "unwatched" | "compressed";

function Thumb({ item }: { item: VideoItem }) {
  const [url, setUrl] = useState<string>("");
  useEffect(() => {
    let alive = true;
    if (item.thumbnail) {
      void thumbUrl(item.thumbnail).then((u) => {
        if (alive) setUrl(u);
      });
    }
    return () => {
      alive = false;
    };
  }, [item.thumbnail]);
  if (!url) {
    return (
      <div className="thumb-placeholder">
        <FilmIcon size={34} />
      </div>
    );
  }
  return <img className="thumb-img" src={url} alt="" loading="lazy" />;
}

export default function App() {
  const [root, setRoot] = useState<string>("");
  const [videos, setVideos] = useState<VideoItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string>("");
  const [query, setQuery] = useState("");
  const [view, setView] = useState<View>("home");
  const [sidebarOpen, setSidebarOpen] = useState(() =>
    typeof window !== "undefined" ? window.innerWidth > 720 : true,
  );
  const [theme, setTheme] = useState<ThemeId>(loadTheme);
  const [maximized, setMaximized] = useState(false);
  const [sortBy, setSortBy] = useState<SortBy>("recent");
  const [filterBy, setFilterBy] = useState<FilterBy>("all");
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number; item: VideoItem } | null>(null);
  const [playing, setPlaying] = useState<VideoItem | null>(null);
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [draggingOver, setDraggingOver] = useState(false);
  const [toast, setToast] = useState("");
  const [ffmpegMissing, setFfmpegMissing] = useState(false);
  const [visibleLimit, setVisibleLimit] = useState(60);
  const toastTimer = useRef<number | null>(null);
  const [refreshKey, setRefreshKey] = useState(0);

  useEffect(() => {
    setVisibleLimit(60);
  }, [view, query, sortBy, filterBy, root]);

  useEffect(() => {
    if (view !== "history") return;
    let alive = true;
    void listHistory()
      .then((h) => {
        if (alive) setHistory(h);
      })
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, [view, refreshKey]);

  useEffect(() => {
    applyTheme(theme);
  }, [theme]);

  return (
    <div className={`app${maximized ? " is-max" : ""}`}>
      <header className="topbar" data-tauri-drag-region>
        <div className="topbar-left">
          <button
            className="ghost-btn icon-only"
            onClick={() => setSidebarOpen((o) => !o)}
            title={sidebarOpen ? "Thu gọn thanh điều hướng" : "Mở thanh điều hướng"}
          >
            <MenuIcon size={17} />
          </button>
          <div className="logo" onClick={() => { setPlaying(null); setView("home"); }}>
            <BrandLogo size={30} />
            <span className="logo-text">
              Annn<span className="logo-accent">Tube</span>
            </span>
          </div>
        </div>
        <div className="search-box">
          <SearchIcon size={16} className="search-icon" />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Tìm kiếm video..."
          />
          {query && (
            <button className="search-clear" onClick={() => setQuery("")} title="Xoá tìm kiếm">
              <CloseIcon size={14} />
            </button>
          )}
        </div>
        <div className="topbar-actions">
          <button
            className="primary-btn add-top-btn"
            onClick={() => void pickVideos()}
            title="Chọn file video để sao chép vào thư viện"
          >
            <PlusIcon size={15} />
            <span className="btn-label">Thêm video</span>
          </button>
          <button
            className="ghost-btn rescan-top-btn"
            onClick={() => setRefreshKey((k) => k + 1)}
            title="Quét lại thư mục video"
          >
            <RefreshIcon size={15} className={loading ? "spin" : ""} />
            <span className="btn-label">Quét lại</span>
          </button>
          <div className="win-controls">
            <button
              className="win-btn"
              onClick={() => void getCurrentWindow().minimize()}
              title="Thu nhỏ"
            >
              <WinMinIcon size={14} />
            </button>
            <button
              className="win-btn"
              onClick={() => void getCurrentWindow().toggleMaximize()}
              title={maximized ? "Khôi phục kích thước" : "Phóng to"}
            >
              {maximized ? <WinRestoreIcon size={13} /> : <WinMaxIcon size={13} />}
            </button>
            <button
              className="win-btn close"
              onClick={() => void getCurrentWindow().close()}
              title="Đóng"
            >
              <WinCloseIcon size={14} />
            </button>
          </div>
        </div>
      </header>

      <div className="body">
        {sidebarOpen && (
          <div
            className="sidebar-backdrop"
            onClick={() => setSidebarOpen(false)}
          />
        )}
        <aside className={`sidebar${sidebarOpen ? "" : " collapsed"}`}>
          <button
            className={view === "home" ? "side-item active" : "side-item"}
            onClick={() => { setView("home"); setPlaying(null); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <HomeIcon size={18} />
            <span>Trang chủ</span>
          </button>
          <button
            className={view === "continue" ? "side-item active" : "side-item"}
            onClick={() => { setView("continue"); setPlaying(null); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <ClockPlayIcon size={18} />
            <span>Tiếp tục xem</span>
          </button>
          <button
            className={view === "all" ? "side-item active" : "side-item"}
            onClick={() => { setView("all"); setPlaying(null); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <GridIcon size={18} />
            <span>Tất cả video</span>
          </button>
          <button
            className={view === "history" ? "side-item active" : "side-item"}
            onClick={() => { setView("history"); setPlaying(null); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <HistoryIcon size={18} />
            <span>Lịch sử xem</span>
          </button>
          <button
            className={view === "queue" ? "side-item active" : "side-item"}
            onClick={() => { setView("queue"); setPlaying(null); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <CompressIcon size={18} />
            <span>Chờ xử lý (nén)</span>
          </button>
          <div className="side-divider" />
          <button
            className={view === "settings" ? "side-item active" : "side-item"}
            onClick={() => { setView("settings"); setPlaying(null); if (window.innerWidth <= 720) setSidebarOpen(false); }}
          >
            <SettingsIcon size={18} />
            <span>Cài đặt</span>
          </button>
          <div className="side-note">
            <div className="side-note-label">Thư mục đang quét</div>
            <div className="side-path" title={root}>{root || "..."}</div>
            <div className="side-note-hint">
              Thả video vào đây rồi bấm <b>Quét lại</b> là xem được ngay.
            </div>
          </div>
        </aside>

        <main className="main">
          {ffmpegMissing && (
            <div className="warn-banner">
              <span>Không tìm thấy <b>ffmpeg / ffprobe</b> — không thể tạo thumbnail hoặc nén AV1. Hãy cài FFmpeg vào PATH hoặc đặt cạnh file .exe.</span>
              <button onClick={() => setFfmpegMissing(false)}>Đóng</button>
            </div>
          )}
          {view === "settings" && !playing ? (
            <SettingsPanel
              theme={theme}
              onChangeTheme={setTheme}
              root={root}
              videos={videos}
              onChooseFolder={() => void chooseFolder()}
              onRescan={() => setRefreshKey((k) => k + 1)}
              onDeleteVideo={(v) => void handleDeleteVideo(v)}
              onResetAll={() => void doReset()}
            />
          ) : view === "queue" && !playing ? (
            <QueuePanel videos={filtered} onChanged={() => setRefreshKey((k) => k + 1)} />
          ) : playing ? (
            <Player
              path={playing.path}
              title={playing.name}
              onClose={() => {
                setPlaying(null);
                setRefreshKey((k) => k + 1);
              }}
            />
          ) : loading ? (
            <div className="empty">Đang quét thư mục...</div>
          ) : error ? (
            <div className="empty error">Lỗi: {error}</div>
          ) : shown.length === 0 ? (
            <div className="empty">
              {view === "continue"
                ? "Chưa có video nào xem dở. Mở một video lên xem một lúc rồi quay lại đây."
                : view === "history"
                  ? "Chưa có lịch sử xem. Mở một video bất kỳ để bắt đầu ghi nhận."
                  : "Chưa có video nào trong thư mục này. Hãy thả file video (.mp4, .mkv, .webm...) vào thư mục rồi bấm Quét lại."}
            </div>
          ) : (
            <>
              {view === "home" && continueList.length > 0 && (
                <section className="continue-row">
                  <h3>Tiếp tục xem</h3>
                  <div className="grid">
                    {continueList.slice(0, 8).map((v) => (
                      <Card
                        key={v.path}
                        item={v}
                        onPlay={() => setPlaying(v)}
                        onMenu={(x, y) => setCtxMenu({ x, y, item: v })}
                      />
                    ))}
                  </div>
                </section>
              )}
              <div className="library-toolbar">
                <h3 className="section-title">
                  {view === "continue"
                    ? "Đang xem dở"
                    : view === "all"
                      ? "Tất cả video"
                      : view === "history"
                        ? "Lịch sử xem gần đây"
                        : "Mới cập nhật"}
                </h3>
                {view === "history" ? (
                  <button
                    className="ghost-btn danger-btn-top"
                    onClick={async () => {
                      await clearHistory();
                      setHistory([]);
                    }}
                  >
                    <TrashIcon size={14} />
                    <span>Xoá lịch sử</span>
                  </button>
                ) : (
                  <div className="toolbar-controls">
                    <select value={filterBy} onChange={(e) => setFilterBy(e.target.value as FilterBy)} title="Lọc video">
                      <option value="all">Tất cả</option>
                      <option value="unwatched">Chưa xem xong</option>
                      <option value="compressed">Đã nén AV1</option>
                    </select>
                    <select value={sortBy} onChange={(e) => setSortBy(e.target.value as SortBy)} title="Sắp xếp">
                      <option value="recent">Mới nhất</option>
                      <option value="name">Tên A → Z (theo tập)</option>
                      <option value="duration">Thời lượng dài nhất</option>
                    </select>
                  </div>
                )}
              </div>
              <div className="grid">
                {shown.slice(0, visibleLimit).map((v) => (
                  <Card
                    key={v.path}
                    item={v}
                    onPlay={() => setPlaying(v)}
                    onMenu={(x, y) => setCtxMenu({ x, y, item: v })}
                  />
                ))}
              </div>
              {shown.length > visibleLimit && (
                <div className="load-more-wrap">
                  <button
                    className="ghost-btn"
                    onClick={() => setVisibleLimit((n) => n + 60)}
                  >
                    Xem thêm ({shown.length - visibleLimit} video còn lại)
                  </button>
                </div>
              )}
            </>
          )}
        </main>
      </div>

      {ctxMenu && (
        <div
          className="ctx-menu"
          style={{
            left: Math.min(ctxMenu.x, window.innerWidth - 220),
            top: Math.min(ctxMenu.y, window.innerHeight - 160),
          }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            onClick={async () => {
              const item = ctxMenu.item;
              setCtxMenu(null);
              if (item.watched) {
                await clearProgress(item.path);
              } else {
                await markWatched(item.path, item.duration);
              }
              setRefreshKey((k) => k + 1);
            }}
          >
            {ctxMenu.item.watched ? <RotateCcwIcon size={15} /> : <CheckIcon size={15} />}
            <span>{ctxMenu.item.watched ? "Đánh dấu chưa xem" : "Đánh dấu đã xem"}</span>
          </button>
          {ctxMenu.item.progress > 0 && !ctxMenu.item.watched && (
            <button
              onClick={async () => {
                const item = ctxMenu.item;
                setCtxMenu(null);
                await clearProgress(item.path);
                setRefreshKey((k) => k + 1);
              }}
            >
              <TrashIcon size={15} />
              <span>Xoá tiến độ xem</span>
            </button>
          )}
          <button
            onClick={() => {
              const path = ctxMenu.item.path;
              setCtxMenu(null);
              void revealInFolder(path);
            }}
          >
            <FolderIcon size={15} />
            <span>Mở thư mục chứa file</span>
          </button>
          <button
            className="ctx-danger"
            onClick={() => {
              const item = ctxMenu.item;
              setCtxMenu(null);
              void handleDeleteVideo(item);
            }}
          >
            <TrashIcon size={15} />
            <span>Xoá video (Thùng rác)</span>
          </button>
        </div>
      )}

      {draggingOver && (
        <div className="drop-overlay">
          <div className="drop-card">
            <UploadCloudIcon size={44} />
            <div className="drop-title">Thả video vào đây</div>
            <div className="drop-sub">File sẽ được sao chép an toàn vào thư mục thư viện của AnnnTube</div>
          </div>
        </div>
      )}

      {toast && <div className="app-toast">{toast}</div>}
    </div>
  );
}

function Card({
  item,
  onPlay,
  onMenu,
}: {
  item: VideoItem;
  onPlay: () => void;
  onMenu: (x: number, y: number) => void;
}) {
  const pct = Math.round(item.progress * 100);
  return (
    <div
      className="card"
      onClick={onPlay}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu(e.clientX, e.clientY);
      }}
      title={item.path}
    >
      <div className="thumb-wrap">
        <Thumb item={item} />
        <div className="thumb-play-hover" aria-hidden="true">
          <PlaySolidIcon size={22} />
        </div>
        {item.duration > 0 && <span className="dur-badge">{fmtDuration(item.duration)}</span>}
        {item.watched && (
          <span className="watched-badge">
            <CheckIcon size={11} /> Đã xem
          </span>
        )}
        {item.path.endsWith(".annntube.mp4") && <span className="compressed-badge">AV1</span>}
        {item.progress > 0 && !item.watched && (
          <div className="progress-track">
            <div className="progress-fill" style={{ width: `${pct}%` }} />
          </div>
        )}
      </div>
      <div className="card-meta">
        <div className="card-title">{item.name}</div>
        <div className="card-sub">
          {item.ext.toUpperCase()} · {fmtSize(item.size)} · {fmtDate(item.modified)}
          {item.progress > 0 && !item.watched ? ` · xem ${pct}%` : ""}
        </div>
      </div>
    </div>
  );
}
