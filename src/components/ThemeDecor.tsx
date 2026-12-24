import { memo, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { setWindowCorner } from "../api";
import {
  artUrl,
  bend,
  CORNERS,
  cornerBytes,
  moveFlake,
  onThrow,
  spreadFlakes,
  SWAY_SECONDS,
  swayFrames,
  throwFlakes,
  throwFrom,
  useShownDecor,
  type CornerId,
  type DecorParticles,
  type DecorPasser,
  type DecorPiece,
  type DecorPlaceId,
  type Flake,
  type Pixels,
  type ThemeDecor as Decor,
} from "../decor";

const FRAME_MS = 1000 / 40;
/** A picture is drawn once at this many times its largest size and then
 * copied, instead of being drawn from its SVG in every frame. */
const SPRITE_SCALE = 1.5;

/** Whether the system asks for less movement; follows a change of it. */
function useCalm(): boolean {
  const query = useMemo(() => window.matchMedia?.("(prefers-reduced-motion: reduce)"), []);
  const [calm, setCalm] = useState(!!query?.matches);
  useEffect(() => {
    const onChange = () => setCalm(!!query?.matches);
    query?.addEventListener?.("change", onChange);
    return () => query?.removeEventListener?.("change", onChange);
  }, [query]);
  return calm;
}

/** Follows a change of how many pixels of the screen one of the page takes. */
function usePixelRatio(): number {
  const [ratio, setRatio] = useState(window.devicePixelRatio || 1);
  useEffect(() => {
    const query = window.matchMedia?.(`(resolution: ${ratio}dppx)`);
    const onChange = () => setRatio(window.devicePixelRatio || 1);
    query?.addEventListener?.("change", onChange);
    return () => query?.removeEventListener?.("change", onChange);
  }, [ratio]);
  return ratio;
}

let cornersSent: Promise<unknown> = Promise.resolve();

/** One after another: a small message, such as clearing a corner, could
 * overtake the large picture sent before it. */
function sendCorner(bytes: Uint8Array): void {
  cornersSent = cornersSent.then(() => setWindowCorner(bytes)).catch(() => undefined);
}

/** Puts a picture at a corner of the window, reaching out over the desktop.
 * Where the system has no such thing the theme goes without. */
function WindowCorner({ decor, piece, calm }: { decor: Decor; piece: DecorPiece; calm: boolean }) {
  const ratio = usePixelRatio();
  useEffect(() => {
    const corner = CORNERS.indexOf(piece.place as CornerId);
    let alive = true;
    const lay = async () => {
      const picture = await drawn(artUrl(decor.art[piece.art] ?? "", true), Math.round(piece.size * ratio));
      const { width, height } = picture;
      const [x, y] = [piece.x ?? 50, piece.y ?? 50];
      const count = piece.motion === "sway" && !calm ? swayFrames(width, height) : 1;
      const frames: Uint8ClampedArray[] = [];
      for (let i = 0; i < count; i++) {
        // A few at a time, so that the page goes on meanwhile.
        if (i % 4 === 3) await new Promise((go) => setTimeout(go));
        if (!alive) return;
        frames.push(count > 1 ? bend(picture, i / count, ...rootOf(piece)).data : picture.data);
      }
      const ms = Math.round((SWAY_SECONDS * 1000) / count);
      const at = { x: Math.round((width * x) / 100), y: Math.round((height * y) / 100) };
      sendCorner(cornerBytes(corner, { width, height, ...at, ms, frames }));
    };
    lay().catch(() => undefined);
    return () => {
      alive = false;
      sendCorner(cornerBytes(corner));
    };
  }, [decor, piece, ratio, calm]);
  return null;
}

async function sprites(art: Record<string, string>, p: DecorParticles): Promise<HTMLCanvasElement[]> {
  const px = Math.ceil(p.size[1] * SPRITE_SCALE);
  return Promise.all(
    p.art.map(async (name) => {
      const img = new Image(px, px);
      img.src = artUrl(art[name] ?? "");
      await img.decode();
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = px;
      canvas.getContext("2d")?.drawImage(img, 0, 0, px, px);
      return canvas;
    }),
  );
}

/** One canvas over the window with the particles of `layers`; `throws`: also
 * those thrown from what is clicked. */
function Falling({ decor, layers, throws }: { decor: Decor; layers: DecorParticles[]; throws?: DecorParticles }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    let alive = true;
    let frame = 0;
    let last = 0;
    let groups: { pictures: HTMLCanvasElement[]; flakes: Flake[] }[] = [];
    let stopThrow = () => {};

    const draw = (now: number) => {
      frame = 0;
      const since = now - last;
      if (since < FRAME_MS) return run();
      last = now;
      // After a pause go on from where they were instead of jumping.
      const dt = Math.min(since, 100) / 1000;
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      for (const g of groups) {
        g.flakes = g.flakes.filter((f) => moveFlake(f, dt, canvas.width, canvas.height));
        for (const f of g.flakes) {
          ctx.globalAlpha = f.alpha;
          ctx.setTransform(1, 0, 0, 1, f.x + Math.sin(f.phase) * f.sway, f.y);
          ctx.rotate((f.angle * Math.PI) / 180);
          ctx.drawImage(g.pictures[f.art], -f.size / 2, -f.size / 2, f.size, f.size);
        }
      }
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      run();
    };
    const run = () => {
      if (alive && !frame && !document.hidden && groups.some((g) => g.flakes.length > 0)) {
        frame = requestAnimationFrame(draw);
      }
    };
    const resize = () => {
      canvas.width = window.innerWidth;
      canvas.height = window.innerHeight;
      layers.forEach((p, i) => {
        if (groups[i]) groups[i].flakes = spreadFlakes(p, canvas.width, canvas.height);
      });
      run();
    };

    void Promise.all([...layers, ...(throws ? [throws] : [])].map((p) => sprites(decor.art, p)))
      .then((pictures) => {
        if (!alive) return;
        groups = pictures.map((p) => ({ pictures: p, flakes: [] }));
        const thrown = throws && groups[layers.length];
        if (thrown) {
          stopThrow = onThrow((x, y) => {
            thrown.flakes.push(...throwFlakes(thrown.pictures.length, x, y));
            run();
          });
        }
        resize();
      })
      // A picture that cannot be read: the page goes without.
      .catch(() => undefined);
    window.addEventListener("resize", resize);
    document.addEventListener("visibilitychange", run);
    return () => {
      alive = false;
      cancelAnimationFrame(frame);
      stopThrow();
      window.removeEventListener("resize", resize);
      document.removeEventListener("visibilitychange", run);
    };
  }, [decor, layers, throws]);
  return <canvas ref={ref} className="decor-canvas" />;
}

