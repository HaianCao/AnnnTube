// How subtitles look. It is chosen apart from the theme of the app: one of the
// app's own styles, one an extension brings, or whichever goes with the theme
// in use.

import { useSyncExternalStore, type CSSProperties } from "react";
import type { I18nKey } from "./i18n";
import { setPref, SUBTITLE_STYLE_KEY } from "./prefs";
import { useThemeInUse } from "./theme";
import type { PluginInfo } from "./types";

/** Lengths are in percent of the size of the text; colours are `#rrggbb(aa)`.
 * Mirrors src-tauri/src/plugins/subtitle_style.rs. */
export interface SubtitleStyle {
  font?: "sans" | "soft" | "serif" | "mono" | null;
  weight?: number | null;
  italic?: boolean;
  spacing?: number;
  color: string;
  background?: string | null;
  border?: string | null;
  radius?: number;
  outline?: string | null;
  outline_width?: number;
  shadow?: string | null;
  shadow_y?: number;
  shadow_blur?: number;
}

export const SUBTITLE_STYLES = {
  box: { weight: 500, color: "#ffffff", background: "#000000b8", radius: 28, shadow: "#000000e6", shadow_y: 5, shadow_blur: 15 },
  outline: { weight: 700, color: "#ffffff", outline: "#000000", outline_width: 14, shadow: "#000000b3", shadow_y: 6, shadow_blur: 14 },
  yellow: { weight: 600, color: "#ffe14d", outline: "#000000", outline_width: 12, shadow: "#000000b3", shadow_y: 6, shadow_blur: 14 },
} satisfies Record<string, SubtitleStyle>;
type OwnStyle = keyof typeof SUBTITLE_STYLES;

// Only fonts that have every letter of Vietnamese.
const FONTS = {
  sans: '"Segoe UI", system-ui, -apple-system, sans-serif',
  soft: 'Candara, "Avenir Next", "Segoe UI", system-ui, sans-serif',
  serif: 'Cambria, "Palatino Linotype", Palatino, "Noto Serif", serif',
  mono: 'Consolas, Menlo, "DejaVu Sans Mono", monospace',
};

const em = (percent: number | undefined) => `${(percent ?? 0) / 100}em`;

/** The style as CSS for the element that holds the text. */
export function subtitleCss(s: SubtitleStyle): CSSProperties {
  return {
    fontFamily: FONTS[s.font ?? "sans"] ?? FONTS.sans,
    fontWeight: s.weight ?? 500,
    fontStyle: s.italic ? "italic" : "normal",
    letterSpacing: em(s.spacing),
    color: s.color,
    backgroundColor: s.background ?? "transparent",
    boxShadow: s.border ? `inset 0 0 0 0.08em ${s.border}` : "none",
    borderRadius: em(s.radius),
    // Half of the line lies under the letter.
    WebkitTextStroke: s.outline && s.outline_width ? `${em(s.outline_width * 2)} ${s.outline}` : undefined,
    paintOrder: "stroke fill",
    textShadow: s.shadow ? `0 ${em(s.shadow_y)} ${em(s.shadow_blur)} ${s.shadow}` : "none",
  };
}

/** `theme`, `own:` and one of the app's, or `ext:` and an extension's id. */
export type SubtitleChoice = "theme" | `own:${OwnStyle}` | `ext:${string}`;

export interface SubtitleOption {
  id: SubtitleChoice;
  /** The app's own have a name to translate, those of extensions theirs. */
  label: { key: I18nKey } | { name: string };
  style: SubtitleStyle;
}

let ofExtensions: PluginInfo[] = [];
let changes = 0;
const listeners = new Set<() => void>();
const changed = () => {
  changes += 1;
  listeners.forEach((l) => l());
};
const subscribe = (onChange: () => void) => {
  listeners.add(onChange);
  return () => void listeners.delete(onChange);
};

function stored(): string {
  try {
    return localStorage.getItem(SUBTITLE_STYLE_KEY) ?? "";
  } catch {
    return "";
  }
}

export function chooseSubtitleStyle(id: SubtitleChoice): void {
  setPref(SUBTITLE_STYLE_KEY, id);
  changed();
}

/** The styles on offer follow the installed extensions. */
export function syncSubtitleStyles(plugins: PluginInfo[]): void {
  ofExtensions = plugins.filter((p) => p.kind === "theme" && p.enabled && p.subtitle_style);
  changed();
}

/** Every style there is to choose, and the one chosen. One whose extension is
 * gone gives way to that of the theme. */
export function useSubtitleStyles(): { options: SubtitleOption[]; chosen: SubtitleOption; themed: string | null } {
  useSyncExternalStore(subscribe, () => `${changes} ${stored()}`);
  const theme = useThemeInUse();
  const themed = "extension" in theme ? ofExtensions.find((p) => p.id === theme.extension) : undefined;
  const options: SubtitleOption[] = [
    { id: "theme", label: { key: "subs.theme" }, style: themed?.subtitle_style ?? SUBTITLE_STYLES.box },
    ...(Object.keys(SUBTITLE_STYLES) as OwnStyle[]).map((k): SubtitleOption => ({
      id: `own:${k}`,
      label: { key: `subs.${k}` },
      style: SUBTITLE_STYLES[k],
    })),
    ...ofExtensions.map((p): SubtitleOption => ({ id: `ext:${p.id}`, label: { name: p.name }, style: p.subtitle_style! })),
  ];
  const id = stored();
  return { options, chosen: options.find((o) => o.id === id) ?? options[0], themed: themed?.id ?? null };
}
