import { useSyncExternalStore } from "react";
import { getSetting } from "./api";
import { restoreDecor, sameValue, setDecor } from "./decor";
import { EXTENSION_THEME_KEY, setPref, THEME_KEY } from "./prefs";
import type { PluginInfo } from "./types";

export type ThemeId = "annn-studio" | "midnight-ocean" | "sakura-night" | "light" | "warm-paper";

/** The app's own themes; their colours are in styles.css. */
export const THEMES: { id: ThemeId; kind: "dark" | "light" }[] = [
  { id: "annn-studio", kind: "dark" },
  { id: "midnight-ocean", kind: "dark" },
  { id: "sakura-night", kind: "dark" },
  { id: "light", kind: "light" },
  { id: "warm-paper", kind: "light" },
];

/** What an extension gives as a theme. */
export type ExtensionTheme = Pick<PluginInfo, "id" | "theme_vars" | "color_scheme" | "decor">;

/** The themes installed extensions add to the app's own. */
export const extensionThemes = (plugins: PluginInfo[]) =>
  plugins.filter((p) => p.kind === "theme" && p.enabled && p.theme_vars);

/** The app's theme that a theme of an extension changes the colours of. */
export const baseTheme = (scheme: ExtensionTheme["color_scheme"]): ThemeId =>
  scheme === "light" ? "light" : "annn-studio";

// The colours in use are kept too: they are there before the list of
// extensions is.
const CUSTOM_THEME_KEY = "annntube_custom_theme_vars";
const CUSTOM_SCHEME_KEY = "annntube_custom_theme_scheme";
const appliedCustomKeys = new Set<string>();

function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

/** Whether a theme value is safe to apply: no way to load anything (url(),
 * image-set()) and no backslash escape that could spell one. Mirrors the
 * check the app makes when an extension is installed. */
export function isSafeThemeValue(v: string): boolean {
  if (!v || v.length > 64 || /[;{}<>\\]/.test(v)) return false;
  return !/(url|image|image-set|cross-fade|element|src)\s*\(/i.test(v);
}

/** The colours of a theme that may be applied. */
export function safeThemeVars(vars: Record<string, string> | null | undefined): Record<string, string> {
  return Object.fromEntries(
    Object.entries(vars ?? {}).filter(
      ([k, v]) => /^--[a-z0-9-]{2,32}$/.test(k) && typeof v === "string" && isSafeThemeValue(v),
    ),
  );
}

function clearColours(): void {
  for (const k of appliedCustomKeys) document.documentElement.style.removeProperty(k);
  appliedCustomKeys.clear();
}

function showColours(vars: Record<string, string>, scheme: ExtensionTheme["color_scheme"]): void {
  clearColours();
  document.documentElement.dataset.theme = baseTheme(scheme);
  for (const [k, v] of Object.entries(safeThemeVars(vars))) {
    document.documentElement.style.setProperty(k, v);
    appliedCustomKeys.add(k);
  }
}

const listeners = new Set<() => void>();

/** The theme in use: `ext:` and the extension's id, or the app's own. */
const themeInUse = () => {
  const extension = read(EXTENSION_THEME_KEY);
  return extension ? `ext:${extension}` : loadTheme();
};

const subscribe = (onChange: () => void) => {
  listeners.add(onChange);
  return () => void listeners.delete(onChange);
};

/** The id of the extension whose theme is in use, or the app's own theme. */
export function useThemeInUse(): { extension: string } | { own: ThemeId } {
  const key = useSyncExternalStore(subscribe, themeInUse);
  return key.startsWith("ext:") ? { extension: key.slice(4) } : { own: key as ThemeId };
}

function setInUse(extension: string): void {
  if (read(EXTENSION_THEME_KEY) !== extension) setPref(EXTENSION_THEME_KEY, extension);
  listeners.forEach((l) => l());
}

/** The app's theme last chosen: in use, or what an extension's goes back to. */
export function loadTheme(): ThemeId {
  const v = read(THEME_KEY);
  return THEMES.find((x) => x.id === v)?.id ?? "annn-studio";
}

/** Puts one of the app's themes to use. */
export function applyTheme(id: ThemeId): void {
  if (read(THEME_KEY) !== id) setPref(THEME_KEY, id);
  clearColours();
  document.documentElement.dataset.theme = id;
  try {
    localStorage.removeItem(CUSTOM_THEME_KEY);
    localStorage.removeItem(CUSTOM_SCHEME_KEY);
  } catch { /* ignore */ }
  setDecor(null);
  setInUse("");
}

/** Puts the theme of an extension to use. */
export function applyExtensionTheme({ id, theme_vars, color_scheme, decor }: ExtensionTheme): void {
  const vars = theme_vars ?? {};
  showColours(vars, color_scheme);
  try {
    localStorage.setItem(CUSTOM_THEME_KEY, JSON.stringify(vars));
    localStorage.setItem(CUSTOM_SCHEME_KEY, color_scheme ?? "");
  } catch { /* ignore */ }
  setDecor(decor);
  setInUse(id);
}

/** Shows the theme that was in use when the app was closed. */
export function restoreTheme(): void {
  document.documentElement.dataset.theme = loadTheme();
  const kept = read(CUSTOM_THEME_KEY);
  if (!kept) return;
  try {
    const vars = JSON.parse(kept) as Record<string, string>;
    showColours(vars, read(CUSTOM_SCHEME_KEY) === "light" ? "light" : "dark");
    restoreDecor();
  } catch { /* ignore */ }
}

/** The theme in use follows the installed extensions: it is shown as its
 * extension has it now, and goes when that does. */
export function syncExtensionTheme(plugins: PluginInfo[]): void {
  const themes = extensionThemes(plugins);
  const kept = read(CUSTOM_THEME_KEY);
  let id = read(EXTENSION_THEME_KEY);
  if (id === null && kept) {
    // From a version that kept only the colours, which tell whose they are.
    try {
      const colours = JSON.parse(kept) as object;
      id = themes.find((p) => sameValue(p.theme_vars, colours))?.id ?? "";
    } catch { /* not known then */ }
  }
  if (!id && !kept) return;
  const theme = themes.find((p) => p.id === id);
  if (theme) applyExtensionTheme(theme);
  else applyTheme(loadTheme());
}

/** Takes the theme from the app's database when the WebView lost its storage.
 * Whether it did. */
export async function recoverTheme(): Promise<boolean> {
  if ([THEME_KEY, EXTENSION_THEME_KEY, CUSTOM_THEME_KEY].some((k) => read(k) !== null)) return false;
  const [own, extension] = await Promise.all([getSetting(THEME_KEY), getSetting(EXTENSION_THEME_KEY)]);
  // Not if one was chosen meanwhile.
  if ((!own && !extension) || read(THEME_KEY) !== null || read(EXTENSION_THEME_KEY) !== null) return false;
  if (own) localStorage.setItem(THEME_KEY, own);
  if (extension) localStorage.setItem(EXTENSION_THEME_KEY, extension);
  restoreTheme();
  listeners.forEach((l) => l());
  return true;
}
