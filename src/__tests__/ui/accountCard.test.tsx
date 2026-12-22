// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { emit } from "@tauri-apps/api/event";
import type { AccountUpdate } from "../../api";
import { AccountCard } from "../../components/AccountCard";
import { fakeBackend, renderApp } from "./harness";

// The device's capabilities are asked once and kept, so every test shares these.
vi.mock("../../capabilities", async (original) => ({
  ...(await original<typeof import("../../capabilities")>()),
  useCapabilities: () => ({ browser_cookies: true, sign_in_window: true }),
}));

const send = (u: AccountUpdate) => act(() => emit("account://update", u));

function show(handlers: Parameters<typeof fakeBackend>[0] = {}, inApp = true) {
  const backend = fakeBackend({
    plugin_account: () => "signed_out",
    get_setting: () => "",
    set_setting: () => null,
    plugin_sign_in: () => null,
    plugin_cancel_sign_in: () => null,
    plugin_sign_out: () => null,
    ...handlers,
  });
  renderApp(
    <AccountCard id="tube" name="Tube" loginUrl="https://tube.test/login" inApp={inApp} justInstalled={false} />,
  );
  return { backend };
}

describe("a source's account", () => {
  it("shows on the button how the sign-in goes, then lets the user sign out", async () => {
    const user = userEvent.setup();
    const { backend } = show();
    await act(async () => {});

    await user.click(screen.getByRole("button", { name: "Sign In" }));
    expect(backend.of("plugin_sign_in")).toEqual([{ id: "tube", title: "Sign in to Tube" }]);
    await send({ id: "tube", state: "waiting" });
    expect(screen.getByRole("button", { name: /Waiting for you/ }).getAttribute("aria-busy")).toBe("true");
    expect(screen.getByRole("button", { name: "Cancel" })).toBeTruthy();

    await send({ id: "tube", state: "checking" });
    expect(screen.getByRole<HTMLButtonElement>("button", { name: /Finishing/ }).disabled).toBe(true);
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();

    await send({ id: "tube", state: "signed_in" });
    expect(screen.getByRole("button", { name: "Signed in" })).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Sign out" }));
    expect(backend.of("plugin_sign_out")).toEqual([{ id: "tube" }]);
    await send({ id: "tube", state: "signed_out" });
    expect(screen.getByRole("button", { name: "Sign In" })).toBeTruthy();
  });

  it("takes no notice of another source, and says why a sign-in failed", async () => {
    show({ plugin_account: () => "signed_in" });
    await screen.findByRole("button", { name: "Signed in" });
    await send({ id: "other", state: "waiting" });
    expect(screen.getByRole("button", { name: "Signed in" })).toBeTruthy();
    await send({ id: "tube", state: "signed_out", error: "no window" });
    expect(screen.getByRole("alert").textContent).toBe("no window");
  });

  it("says when the picked browser's cookies cannot be read", async () => {
    const user = userEvent.setup();
    const { backend } = show({ plugin_check_browser: () => "locked", "plugin:opener|open_url": () => null }, false);
    await act(async () => {});
    await user.selectOptions(screen.getByRole("combobox"), "edge");
    await waitFor(() => expect(screen.getByText(/Microsoft Edge is open/)).toBeTruthy());
    expect(backend.of("set_setting")).toEqual([{ key: "plugin.tube.cookies_browser", value: "edge" }]);
  });
});
