// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { PairEvent } from "../../api";
import { ReadCodeDialog, ShowCodeDialog } from "../../components/PairDialogs";
import { fakeBackend, renderApp } from "./harness";

vi.mock("../../pairPicture", () => ({
  drawCode: () => undefined,
  lightness: async () => new Uint8Array([1, 0, 0, 0, 9]),
}));

const info = {
  made_at: 1_700_000_000_000,
  follows: 1,
  playlists: 1,
  watched: 1,
  extensions: [{ id: "tube", name: "Tube", installed: true, sign_in: true }],
};
/** Sends events as the core does, over the channel it was given. */
const teller = () => {
  let to: { onmessage: (e: PairEvent) => void } | undefined;
  return {
    take: (args: Record<string, unknown>) => void (to = args.onEvent as typeof to),
    tell: (e: PairEvent) => act(() => to?.onmessage(e)),
    ready: () => waitFor(() => expect(to).toBeTruthy()),
  };
};

describe("two computers meeting", () => {
  it("asks before the other gets anything, and keeps this one's settings", async () => {
    const user = userEvent.setup();
    const core = teller();
    const backend = fakeBackend({
      get_capabilities: () => ({}),
      show_pairing_code: (a) => (core.take(a), { side: 1, squares: "1", minutes: 5 }),
      accept_pairing: () => null,
      stop_pairing: () => null,
      list_plugins: () => [],
      restore_backup: () => ({ follows: 1, playlists: 0, watched: 0, settings: {} }),
    });
    renderApp(<ShowCodeDialog onClose={() => undefined} />);
    await screen.findByRole("button", { name: "Copy the picture" });
    core.tell({ type: "ask", name: "Laptop", digits: "123 456" });
    expect(screen.getByRole("alert").textContent).toBe("Laptop wants to sync with this computer.");
    expect(screen.getByText("123 456")).toBeTruthy();
    expect(backend.of("accept_pairing")).toEqual([]);
    await user.click(screen.getByLabelText("Send this computer's API keys too"));
    await user.click(screen.getByRole("button", { name: "Agree" }));
    expect(backend.of("accept_pairing")).toEqual([{ keys: false }]);

    core.tell({ type: "exchanging" });
    core.tell({ type: "received", name: "Laptop", info });
    expect(screen.getByRole("dialog", { name: "Data from Laptop" })).toBeTruthy();
    await screen.findByRole("status");
    expect(screen.getByRole("dialog").textContent).toContain("Sign in on this computer to: Tube.");
    expect(backend.of("restore_backup")).toEqual([{ path: null, settings: false }]);
  });

  it("takes a pasted picture, and another when that was of no use", async () => {
    const core = teller();
    let bad = true;
    const backend = fakeBackend({
      get_capabilities: () => ({}),
      read_pairing_code: () => {
        if (bad) throw '{"err":"pair.noCode","p":{}}';
        return "ANNNTUBE1:x";
      },
      join_pairing: (a) => (core.take(a), null),
      stop_pairing: () => null,
    });
    const view = renderApp(<ReadCodeDialog onClose={() => undefined} />);
    const paste = () =>
      fireEvent.paste(window, { clipboardData: { files: [new File(["x"], "a.png", { type: "image/png" })] } });
    paste();
    expect((await screen.findByRole("alert")).textContent).toContain("no AnnnTube QR code");
    bad = false;
    paste();
    await core.ready();
    expect(backend.of("join_pairing")[0]).toMatchObject({ code: "ANNNTUBE1:x", keys: true });
    core.tell({ type: "waiting", digits: "123 456" });
    expect(screen.getByText("123 456")).toBeTruthy();
    core.tell({ type: "failed", error: '{"err":"pair.declined","p":{}}' });
    expect(screen.getByRole("alert").textContent).toBe("The other computer declined or did not answer.");
    view.unmount();
    await waitFor(() => expect(backend.of("stop_pairing").length).toBe(1));
  });
});
