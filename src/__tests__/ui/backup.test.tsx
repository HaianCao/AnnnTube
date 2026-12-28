// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { BackupCard } from "../../components/BackupCard";
import { fakeBackend, renderApp } from "./harness";

const off = { dir: "", every: "", last_at: null, error: null };
const info = {
  made_at: 1_700_000_000_000,
  follows: 3,
  playlists: 2,
  watched: 40,
  extensions: [
    { id: "here", name: "Here", installed: true },
    { id: "tube", name: "Tube", installed: false },
    { id: "gone", name: "Gone", installed: false },
  ],
};
const show = (errors: string[] = []) =>
  renderApp(<BackupCard onError={(e) => errors.push(e)} />);

describe("backups", () => {
  it("restores with the extensions chosen, telling which could not be installed", async () => {
    const user = userEvent.setup();
    const order: string[] = [];
    const backend = fakeBackend({
      get_capabilities: () => ({}),
      backup_schedule: () => off,
      "plugin:dialog|open": () => "D:\\b.json",
      read_backup: () => info,
      list_plugins: () => [],
      install_marketplace_extension: ({ id }) => {
        order.push(String(id));
        if (id === "gone") throw "not in the registry";
        return null;
      },
      restore_backup: () => {
        order.push("restore");
        return { follows: 3, playlists: 1, watched: 0, settings: { annntube_theme: "ocean", annntube_lang: "ja", "plugin.tube.enabled": "0" } };
      },
    });
    show();
    await user.click(screen.getByRole("button", { name: "Restore" }));
    const dialog = await screen.findByRole("dialog");
    expect(dialog.textContent).toContain("Follows: 3, playlists: 2, watched videos: 40");
    expect(screen.queryByLabelText("Here")).toBeNull();
    const confirm = screen.getAllByRole("button", { name: "Restore" }).find((b) => dialog.contains(b))!;
    await user.click(confirm);
    expect((await screen.findByRole("status")).textContent).toContain("follows: 3");
    expect(order).toEqual(["tube", "gone", "restore"]);
    expect(dialog.textContent).toContain("Gone: not in the registry");
    expect(backend.of("restore_backup")[0]).toEqual({ path: "D:\\b.json", settings: true });
    expect(localStorage.getItem("annntube_theme")).toBe("ocean");
    expect(localStorage.getItem("annntube_lang")).toBeNull();
    expect(localStorage.getItem("plugin.tube.enabled")).toBeNull();
  });

  it("says when a file is no backup", async () => {
    const user = userEvent.setup();
    const errors: string[] = [];
    fakeBackend({
      get_capabilities: () => ({}),
      backup_schedule: () => off,
      "plugin:dialog|open": () => "D:\\cat.json",
      read_backup: () => {
        throw '{"err":"backup.notOne","p":{}}';
      },
    });
    show(errors);
    await user.click(screen.getByRole("button", { name: "Restore" }));
    await waitFor(() => expect(errors[0]).toContain("not an AnnnTube backup"));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("asks for a folder before it backs up by itself, and shows why one failed", async () => {
    const user = userEvent.setup();
    let picked: string | null = null;
    const backend = fakeBackend({
      get_capabilities: () => ({}),
      backup_schedule: () => off,
      "plugin:dialog|open": () => picked,
      set_backup_schedule: ({ dir, every }) => ({
        dir, every, last_at: null, error: '{"err":"backup.noFolder","p":{"dir":"E:\\\\b"}}',
      }),
    });
    show();
    const often = screen.getByLabelText("Back up automatically");
    await user.selectOptions(often, "day");
    await waitFor(() => expect(often).toHaveProperty("disabled", false));
    expect(backend.of("set_backup_schedule")).toEqual([]);
    expect(often).toHaveProperty("value", "");
    picked = "E:\\b";
    await user.selectOptions(often, "week");
    expect((await screen.findByRole("alert")).textContent).toBe("The backup folder is not there: E:\\b");
    expect(backend.of("set_backup_schedule")).toEqual([{ dir: "E:\\b", every: "week" }]);
  });
});
