import { setPref } from "./api";

export type ThemeId = "annn-studio" | "midnight-ocean" | "sakura-night" | "light" | "warm-paper";

export interface ThemeMeta {
  id: ThemeId;
  name: string;
  kind: "Tối" | "Sáng";
  bg: string;
  surface: string;
  accent: string;
  accent2: string;
}

export const THEMES: ThemeMeta[] = [
  {
    id: "annn-studio",
    name: "AnnnTube Studio",
    kind: "Tối",
    bg: "#08080c",
    surface: "#15151c",
    accent: "#ff2e63",
    accent2: "#8b5cf6",
  },
  {
    id: "midnight-ocean",
    name: "Xanh Đêm",
    kind: "Tối",
    bg: "#070c17",
    surface: "#111a2e",
    accent: "#06b6d4",
    accent2: "#3b82f6",
  },
  {
    id: "sakura-night",
    name: "Tím Anime",
    kind: "Tối",
    bg: "#100917",
    surface: "#1c1228",
    accent: "#ec4899",
    accent2: "#a855f7",
  },
  {
    id: "light",
    name: "Sáng (Light)",
    kind: "Sáng",
    bg: "#f4f6fb",
    surface: "#ffffff",
    accent: "#e11d48",
    accent2: "#7c3aed",
  },
  {
    id: "warm-paper",
    name: "Giấy Dịu Mắt",
    kind: "Sáng",
    bg: "#f5efe4",
    surface: "#fffdf8",
    accent: "#ea580c",
    accent2: "#e11d48",
  },
];

const THEME_KEY = "annntube_theme";

export function loadTheme(): ThemeId {
  try {
    const v = localStorage.getItem(THEME_KEY) as ThemeId | null;
    if (v && THEMES.some((t) => t.id === v)) return v;
  } catch { /* ignore */ }
  return "annn-studio";
}

export function applyTheme(id: ThemeId, persist = true): void {
  document.documentElement.dataset.theme = id;
  if (persist) {
    setPref(THEME_KEY, id);
  }
}