/** The picture in pixels, `height` of them high. */
async function drawn(url: string, height: number): Promise<Pixels> {
  const img = new Image();
  img.src = url;
  await img.decode();
  const width = Math.round((height * img.naturalWidth) / img.naturalHeight);
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) throw new Error("no canvas");
  ctx.drawImage(img, 0, 0, width, height);
  return { width, height, data: ctx.getImageData(0, 0, width, height).data };
}

const rootOf = (piece: DecorPiece) => piece.root ?? [50, 100];

/** A picture that stands in the wind. Every moment is worked out once and then
 * shown again. */
function Swaying({ url, piece, className }: { url: string; piece: DecorPiece; className: string }) {
  const { size } = piece;
  const [x, y] = rootOf(piece);
  const ref = useRef<HTMLCanvasElement>(null);
  const ratio = usePixelRatio();
  useEffect(() => {
    const canvas = ref.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    let alive = true;
    let timer = 0;
    drawn(url, Math.round(size * ratio))
      .then((picture) => {
        if (!alive) return;
        canvas.width = picture.width;
        canvas.height = picture.height;
        const count = swayFrames(picture.width, picture.height);
        const kept: ImageData[] = [];
        const step = () => {
          const i = Math.floor((performance.now() / 1000 / SWAY_SECONDS) * count) % count;
          // Nothing to do where it is not seen.
          if (!document.hidden && canvas.offsetParent) {
            const { width, height, data } = kept[i] ?? bend(picture, i / count, x, y);
            kept[i] ??= new ImageData(new Uint8ClampedArray(data), width, height);
            ctx.putImageData(kept[i], 0, 0);
          }
          timer = window.setTimeout(step, document.hidden ? 1000 : (SWAY_SECONDS * 1000) / count);
        };
        step();
      })
      // A picture that cannot be read: the page goes without.
      .catch(() => undefined);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [url, size, ratio, x, y]);
  return <canvas ref={ref} className={className} style={{ maxHeight: size }} />;
}

const pick = ([a, b]: [number, number]) => a + Math.random() * (b - a);

/** A picture that crosses the window, then waits before it comes again. */
function Passer({ decor, passer }: { decor: Decor; passer: DecorPasser }) {
  const [trip, setTrip] = useState<{ top: number; seconds: number } | null>(null);
  const url = useMemo(() => artUrl(decor.art[passer.art] ?? ""), [decor, passer]);
  useEffect(() => {
    if (trip) return;
    const timer = window.setTimeout(
      () => setTrip({ top: pick(passer.top), seconds: pick(passer.seconds) }),
      pick(passer.every) * 1000,
    );
    return () => window.clearTimeout(timer);
  }, [trip, passer]);
  if (!trip) return null;
  return (
    <div
      className="decor-passer"
      style={{ top: `${trip.top}%`, animationDuration: `${trip.seconds}s` }}
      onAnimationEnd={(e) => e.target === e.currentTarget && setTrip(null)}
    >
      <img src={url} alt="" style={{ height: passer.size }} />
    </div>
  );
}

function Piece({ decor, piece }: { decor: Decor; piece: DecorPiece }) {
  const [hops, setHops] = useState(0);
  const calm = useCalm();
  const url = useMemo(() => artUrl(decor.art[piece.art] ?? "", calm), [decor, piece, calm]);
  const strip = piece.repeat || piece.place === "topbar";
  const disc = piece.motion === "turn" && piece.place === "ground";
  const style: CSSProperties = { opacity: (piece.opacity ?? 100) / 100 };
  if (strip) {
    style.height = piece.size;
    style.backgroundImage = `url("${url}")`;
  } else if (piece.place === "ground") {
    style.left = `${piece.x ?? 50}%`;
    if (disc) style.bottom = -piece.size;
  }
  return (
    <span
      className={`decor-piece decor-at-${piece.place}${strip ? ` decor-strip decor-${piece.motion ?? "none"}` : ""}${piece.tap ? " decor-tap" : ""}`}
      style={style}
      onClick={
        piece.tap
          ? (e) => {
              const at = e.currentTarget.getBoundingClientRect();
              throwFrom(at.left + at.width / 2, at.top + at.height / 4);
              setHops((n) => n + 1);
            }
          : undefined
      }
    >
      {!strip && (
        <span key={hops} className={hops > 0 ? "decor-hop" : undefined}>
          {piece.motion === "sway" && !calm ? (
            <Swaying url={url} piece={piece} className="decor-sway" />
          ) : (
            <img
              className={`decor-${piece.motion ?? "none"}`}
              src={url}
              alt=""
              draggable={false}
              style={disc ? { height: piece.size * 2 } : { maxHeight: piece.size }}
            />
          )}
        </span>
      )}
    </span>
  );
}

/** The theme's pictures for one place of the app; nothing without any. */
export function DecorPlace({ place }: { place: DecorPlaceId }) {
  const decor = useShownDecor();
  const pieces = decor?.pieces?.filter((p) => p.place === place && !p.spread) ?? [];
  if (!decor || pieces.length === 0) return null;
  const room = place === "sidebar" ? { flex: `0 1 ${Math.max(...pieces.map((p) => p.size))}px` } : undefined;
  return (
    <span className={`decor-place decor-place-${place}`} style={room} aria-hidden="true">
      {pieces.map((p, i) => (
        <Piece key={`${p.art}-${i}`} decor={decor} piece={p} />
      ))}
    </span>
  );
}

/** What a theme adds over and behind the whole window. `paused`: a video fills
 * it, so nothing moves and nothing is drawn. */
export const ThemeDecor = memo(function ThemeDecor({ paused }: { paused: boolean }) {
  const decor = useShownDecor();
  const calm = useCalm();
  const [behind, front] = useMemo(() => {
    const all = decor?.particles ?? [];
    return [all.filter((p) => !p.front), all.filter((p) => p.front)];
  }, [decor]);

  if (!decor || paused) return null;
  return (
    <>
      {decor.pieces
        ?.filter((p) => CORNERS.includes(p.place as CornerId))
        .map((p) => <WindowCorner key={p.place} decor={decor} piece={p} calm={calm} />)}
      <div className="decor decor-behind" aria-hidden="true">
        <DecorPlace place="ground" />
        {!calm && behind.length > 0 && <Falling decor={decor} layers={behind} />}
      </div>
      {decor.pieces
        ?.filter((p) => p.spread)
        .map((p, i) => (
          <img
            key={`${p.art}-${i}`}
            className={`decor-spread decor-${p.motion ?? "none"}`}
            src={artUrl(decor.art[p.art] ?? "", calm)}
            alt=""
            aria-hidden="true"
            style={{ "--spread": (p.spread ?? 0) / 100, "--y": (p.y ?? 50) / 100 } as CSSProperties}
          />
        ))}
      <div className="decor decor-front" aria-hidden="true">
        <DecorPlace place="topbar" />
        {!calm && (front.length > 0 || behind.length > 0) && (
          <Falling decor={decor} layers={front} throws={front[0] ?? behind[0]} />
        )}
        {!calm && decor.passers?.map((p, i) => <Passer key={`${p.art}-${i}`} decor={decor} passer={p} />)}
      </div>
    </>
  );
});
