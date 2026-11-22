import { useCallback, useEffect, useRef, useState } from "react";
import { addHistory, fmtDuration, getProgress, saveProgress, setPref, streamUrl } from "../api";
import { WebGLCasRenderer, type CasParams } from "../webglCas";
import type { WebGPUAnime4KRenderer } from "../webgpuAnime4k";
import {
  ArrowLeftIcon,
  FastForwardIcon,
  FastRewindIcon,
  Forward10Icon,
  FullscreenIcon,
  PauseSolidIcon,
  PlaySolidIcon,
  Rewind10Icon,
  SparklesIcon,
  VolumeIcon,
  ZapIcon,
} from "./Icons";

interface Props {
  path: string;
  title: string;
  onClose: () => void;
}

// Realtime enhancement modes:
//   off     = bản gốc
//   sharp   = WebGL2 Mitchell-Netravali + Denoise + CAS + FXAA (nhẹ)
//   vivid   = WebGL2 Mitchell-Netravali + Denoise + CAS + FXAA + Vibrance (mạnh)
//   anime4k = Anime4K WebGPU CNN (ModeA: Restore + Upscale CNN trên WebGPU)
// Fallback tự động về WebGL2 / CSS filter nếu WebGPU không khả dụng.
type EnhanceMode = "off" | "sharp" | "vivid" | "anime4k";

const ENHANCE_FILTERS: Record<EnhanceMode, string> = {
  off: "none",
  sharp: "contrast(1.12) saturate(1.08)",
  vivid: "contrast(1.18) saturate(1.28) brightness(1.02)",
  anime4k: "contrast(1.18) saturate(1.28) brightness(1.02)",
};

const ENHANCE_CAS: Record<"sharp" | "vivid", CasParams> = {
  sharp: { denoise: 0.35, deblur: 0.3, sharp: 0.45, contrast: 1.06, vibrance: 1.12, brightness: 1.0, aa: 0.75 },
  vivid: { denoise: 0.5, deblur: 0.55, sharp: 0.72, contrast: 1.12, vibrance: 1.32, brightness: 1.02, aa: 0.9 },
};

type OsdIcon = "play" | "pause" | "rewind" | "forward" | "vol" | "mute" | "rate";
interface OsdState {
  icon: OsdIcon;
  text: string;
}

const ENHANCE_KEY = "annntube_enhance";
const VOLUME_KEY = "annntube_volume";
const MUTED_KEY = "annntube_muted";

function loadEnhance(): EnhanceMode {
  try {
    const v = localStorage.getItem(ENHANCE_KEY);
    if (v === "sharp" || v === "vivid" || v === "anime4k" || v === "off") return v;
  } catch { /* ignore */ }
  return "off";
}

function loadVolume(): number {
  try {
    const v = Number(localStorage.getItem(VOLUME_KEY));
    if (Number.isFinite(v) && v >= 0 && v <= 1) return v;
  } catch { /* ignore */ }
  return 0.8;
}

function loadMuted(): boolean {
  try {
    return localStorage.getItem(MUTED_KEY) === "1";
  } catch { /* ignore */ }
  return false;
}

const ENHANCE_LABELS: Record<EnhanceMode, string> = {
  off: "Nét: Tắt",
  sharp: "Nét: Nhẹ",
  vivid: "Nét: Mạnh",
  anime4k: "Nét: Siêu nét",
};

