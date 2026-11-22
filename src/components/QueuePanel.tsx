import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  cancelCompress,
  fmtSize,
  listJobs,
  pauseCompress,
  resumeCompress,
  setPref,
  startCompress,
} from "../api";
import type { CompressPreset, JobItem, VideoItem } from "../types";
import { CheckIcon, CloseIcon, PauseSolidIcon, PlaySolidIcon, RefreshIcon } from "./Icons";

const STATUS_TEXT: Record<string, string> = {
  queued: "Đang chờ",
  running: "Đang nén…",
  paused: "Đã tạm dừng",
  done: "Đã nén xong",
  error: "Lỗi",
  cancelled: "Đã dừng (dở dang)",
};

export default function QueuePanel({
  videos,
  onChanged,
}: {
  videos: VideoItem[];
  onChanged: () => void;
}) {
  const [jobs, setJobs] = useState<JobItem[]>([]);
  const [preset, setPreset] = useState<CompressPreset>(() => {
    try {
      const p = localStorage.getItem("annntube_compress_preset") as CompressPreset | null;
      if (p === "light" || p === "balanced" || p === "quality") return p;
    } catch { /* ignore */ }
    return "balanced";
  });
  const [busy, setBusy] = useState<string>("");

  const refresh = async () => {
    try {
      setJobs(await listJobs());
    } catch {
      /* ignore */
    }
  };

  useEffect(() => {
    void refresh();
    let un: (() => void) | undefined;
    void listen<{ status?: string }>("job://update", (ev) => {
      void refresh();
      if (ev.payload?.status === "done" || ev.payload?.status === "wiped") {
        onChanged();
      }
    }).then((u) => {
      un = u;
    });
    return () => un?.();
  }, [onChanged]);

  const jobByPath = new Map(jobs.map((j) => [j.path, j]));
  const pending = videos.filter((v) => {
    // never offer to compress an already-compressed output again
    if (v.path.toLowerCase().endsWith(".annntube.mp4")) return false;
    if (v.path.toLowerCase().endsWith(".ai720.mp4") || v.path.toLowerCase().endsWith(".ai1080.mp4")) return false;
    const st = jobByPath.get(v.path)?.status;
    return st !== "done";
  });
  const anyRunning = jobs.some((j) => j.status === "running");

  const doCompress = async (path: string) => {
    setBusy(path);
    try {
      await startCompress(path, preset);
    } catch (e) {
      alert(String(e));
    } finally {
      setBusy("");
      void refresh();
    }
  };

  const doCancel = async (path: string) => {
    await cancelCompress(path).catch(() => undefined);
    void refresh();
  };

  const doPause = async (path: string) => {
    try {
      await pauseCompress(path);
    } catch (e) {
      alert(String(e));
    }
    void refresh();
  };

  const doResume = async (path: string) => {
    try {
      await resumeCompress(path);
    } catch (e) {
      alert(String(e));
    }
    void refresh();
  };

  return (
    <div className="queue-panel">
      <div className="queue-head">
        <h3>Chờ xử lý — file chưa nén</h3>
        <label className="preset-label">
          Mức nén:
          <select
            value={preset}
            onChange={(e) => {
              const p = e.target.value as CompressPreset;
              setPreset(p);
              setPref("annntube_compress_preset", p);
            }}
          >
            <option value="light">Nhẹ nhất (nhỏ nhất, mờ hơn)</option>
            <option value="balanced">Cân bằng (khuyến nghị)</option>
            <option value="quality">Chất lượng (nét hơn, to hơn)</option>
          </select>
        </label>
      </div>
      <p className="queue-hint">
        Nén AV1 bằng GPU, chia từng đoạn 5 phút. Tắt app/tắt máy giữa chừng cũng không mất tiến độ —
        mở app lên bấm “Nén tiếp” là chạy từ đoạn đang dở. File gốc tự vào Thùng rác sau khi nén xong (khôi phục được).
        Chưa nén vẫn xem file gốc bình thường ở Trang chủ.
      </p>
      <p className="queue-hint">
        Muốn xem nét hơn khi đang xem? Mở video rồi bấm nút <b>✨ Nét</b> trong player (Tắt → Nhẹ → Mạnh) —
        lọc realtime tức thì, không cần render trước.
      </p>

      {pending.length === 0 && (
        <div className="empty slim">Không còn file nào chờ nén. Thả video mới vào thư mục rồi bấm “Quét lại”.</div>
      )}

      <div className="job-list">
        {pending.map((v) => {
          const job = jobByPath.get(v.path);
          const running = job?.status === "running";
          const paused = job?.status === "paused";
          const partial = !!job && job.progress > 0 && !running && !paused && job.status !== "done";
          const btnLabel = busy === v.path ? "Đang gửi…" : partial ? `Nén tiếp (${Math.round(job.progress)}%)` : "Nén";
          return (
            <div className="job-row" key={v.path}>
              <div className="job-info">
                <div className="job-name">{v.name}</div>
                <div className="job-sub">
                  {v.ext.toUpperCase()} · {fmtSize(v.size)}
                  {job ? ` · ${STATUS_TEXT[job.status] ?? job.status}` : " · Chưa nén"}
                  {(job?.status === "running" || job?.status === "paused") && ` · ${Math.round(job.progress)}%`}
                  {job?.error ? ` — ${job.error}` : ""}
                </div>
                {(running || paused) && (
                  <div className="job-bar">
                    <div className="job-bar-fill" style={{ width: `${job?.progress.toFixed(0)}%` }} />
                  </div>
                )}
              </div>
              <div className="job-actions">
                {running ? (
                  <>
                    <button className="ghost-btn" onClick={() => void doPause(v.path)} title="Tạm dừng — giữ nguyên tiến độ, bấm Chạy tiếp để nén tiếp ngay tại đoạn đang dở">
                      <PauseSolidIcon size={14} />
                      <span>Tạm dừng</span>
                    </button>
                    <button className="danger-btn" onClick={() => void doCancel(v.path)}>
                      <CloseIcon size={14} />
                      <span>Huỷ nén</span>
                    </button>
                  </>
                ) : paused ? (
                  <>
                    <button className="primary-btn" onClick={() => void doResume(v.path)} title="Chạy tiếp ngay tại đoạn đang dở">
                      <PlaySolidIcon size={14} />
                      <span>Chạy tiếp</span>
                    </button>
                    <button className="danger-btn" onClick={() => void doCancel(v.path)}>
                      <CloseIcon size={14} />
                      <span>Huỷ nén</span>
                    </button>
                  </>
                ) : (
                  <button
                    className="primary-btn"
                    disabled={anyRunning || busy === v.path}
                    onClick={() => void doCompress(v.path)}
                    title={anyRunning ? "Đang nén video khác" : partial ? "Nén tiếp từ đoạn đã dừng" : "Nén ngay"}
                  >
                    {btnLabel}
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>

      {jobs.filter((j) => j.status === "done").length > 0 && (
        <>
          <h4 className="done-title">Đã nén xong</h4>
          <div className="job-list">
            {jobs
              .filter((j) => j.status === "done")
              .map((j) => (
                <div className="job-row done" key={j.path}>
                  <div className="job-info">
                    <div className="job-name">{j.name}</div>
                    <div className="job-sub">Bản nén đã vào thư viện (file gốc ở Thùng rác)</div>
                  </div>
                  <span className="done-badge">
                    <CheckIcon size={14} /> Xong
                  </span>
                </div>
              ))}
          </div>
        </>
      )}

      <button className="ghost-btn rescan" onClick={onChanged}>
        <RefreshIcon size={15} />
        <span>Làm mới danh sách</span>
      </button>
    </div>
  );
}
