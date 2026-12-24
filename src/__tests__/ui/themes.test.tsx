// @vitest-environment jsdom
//
// The themes of extensions stand beside the app's own in Settings, and come
// and go with their extensions.
import { beforeEach, expect, it, vi } from "vitest";
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import SettingsPanel from "../../components/SettingsPanel";
import { useI18n } from "../../i18n";
import { EXTENSION_THEME_KEY, THEME_KEY } from "../../prefs";
import { applyExtensionTheme, applyTheme, extensionThemes, recoverTheme, restoreTheme, syncExtensionTheme } from "../../theme";
import type { PluginInfo } from "../../types";
import { fakeBackend, renderApp } from "./harness";

const theme = (id: string, vars: Record<string, string>, more: object = {}) =>
  ({ id, name: id.toUpperCase(), kind: "theme", enabled: true, color_scheme: "dark", theme_vars: vars, ...more }) as unknown as PluginInfo;
const leaves = theme("leaves", { "--accent": "#111111", "--bg": "#222222" });
const source = { id: "a", name: "A", kind: "source", enabled: true } as unknown as PluginInfo;

const accent = () => document.documentElement.style.getPropertyValue("--accent");
const swatch = (name: RegExp) => screen.getByRole("button", { name });
const chosen = () => within(screen.getByRole("group", { name: "Theme" })).getAllByRole("button", { pressed: true }).map((b) => b.querySelector(".theme-name")?.textContent);

let db: Record<string, string>;
const changed = vi.fn();
beforeEach(() => {
  db = {};
  fakeBackend({
    get_setting: ({ key }) => db[key as string] ?? "",
    set_setting: ({ key, value }) => void (db[key as string] = value as string),
  });
  applyTheme("annn-studio");
});

const settings = (plugins: PluginInfo[]) => (
  <SettingsPanel
    themes={extensionThemes(plugins)} sources={plugins.filter((p) => p.kind === "source")} onSourcesChanged={changed}
    root="" videos={[]} onChooseFolder={vi.fn()} onResetFolder={vi.fn()} onRescan={vi.fn()}
    onDeleteVideo={vi.fn()} onResetAll={vi.fn()} onShowGuide={vi.fn()} onError={vi.fn()}
  />
);

it("offers the themes of extensions beside the app's own, one of them in use", () => {
  renderApp(settings([source, leaves, theme("off", {}, { enabled: false })]));
  expect(screen.queryByText("OFF")).toBeNull();
  expect(chosen()).toEqual(["AnnnTube Studio"]);
  fireEvent.click(swatch(/^LEAVES/));
  expect(chosen()).toEqual(["LEAVES"]);
  expect(accent()).toBe("#111111");
  fireEvent.click(swatch(/^Soft Paper/));
  expect(chosen()).toEqual(["Soft Paper"]);
  expect(accent()).toBe("");
});

it("goes back to the app's theme when the extension is gone or off", () => {
  applyTheme("light");
  for (const without of [[source], [{ ...leaves, enabled: false }]]) {
    applyExtensionTheme(leaves);
    expect(document.documentElement.dataset.theme).toBe("annn-studio");
    syncExtensionTheme(without);
    expect(accent()).toBe("");
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(localStorage.getItem(EXTENSION_THEME_KEY)).toBe("");
  }
});

it("shows the theme in use as its extension has it now, and no other", () => {
  applyExtensionTheme(leaves);
  syncExtensionTheme([theme("other", { "--accent": "#999999" }), theme("leaves", { "--accent": "#333333" })]);
  expect(accent()).toBe("#333333");
  expect(document.documentElement.style.getPropertyValue("--bg")).toBe("");
  applyTheme("light");
  syncExtensionTheme([leaves]);
  expect(accent()).toBe("");
});

it("knows whose the colours kept by an older version are", () => {
  localStorage.clear();
  localStorage.setItem("annntube_custom_theme_vars", '{"--bg":"#222222","--accent":"#111111"}');
  restoreTheme();
  expect(accent()).toBe("#111111");
  syncExtensionTheme([leaves]);
  expect(localStorage.getItem(EXTENSION_THEME_KEY)).toBe("leaves");
  localStorage.removeItem(EXTENSION_THEME_KEY);
  syncExtensionTheme([source]);
  expect(accent()).toBe("");
});

it("takes the theme from the database when the storage was cleared", async () => {
  applyTheme("light");
  applyExtensionTheme(leaves);
  localStorage.clear();
  await act(async () => expect(await recoverTheme()).toBe(true));
  expect(localStorage.getItem(THEME_KEY)).toBe("light");
  syncExtensionTheme([leaves]);
  expect(accent()).toBe("#111111");
  expect(await recoverTheme()).toBe(false);
});

const korean = { id: "lang-ko", name: "Korean", kind: "language", enabled: true, locale_code: "ko", locale_name: "한국어", locale_dict: { "settings.title": "설정" } } as unknown as PluginInfo;

it("offers the languages of extensions beside the app's own, and leaves one that is gone", () => {
  let sync: (list: PluginInfo[]) => void = () => undefined;
  const App = () => {
    sync = useI18n().syncLocales;
    return settings([]);
  };
  renderApp(<App />);
  expect(screen.queryByText("한국어")).toBeNull();
  act(() => sync([korean, source]));
  fireEvent.click(swatch(/한국어/));
  expect(swatch(/한국어/).getAttribute("aria-pressed")).toBe("true");
  expect(screen.getByText("설정")).toBeTruthy();
  for (const without of [[], [{ ...korean, enabled: false }]]) {
    act(() => sync([korean]));
    fireEvent.click(swatch(/한국어/));
    act(() => sync(without));
    expect(screen.queryByText("한국어")).toBeNull();
    expect(swatch(/^English/).getAttribute("aria-pressed")).toBe("true");
  }
});

it("turns a source on and off, and opens the options it has", async () => {
  const backend = fakeBackend({
    get_setting: () => "",
    set_plugin_enabled: () => null,
    plugin_settings: () => ({ fields: [{ key: "hd", type: "toggle", label: "Prefer HD" }], values: {}, secrets_set: [] }),
  });
  const tube = { ...source, id: "tube", name: "Tube", settings: [{ key: "hd" }] } as unknown as PluginInfo;
  renderApp(settings([source, tube]));
  expect(screen.queryByRole("button", { name: "Options of A" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Options of Tube" }));
  expect(await screen.findByText("Prefer HD")).toBeTruthy();
  fireEvent.click(screen.getByRole("checkbox", { name: "Tube" }));
  await waitFor(() => expect(changed).toHaveBeenCalled());
  expect(backend.of("set_plugin_enabled")).toEqual([{ id: "tube", enabled: false }]);
  expect(screen.queryByText("Prefer HD")).toBeNull();
});
