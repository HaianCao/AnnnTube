// @vitest-environment jsdom
//
// Installing a language or theme puts it to use; updating one leaves the
// language and colours in use as they are.
import { expect, it, vi } from "vitest";
import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { ExtensionsPanel } from "../../components/ExtensionsPanel";
import { LANG_KEY, useI18n } from "../../i18n";
import { applyCustomThemeVars, isCustomThemeApplied } from "../../theme";
import { fakeBackend, renderApp } from "./harness";

const base = {
  version: "1.0.0", author: "a", description: "d", domains: [], enabled: true, tags: [], settings: [], permissions: [], hosts: [],
  capabilities: { search: false, recommend: false, resolve: false, download: false },
};
const language = { ...base, id: "lang-ja", name: "Japanese", kind: "language", locale_code: "ja", locale_name: "日本語", locale_dict: {} };
const theme = { ...base, id: "theme-x", name: "Colours", kind: "theme", theme_vars: { "--accent": "#111111" } };

function UseJapanese() {
  const { setLang } = useI18n();
  return <button onClick={() => setLang("ja")}>use Japanese</button>;
}

/** Opens the page with `old` installed (or not) and presses Install or Update. */
async function press(item: typeof language | typeof theme, old: typeof item | null, before?: () => Promise<void>) {
  const backend = fakeBackend({
    list_plugins: () => (old ? [old] : []),
    fetch_marketplace_extensions: () => [{ ...item, version: "1.0.1", has_update: !!old, installed: !!old, compatible: true }],
    install_marketplace_extension: () => null,
    get_setting: () => "",
    set_setting: () => null,
  });
  renderApp(<><UseJapanese /><ExtensionsPanel onPluginsChanged={vi.fn()} onOpenSettings={vi.fn()} /></>);
  fireEvent.click((await screen.findAllByText(item.name))[0]);
  await before?.();
  fireEvent.click(await screen.findByRole("button", { name: old ? /v1\.0\.1/ : /^Install/ }));
  await waitFor(() => expect(backend.of("install_marketplace_extension")).toHaveLength(1));
  await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
}

it("switches to a language just installed", async () => {
  await press(language, null);
  expect(localStorage.getItem(LANG_KEY)).toBe("ja");
});

it("keeps the language in use when another one is updated", async () => {
  await press(language, language);
  expect(localStorage.getItem(LANG_KEY)).toBe("en");
});

it("keeps the language updated while it is in use", async () => {
  await press(language, language, async () => { fireEvent.click(screen.getByText("use Japanese")); });
  expect(localStorage.getItem(LANG_KEY)).toBe("ja");
});

it("updates the colours only when the theme is in use", async () => {
  const newer = { ...theme, theme_vars: { "--accent": "#222222" } };
  await press(newer, theme);
  expect(isCustomThemeApplied(newer.theme_vars)).toBe(false);
});

it("shows the new colours of the theme in use", async () => {
  const newer = { ...theme, theme_vars: { "--accent": "#222222" } };
  applyCustomThemeVars(theme.theme_vars);
  await press(newer, theme);
  expect(isCustomThemeApplied(newer.theme_vars)).toBe(true);
});