export default function Player({ path, title, onClose }: Props) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const previewVideoRef = useRef<HTMLVideoElement>(null);
  const previewCanvasRef = useRef<HTMLCanvasElement>(null);
  const previewSeekTimer = useRef<number | null>(null);
  const lastPreviewSec = useRef<number>(-1);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const webgpuCanvasRef = useRef<HTMLCanvasElement>(null);
  const rendererRef = useRef<WebGLCasRenderer | null>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const barRef = useRef<HTMLDivElement>(null);
  const saveTimer = useRef<number | null>(null);
  const osdTimer = useRef<number | null>(null);
  const [src, setSrc] = useState<string>("");
  const [playing, setPlaying] = useState(false);
  const [muted, setMuted] = useState(loadMuted);
  const [volume, setVolume] = useState(loadVolume);
  const [rate, setRate] = useState(1);
  const [cur, setCur] = useState(0);
  const [dur, setDur] = useState(0);
  const [showResume, setShowResume] = useState<number>(0);
  const [enhance, setEnhance] = useState<EnhanceMode>(loadEnhance);
  const [canvasReady, setCanvasReady] = useState(false);
  const [controlsVisible, setControlsVisible] = useState(false);
  const [hoverSeek, setHoverSeek] = useState<{ time: number; x: number; width: number } | null>(null);
  const [previewActive, setPreviewActive] = useState(false);
  const [hasPreviewFrame, setHasPreviewFrame] = useState(false);
  const [osd, setOsd] = useState<OsdState | null>(null);
  const [webglFailed, setWebglFailed] = useState(false);
  const [webgpuFailed, setWebgpuFailed] = useState<string>("");

  return (
    <div className="player-wrap" ref={wrapRef}>
      <div className="player-header">
        <button
          className="player-back"
          onClick={() => {
            persist();
            onClose();
          }}
        >
          <ArrowLeftIcon size={16} />
          <span>Quay lại</span>
        </button>
        <h2 className="player-title">{title}</h2>
      </div>
      <div
        className="player-box"
        onMouseMove={handleBoxMouseMove}
        onMouseLeave={() => {
          setControlsVisible(false);
          setHoverSeek(null);
        }}
        onDoubleClick={handleBoxDoubleClick}
      >
        <video
          ref={videoRef}
          src={src || undefined}
          crossOrigin="anonymous"
          style={{
            filter:
              enhance !== "off" && webglFailed && !useAnime4K
                ? ENHANCE_FILTERS[enhance === "anime4k" ? "vivid" : enhance]
                : "none",
            opacity: enhance !== "off" && canvasReady && (!webglFailed || useAnime4K) ? 0 : 1,
          }}
          onClick={togglePlay}
          onPlay={() => setPlaying(true)}
          onPause={() => {
            setPlaying(false);
            persist();
          }}
          onLoadedMetadata={onLoaded}
          onTimeUpdate={onTimeUpdate}
          onDurationChange={() => {
            const v = videoRef.current;
            if (v) setDur(v.duration || 0);
          }}
          onEnded={persist}
          playsInline
        />
        <video
          ref={previewVideoRef}
          src={previewActive && src ? src : undefined}
          crossOrigin="anonymous"
          muted
          preload="metadata"
          onSeeked={drawPreviewFrame}
          style={{ position: "fixed", width: 0, height: 0, opacity: 0, pointerEvents: "none" }}
        />
        {activeWebGLMode && !webglFailed && (
          <canvas
            ref={canvasRef}
            className="enhance-canvas"
            style={{ opacity: canvasReady ? 1 : 0 }}
          />
        )}
        {useAnime4K && (
          <canvas
            ref={webgpuCanvasRef}
            className="enhance-canvas"
            style={{
              opacity: canvasReady ? 1 : 0,
              filter: "contrast(1.08) saturate(1.20) brightness(1.02)",
            }}
          />
        )}
        {showResume > 3 && (
          <div className="resume-banner">
            Đã tiếp tục từ {fmtDuration(showResume)}
            <button onClick={() => setShowResume(0)}>OK</button>
            <button
              onClick={() => {
                const v = videoRef.current;
                if (v) v.currentTime = 0;
                setShowResume(0);
              }}
            >
              Xem từ đầu
            </button>
          </div>
        )}
        {osd && (
          <div className="player-osd">
            {osd.icon === "play" && <PlaySolidIcon size={16} />}
            {osd.icon === "pause" && <PauseSolidIcon size={16} />}
            {osd.icon === "rewind" && <FastRewindIcon size={17} />}
            {osd.icon === "forward" && <FastForwardIcon size={17} />}
            {osd.icon === "vol" && <VolumeIcon size={16} />}
            {osd.icon === "mute" && <VolumeIcon size={16} muted />}
            {osd.icon === "rate" && <ZapIcon size={15} />}
            <span>{osd.text}</span>
          </div>
        )}
        <div className={`player-controls${!controlsVisible ? " hidden" : ""}`}>
          {hoverSeek && (
            <div
              className="seek-preview"
              style={{
                left: `${Math.min(Math.max(8, hoverSeek.x - 80), Math.max(8, hoverSeek.width - 168))}px`,
              }}
            >
              <canvas
                ref={previewCanvasRef}
                width={160}
                height={90}
                style={{ display: hasPreviewFrame ? "block" : "none" }}
              />
              <div className="seek-preview-time">{fmtDuration(hoverSeek.time)}</div>
            </div>
          )}
          <div
            className="seekbar"
            ref={barRef}
            onMouseMove={(e) => handleSeekHover(e.clientX)}
            onMouseLeave={() => setHoverSeek(null)}
            onClick={(e) => seekTo(e.clientX)}
            onMouseDown={() => {
              const move = (ev: MouseEvent) => seekTo(ev.clientX);
              const up = () => {
                window.removeEventListener("mousemove", move);
                window.removeEventListener("mouseup", up);
                persist();
              };
              window.addEventListener("mousemove", move);
              window.addEventListener("mouseup", up);
            }}
          >
            <div className="seekbar-fill" style={{ width: `${pct}%` }} />
            <div className="seekbar-knob" style={{ left: `${pct}%` }} />
          </div>
          <div className="controls-row">
            <button className="ctl-btn" onClick={togglePlay} title="Phát/Dừng (Space/K)">
              {playing ? <PauseSolidIcon size={18} /> : <PlaySolidIcon size={18} />}
            </button>
            <button
              className="ctl-btn"
              onClick={() => {
                const v = videoRef.current;
                if (v) v.currentTime = Math.max(0, v.currentTime - 10);
                flashOsd("rewind", "−10s");
              }}
              title="Lùi 10s (J)"
            >
              <Rewind10Icon size={18} />
            </button>
            <button
              className="ctl-btn"
              onClick={() => {
                const v = videoRef.current;
                if (v) v.currentTime = Math.min(v.duration || 0, v.currentTime + 10);
                flashOsd("forward", "+10s");
              }}
              title="Tới 10s (L)"
            >
              <Forward10Icon size={18} />
            </button>
            <span className="time-label">
              {fmtDuration(cur)} / {fmtDuration(dur)}
            </span>
            <span style={{ flex: 1 }} />
            <button
              className={`ctl-btn ai-toggle${enhance !== "off" ? " on" : ""}${enhance === "anime4k" ? " ultra" : ""}`}
              onClick={(e) => {
                e.currentTarget.blur();
                cycleEnhance();
              }}
              title="Chất lượng hình ảnh realtime: Tắt → Nhẹ → Mạnh → Siêu nét"
            >
              <SparklesIcon size={14} />
              <span>{ENHANCE_LABELS[enhance]}</span>
            </button>
            <button
              className="ctl-btn rate-btn"
              onClick={() => {
                const v = videoRef.current;
                if (!v) return;
                const rates = [0.5, 0.75, 1, 1.25, 1.5, 2];
                const idx = rates.indexOf(rate);
                const next = rates[(idx + 1) % rates.length];
                setRate(next);
                v.playbackRate = next;
                flashOsd("rate", `${next}×`);
              }}
              title="Tốc độ phát"
            >
              {rate}×
            </button>
            <button
              className="ctl-btn"
              onClick={() => {
                const v = videoRef.current;
                if (!v) return;
                v.muted = !v.muted;
                setMuted(v.muted);
                setPref(MUTED_KEY, v.muted ? "1" : "0");
                flashOsd(v.muted ? "mute" : "vol", v.muted ? "Tắt tiếng" : "Bật tiếng");
              }}
              title="Tắt tiếng (M)"
            >
              <VolumeIcon size={18} muted={muted || volume === 0} />
            </button>
            <input
              type="range"
              min={0}
              max={1}
              step={0.05}
              value={muted ? 0 : volume}
              onChange={(e) => {
                const val = Number(e.target.value);
                setVolume(val);
                const v = videoRef.current;
                if (v) {
                  v.volume = val;
                  v.muted = val === 0;
                  setMuted(val === 0);
                }
                setPref(VOLUME_KEY, String(val));
                setPref(MUTED_KEY, val === 0 ? "1" : "0");
              }}
              className="vol-slider"
            />
            <button className="ctl-btn" onClick={toggleFullscreen} title="Toàn màn hình (F)">
              <FullscreenIcon size={17} />
            </button>
          </div>
        </div>
      </div>
      <p className="keys-hint">
        Phím tắt: Space/K phát-dừng · J/L lùi-tiến 10s · ←/→ ±5s · 0–9 nhảy % · ↑/↓ âm lượng · M tắt tiếng · F toàn màn hình · Nhấp đúp trái/phải ±10s, giữa toàn màn hình
      </p>
    </div>
  );
}
