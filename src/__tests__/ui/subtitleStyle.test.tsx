// @vitest-environment jsdom
//
// How subtitles look is chosen apart from the theme of the app, also when one
// extension brings both.
import { beforeEach, expect, it, vi } from "vitest";
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { ExtensionsPanel } from "../../components/ExtensionsPanel";
import SettingsPanel from "../../components/SettingsPanel";
import { SUBTITLE_STYLE_KEY } from "../../prefs";
import { chooseSubtitleStyle, subtitleCss, syncSubtitleStyles, useSubtitleStyles } from "../../subtitleStyle";
import { applyExtensionTheme, applyTheme } from "../../theme";
import type { PluginInfo } from "../../types";
import { fakeBackend, renderApp } from "./harness";

const base = {
  version: "1.0.0", author: "a", description: "d", domains: [], enabled: true, tags: [], settings: [], permissions: [], hosts: [],
  capabilities: { search: false, recommend: false, resolve: false, download: false }, kind: "theme",
};
const both = { ...base, id: "both", name: "Both", theme_vars: { "--accent": "#111111" }, subtitle_style: { color: "#aa0000" } } as unknown as PluginInfo;
const only = { ...base, id: "only", name: "Only", theme_vars: null, subtitle_style: { color: "#00bb00" } } as unknown as PluginInfo;
const colours = { ...base, id: "colours", name: "Colours", theme_vars: { "--accent": "#222222" } } as unknown as PluginInfo;

beforeEach(() => {
  fakeBackend({ get_setting: () => "", set_setting: () => null });
  applyTheme("annn-studio");
  syncSubtitleStyles([]);
});

function Shown() {
  const { chosen, options } = useSubtitleStyles();
  return <p data-testid="shown">{`${chosen.id} ${chosen.style.color} ${options.length}`}</p>;
}
const shown = () => screen.getByTestId("shown").textContent;

it("follows the theme until a style is chosen, and then stays", () => {
  renderApp(<Shown />);
  expect(shown()).toBe("theme #ffffff 4");
  act(() => syncSubtitleStyles([both, only, colours]));
  act(() => applyExtensionTheme(both));
  expect(shown()).toBe("theme #aa0000 6");
  act(() => chooseSubtitleStyle("ext:only"));
  expect(shown()).toBe("ext:only #00bb00 6");
  act(() => applyTheme("light"));
  expect(shown()).toBe("ext:only #00bb00 6");
  // The subtitles of a theme, under another theme.
  act(() => chooseSubtitleStyle("ext:both"));
  act(() => applyExtensionTheme(colours));
  expect(shown()).toBe("ext:both #aa0000 6");
});

it("goes back to the theme's when its extension is gone or off", () => {
  renderApp(<Shown />);
  act(() => syncSubtitleStyles([only]));
  act(() => chooseSubtitleStyle("ext:only"));
  act(() => syncSubtitleStyles([{ ...only, enabled: false }]));
  expect(shown()).toBe("theme #ffffff 4");
});

it("is chosen in Settings, beside the themes", () => {
  syncSubtitleStyles([both, only]);
  renderApp(
    <SettingsPanel
      themes={[both]} sources={[]} onSourcesChanged={vi.fn()} root="" videos={[]} onChooseFolder={vi.fn()} onResetFolder={vi.fn()}
      onRescan={vi.fn()} onDeleteVideo={vi.fn()} onResetAll={vi.fn()} onShowGuide={vi.fn()} onError={vi.fn()}
    />,
  );
  const subtitles = within(screen.getByRole("group", { name: "Subtitle style" }));
  const themes = within(screen.getByRole("group", { name: "Theme" }));
  expect(themes.queryByText("Only")).toBeNull();
  fireEvent.click(subtitles.getByRole("button", { name: /Only/ }));
  expect(localStorage.getItem(SUBTITLE_STYLE_KEY)).toBe("ext:only");
  expect(subtitles.getAllByRole("button", { pressed: true })).toHaveLength(1);
  expect(themes.getByRole("button", { pressed: true }).textContent).toMatch(/AnnnTube Studio/);
});

it("is told apart in Extensions, and installing only subtitles leaves the theme", async () => {
  const backend = fakeBackend({
    list_plugins: () => [],
    fetch_marketplace_extensions: () => [both, only, colours].map((e) => ({ ...e, installed: false, compatible: true })),
    install_marketplace_extension: () => null,
    get_setting: () => "",
    set_setting: () => null,
  });
  renderApp(<ExtensionsPanel onPluginsChanged={vi.fn()} onOpenSettings={vi.fn()} />);
  await screen.findAllByText("Both");
  const names = () => [...document.querySelectorAll(".ext-row-title")].map((e) => e.textContent);
  fireEvent.click(screen.getByRole("button", { name: "Themes" }));
  fireEvent.click(screen.getByRole("button", { name: "App" }));
  expect(names()).toEqual(["Both", "Colours"]);
  fireEvent.click(screen.getByRole("button", { name: "Subtitles" }));
  expect(names()).toEqual(["Both", "Only"]);
  fireEvent.click(document.querySelectorAll(".ext-row")[1]);
  fireEvent.click(await screen.findByRole("button", { name: /^Install/ }));
  await waitFor(() => expect(backend.of("install_marketplace_extension")).toHaveLength(1));
  await waitFor(() => expect(localStorage.getItem(SUBTITLE_STYLE_KEY)).toBe("ext:only"));
  expect(document.documentElement.style.getPropertyValue("--accent")).toBe("");
});

it("draws the line around the letters outside them", () => {
  const css = subtitleCss({ color: "#fff", outline: "#000", outline_width: 10, shadow: "#0008", shadow_y: 5, shadow_blur: 20 });
  expect(css.WebkitTextStroke).toBe("0.2em #000");
  expect(css.paintOrder).toBe("stroke fill");
  expect(css.textShadow).toBe("0 0.05em 0.2em #0008");
  expect(css.backgroundColor).toBe("transparent");
});
