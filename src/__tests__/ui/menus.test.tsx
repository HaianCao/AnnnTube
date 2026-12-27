// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { VideoContextMenu } from "../../components/VideoContextMenu";
import type { VideoItem } from "../../types";
import { fakeBackend, renderApp } from "./harness";

const video: VideoItem = {
  path: "C:\\Videos\\Clip.mp4",
  name: "Clip",
  ext: "mp4",
  size: 1000,
  duration: 90,
  modified: 0,
  thumbnail: null,
  progress: 0,
  watched: false,
};

function openMenu() {
  return renderApp(
    <VideoContextMenu
      menu={{ x: 10, y: 10, item: video }}
      onClose={vi.fn()}
      onError={vi.fn()}
      onChanged={vi.fn()}
      onDownload={vi.fn()}
      onEdit={vi.fn()}
      onDelete={vi.fn()}
      canReveal
      canTrash
      isLater={false}
      onLater={vi.fn()}
      onSaveTo={vi.fn()}
    />,
  );
}

describe("a video's menu from the keyboard", () => {
  it("opens on its first entry", () => {
    fakeBackend();
    openMenu();
    expect(document.activeElement).toBe(screen.getAllByRole("menuitem")[0]);
  });

  it("goes through its entries with the arrows, round, and to its ends", async () => {
    const user = userEvent.setup();
    fakeBackend();
    openMenu();
    const items = screen.getAllByRole("menuitem");
    expect(items).toHaveLength(6);
    await user.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(items[1]);
    await user.keyboard("{ArrowUp}{ArrowUp}");
    expect(document.activeElement).toBe(items[5]);
    await user.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(items[0]);
    await user.keyboard("{End}");
    expect(document.activeElement).toBe(items[5]);
    await user.keyboard("{Home}");
    expect(document.activeElement).toBe(items[0]);
  });
});
