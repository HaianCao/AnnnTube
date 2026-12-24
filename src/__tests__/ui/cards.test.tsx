// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RemoteCard } from "../../components/RemoteCard";
import { CollectionCard } from "../../components/CollectionCard";
import type { RemoteVideoItem } from "../../types";
import { fakeBackend, renderApp } from "./harness";

describe("cards from the keyboard", () => {
  it("a video card is reached with Tab and plays with Enter or Space", async () => {
    const user = userEvent.setup();
    fakeBackend();
    const onPlay = vi.fn();
    renderApp(<RemoteCard title="Big Buck Bunny" subtitle="Blender" thumbnail={null} duration={634} onPlay={onPlay} />);

    await user.tab();
    const card = screen.getByRole("button", { name: "Play Big Buck Bunny" });
    expect(document.activeElement).toBe(card);
    await user.keyboard("{Enter}");
    await user.keyboard(" ");
    expect(onPlay).toHaveBeenCalledTimes(2);
  });

  it("its menu button opens the menu without playing", async () => {
    const user = userEvent.setup();
    fakeBackend();
    const onPlay = vi.fn();
    const hide = vi.fn();
    renderApp(
      <RemoteCard
        title="Big Buck Bunny"
        subtitle="Blender"
        thumbnail={null}
        duration={634}
        onPlay={onPlay}
        menu={[{ label: "Not interested", onClick: hide }]}
      />,
    );

    await user.click(screen.getByRole("button", { name: "More options" }));
    await user.click(screen.getByRole("menuitem", { name: "Not interested" }));
    expect(hide).toHaveBeenCalledTimes(1);
    expect(onPlay).not.toHaveBeenCalled();
  });

  it("offers no download of what is on air, which never ends", () => {
    fakeBackend();
    const card = (live_status: "is_live" | "was_live") => (
      <RemoteCard
        title="VOV"
        subtitle="Radio"
        thumbnail={null}
        duration={0}
        details={{ live_status }}
        canDownload
        onPlay={vi.fn()}
        onDownload={vi.fn()}
      />
    );
    const { unmount } = renderApp(card("is_live"));
    expect(screen.getByRole("button", { name: "Watch" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Download" })).toBeNull();
    unmount();
    renderApp(card("was_live"));
    expect(screen.getByRole("button", { name: "Download" })).toBeTruthy();
  });

  it("a list card opens with Enter and says what it is", async () => {
    const user = userEvent.setup();
    fakeBackend();
    const onOpen = vi.fn();
    const item = {
      id: "p1",
      plugin_id: "peertube",
      plugin_name: "PeerTube",
      title: "Open Movies",
      webpage_url: "https://video.blender.org/video-playlists/1",
      thumbnail: null,
      duration: 0,
      uploader: "Blender",
      media_kind: "collection",
      tags: [],
      score: 0,
      collection_kind: "playlist",
      item_count: 18,
    } as unknown as RemoteVideoItem;
    renderApp(<CollectionCard item={item} onOpen={onOpen} />);

    expect(screen.getByText(/Playlist · 18 items/)).toBeTruthy();
    await user.tab();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Open Open Movies" }));
    await user.keyboard("{Enter}");
    expect(onOpen).toHaveBeenCalledTimes(1);
  });
});
