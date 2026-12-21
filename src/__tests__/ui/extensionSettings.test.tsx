// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ExtensionSettings } from "../../components/ExtensionSettings";
import type { PluginSettings } from "../../api";
import { fakeBackend, renderApp } from "./harness";

const form = (): PluginSettings => ({
  fields: [
    { key: "server", type: "text", label: { en: "Server", vi: "Máy chủ" }, default: "https://a.example" },
    { key: "token", type: "secret", label: "API key", description: "From your account page." },
    { key: "limit", type: "number", label: "Results", min: 1, max: 50, default: 20 },
    { key: "hd", type: "toggle", label: "Prefer HD" },
    {
      key: "region",
      type: "select",
      label: "Region",
      default: "us",
      options: [
        { value: "us", label: "United States" },
        { value: "vn", label: { en: "Vietnam", vi: "Việt Nam" } },
      ],
    },
  ],
  values: { server: "https://a.example", limit: 20, hd: false, region: "us" },
  secrets_set: ["token"],
});

describe("an extension's settings form", () => {
  it("shows each field in the user's language and never the saved key", async () => {
    fakeBackend({ plugin_settings: form });
    renderApp(<ExtensionSettings id="demo" />);

    expect(await screen.findByLabelText("Server")).toHaveProperty("value", "https://a.example");
    expect(screen.getByText("From your account page.")).toBeTruthy();
    const key = screen.getByLabelText("API key") as HTMLInputElement;
    expect(key.type).toBe("password");
    expect(key.value).toBe("");
    expect(key.placeholder).toBe("Saved (type to replace)");
    expect(screen.getByRole("option", { name: "Vietnam" })).toBeTruthy();
    // Nothing changed yet, so nothing to save.
    expect(screen.getByRole("button", { name: "Save" })).toHaveProperty("disabled", true);
  });

  it("saves what changed and keeps a secret it was not given", async () => {
    const user = userEvent.setup();
    const backend = fakeBackend({ plugin_settings: form, set_plugin_settings: () => null });
    renderApp(<ExtensionSettings id="demo" />);

    const limit = await screen.findByLabelText("Results");
    await user.clear(limit);
    await user.type(limit, "35");
    await user.click(screen.getByLabelText("Prefer HD"));
    await user.selectOptions(screen.getByLabelText("Region"), "vn");
    await user.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(backend.of("set_plugin_settings")).toHaveLength(1));
    expect(backend.of("set_plugin_settings")[0]).toEqual({
      id: "demo",
      values: { server: "https://a.example", token: null, limit: 35, hd: true, region: "vn" },
    });
    expect(await screen.findByText("Saved")).toBeTruthy();
  });

  it("forgets a saved key when asked", async () => {
    const user = userEvent.setup();
    const backend = fakeBackend({ plugin_settings: form, set_plugin_settings: () => null });
    renderApp(<ExtensionSettings id="demo" />);

    await user.click(await screen.findByRole("button", { name: "Forget the saved value" }));
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(backend.of("set_plugin_settings")).toHaveLength(1));
    expect((backend.of("set_plugin_settings")[0].values as Record<string, unknown>).token).toBe("");
  });

  it("shows why saving failed, in the user's language", async () => {
    const user = userEvent.setup();
    fakeBackend({
      plugin_settings: form,
      set_plugin_settings: () => {
        throw JSON.stringify({ err: "ext.notInstalled", p: {} });
      },
    });
    renderApp(<ExtensionSettings id="demo" />);

    await user.click(await screen.findByLabelText("Prefer HD"));
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect((await screen.findByRole("alert")).textContent).toBe("This extension is not installed");
  });
});
