import type { ExtensionKind } from "../types";
import { BrandLogo, GlobeIcon, PaletteIcon } from "./Icons";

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

/** The picture of an extension: its own, else its initials. */
export function ExtAvatar({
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
