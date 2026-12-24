import { autoUpdateExtensions, listPlugins } from "./api";
import { applyCustomThemeVars, isCustomThemeApplied } from "./theme";

/** Updates the extensions that have a new version, and shows the theme in use
 * as it is now if it was one of them. Gives the names of those updated. */
export async function updateExtensionsAndTheme(): Promise<string[]> {
  const before = await listPlugins();
  const names = await autoUpdateExtensions();
  const old = before.find((p) => p.theme_vars && isCustomThemeApplied(p.theme_vars));
  if (names.length === 0 || !old) return names;
  const now = (await listPlugins()).find((p) => p.id === old.id);
  // Not if another theme was chosen meanwhile.
  if (now?.theme_vars && isCustomThemeApplied(old.theme_vars!)) {
    applyCustomThemeVars(now.theme_vars, now.color_scheme, now.decor);
  }
  return names;
}
