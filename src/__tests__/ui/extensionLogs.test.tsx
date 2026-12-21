// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ExtensionLogs } from "../../components/ExtensionLogs";
import type { PluginLogLine } from "../../api";
import { fakeBackend, renderApp } from "./harness";

describe("an extension's log", () => {
  it("lists what it printed and its errors, translated, and clears them", async () => {
    const user = userEvent.setup();
    let lines: PluginLogLine[] = [
      { at: Date.UTC(2026, 11, 21, 3, 0, 0), level: "log", text: "search: 12 results" },
      { at: Date.UTC(2026, 11, 21, 3, 0, 5), level: "error", text: JSON.stringify({ err: "plugin.timeout", p: {} }) },
    ];
    const backend = fakeBackend({
      plugin_logs: () => lines,
      clear_plugin_logs: () => {
        lines = [];
        return null;
      },
    });
    renderApp(<ExtensionLogs id="demo" />);

    const list = await screen.findByRole("list", { name: "Log" });
    const items = within(list).getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(items[0].textContent).toContain("search: 12 results");
    expect(items[1].textContent).toContain("ERROR The extension took too long");
    expect(items[1].className).toBe("error");

    await user.click(screen.getByRole("button", { name: "Clear" }));
    expect(await screen.findByText(/Nothing since the app started/)).toBeTruthy();
    expect(backend.of("clear_plugin_logs")).toEqual([{ id: "demo" }]);
    expect(screen.getByRole("button", { name: "Clear" })).toHaveProperty("disabled", true);
  });

  it("asks for the log again on Refresh", async () => {
    const user = userEvent.setup();
    const backend = fakeBackend({ plugin_logs: () => [] });
    renderApp(<ExtensionLogs id="demo" />);
    await screen.findByText(/Nothing since the app started/);
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() => expect(backend.of("plugin_logs")).toHaveLength(2));
  });
});
