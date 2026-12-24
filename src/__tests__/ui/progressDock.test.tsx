// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { emit } from "@tauri-apps/api/event";
import { ProgressDock } from "../../components/ProgressDock";
import { useI18n } from "../../i18n";
import type { DownloadEvent } from "../../types";
import { fakeBackend, renderApp } from "./harness";

const send = (d: DownloadEvent) => act(() => emit("download://update", d));

describe("the download corner", () => {
  it("shows a queued download, then its progress, and cancels that one", async () => {
    const user = userEvent.setup();
    const backend = fakeBackend({ cancel_download: () => null });
    renderApp(<ProgressDock />);
    // Let the dock start listening before the events come.
    await act(async () => {});

    await send({ id: "a", title: "First video", status: "running", progress: 40, downloaded: 40 * 1024 * 1024, total: 100 * 1024 * 1024, speed: 2 * 1024 * 1024, eta: 30 });
    await send({ id: "b", title: "Second video", status: "queued", progress: 0 });

    expect(await screen.findByText("Downloading video")).toBeTruthy();
    expect(screen.getByText("Video waiting to download")).toBeTruthy();
    expect(screen.getByText(/40\.0 MB \/ 100\.0 MB · 2\.0 MB\/s · 0:30 left/)).toBeTruthy();

    const cancels = screen.getAllByRole("button", { name: "Cancel" });
    expect(cancels).toHaveLength(2);
    await user.click(cancels[1]);
    await waitFor(() => expect(backend.of("cancel_download")).toEqual([{ id: "b" }]));
  });

  it("marks a finished download done and lets it be closed", async () => {
    const user = userEvent.setup();
    fakeBackend();
    renderApp(<ProgressDock />);
    await act(async () => {});

    await send({ id: "a", title: "First video", status: "done", progress: 100 });
    expect(await screen.findByText("Video downloaded")).toBeTruthy();
    expect(screen.getByText("Done")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByText("Video downloaded")).toBeNull());
  });

  it("shows only the last finished ones when many come at once", async () => {
    fakeBackend();
    renderApp(<ProgressDock />);
    await act(async () => {});
    for (const n of [1, 2, 3, 4, 5]) await send({ id: `v${n}`, title: `Video ${n}`, status: "done", progress: 100 });
    await send({ id: "last", title: "Still going", status: "running", progress: 10 });
    expect(screen.queryByText("Video 2")).toBeNull();
    for (const s of ["Video 3", "Video 5", "Still going"]) expect(screen.getByText(s)).toBeTruthy();
  });

  it("tells what was installed in the language that came with it", async () => {
    const Switch = () => {
      const { setLang } = useI18n();
      return <button onClick={() => setLang("vi")}>switch</button>;
    };
    const user = userEvent.setup();
    fakeBackend();
    renderApp(
      <>
        <ProgressDock />
        <Switch />
      </>,
    );
    await act(async () => {});
    await act(() => emit("extension-download", { phase: "done", received: 1, total: 1, label: "Pack" }));
    expect(await screen.findByText("Extension Pack is installed")).toBeTruthy();
    await user.click(screen.getByText("switch"));
    expect(screen.queryByText("Extension Pack is installed")).toBeNull();
    expect(screen.getByText(/Pack/)).toBeTruthy();
  });
});
