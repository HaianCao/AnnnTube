import { restoreDecor, setDecor, type ThemeDecor } from "./decor";
import { setPref, THEME_KEY } from "./prefs";

export type ThemeId = "annn-studio" | "midnight-ocean" | "sakura-night" | "light" | "warm-paper";

export interface ThemeMeta {
  id: ThemeId;
  name: string;
  kind: "dark" | "light";
  bg: string;
  surface: string;
  accent: string;
  accent2: string;
}

export const THEMES: ThemeMeta[] = [
  {
    id: "annn-studio",
    name: "AnnnTube Studio",
    kind: "dark",
    bg: "#08080c",
    surface: "#15151c",
    accent: "#ff2e63",
    accent2: "#8b5cf6",
  },
  {
    id: "midnight-ocean",
    name: "Xanh Đêm",
    kind: "dark",
    bg: "#070c17",
    surface: "#111a2e",
    accent: "#06b6d4",
    accent2: "#3b82f6",
  },
  {
    id: "sakura-night",
    name: "Tím Anime",
    kind: "dark",
    bg: "#100917",
    surface: "#1c1228",
    accent: "#ec4899",
    accent2: "#a855f7",
  },
  {
    id: "light",
    name: "Sáng (Light)",
    kind: "light",
    bg: "#f4f6fb",
    surface: "#ffffff",
    accent: "#e11d48",
    accent2: "#7c3aed",
  },
  {
    id: "warm-paper",
    name: "Giấy Dịu Mắt",
    kind: "light",
    bg: "#f5efe4",
    surface: "#fffdf8",
    accent: "#ea580c",
    accent2: "#e11d48",
  },
];

const CUSTOM_THEME_KEY = "annntube_custom_theme_vars";
const CUSTOM_SCHEME_KEY = "annntube_custom_theme_scheme";
const appliedCustomKeys = new Set<string>();

/** Whether a theme value is safe to apply: no way to load anything (url(),
 * image-set()) and no backslash escape that could spell one. Mirrors the
 * check the app makes when an extension is installed. */
export function isSafeThemeValue(v: string): boolean {
  if (!v || v.length > 64 || /[;{}<>\\]/.test(v)) return false;
  return !/(url|image|image-set|cross-fade|element|src)\s*\(/i.test(v);
}

function isSafeThemeVar(k: string, v: unknown): v is string {
  return /^--[a-z0-9-]{2,32}$/.test(k) && typeof v === "string" && isSafeThemeValue(v);
}

export function clearCustomThemeVars(): void {
  for (const k of appliedCustomKeys) {
    document.documentElement.style.removeProperty(k);
  }
  appliedCustomKeys.clear();
  setDecor(null);
  try {
    localStorage.removeItem(CUSTOM_THEME_KEY);
    localStorage.removeItem(CUSTOM_SCHEME_KEY);
  } catch { /* ignore */ }
}

export function applyCustomThemeVars(
  vars: Record<string, string> | null,
  colorScheme?: "dark" | "light" | null,
  decor?: ThemeDecor | null,
): void {
  clearCustomThemeVars();
  if (!vars) return;
  if (colorScheme === "light" || colorScheme === "dark") {
    document.documentElement.dataset.theme = colorScheme === "light" ? "light" : "annn-studio";
    try { localStorage.setItem(CUSTOM_SCHEME_KEY, colorScheme); } catch { /* ignore */ }
  }
  for (const [k, v] of Object.entries(vars)) {
    if (!isSafeThemeVar(k, v)) continue;
    document.documentElement.style.setProperty(k, v);
    appliedCustomKeys.add(k);
  }
  try { localStorage.setItem(CUSTOM_THEME_KEY, JSON.stringify(vars)); } catch { /* ignore */ }
  setDecor(decor);
}

/** Whether these are the colours an extension's theme was applied with. */
export function isCustomThemeApplied(vars: Record<string, string>): boolean {
  try {
    const applied = JSON.parse(localStorage.getItem(CUSTOM_THEME_KEY) ?? "{}") as Record<string, string>;
    // One by one: the same colours may come in another order.
    const names = Object.keys(vars);
    return names.length === Object.keys(applied).length && names.every((k) => applied[k] === vars[k]);
  } catch {
    return false;
  }
}

export function restoreCustomThemeVars(): void {
  restoreDecor();
  try {
    const scheme = localStorage.getItem(CUSTOM_SCHEME_KEY);
    if (scheme === "light" || scheme === "dark") {
      document.documentElement.dataset.theme = scheme === "light" ? "light" : "annn-studio";
    }
    const raw = localStorage.getItem(CUSTOM_THEME_KEY);
    if (!raw) return;
    const parsed = JSON.parse(raw) as Record<string, string>;
    if (parsed && typeof parsed === "object") {
      for (const [k, v] of Object.entries(parsed)) {
        if (isSafeThemeVar(k, v)) {
          document.documentElement.style.setProperty(k, v);
          appliedCustomKeys.add(k);
        }
      }
    }
  } catch { /* ignore */ }
}

export function loadTheme(): ThemeId {
  try {
    const v = localStorage.getItem(THEME_KEY) as ThemeId | null;
    if (v && THEMES.some((t) => t.id === v)) return v;
  } catch { /* ignore */ }
  return "annn-studio";
}

export function applyTheme(id: ThemeId, persist = true): void {
  clearCustomThemeVars();
  document.documentElement.dataset.theme = id;
  if (persist) {
    setPref(THEME_KEY, id);
  }
}
