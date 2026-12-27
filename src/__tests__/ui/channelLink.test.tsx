// @vitest-environment jsdom
//
// The name of the channel a video is by, on cards and in the player.
import { beforeEach, expect, it, vi } from "vitest";
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ChannelOpenerContext } from "../../components/ChannelLink";
import { OnlineCard } from "../../components/OnlineCard";
import { listsChannel } from "../../media/adapter";
import type { PluginInfo, RemoteVideoItem } from "../../types";
import { fakeBackend, renderApp } from "./harness";

const CHANNEL = "https://tube.test/@ann";
const video = (more: Partial<RemoteVideoItem> = {}): RemoteVideoItem => ({
  id: "one", plugin_id: "tube", plugin_name: "Tube", title: "One", webpage_url: "https://tube.test/one", thumbnail: null,
  duration: 300, uploader: "Ann", media_kind: "video", tags: [], score: 1, channel_url: CHANNEL, ...more,
});
const onPlay = vi.fn();
const openChannel = vi.fn();
const card = (item: RemoteVideoItem, inApp: boolean) => (
  <ChannelOpenerContext value={() => (inApp ? openChannel : null)}>
    <OnlineCard item={item} resolvingUrl="" onPlay={onPlay} menuFor={() => []} />
  </ChannelOpenerContext>
);

beforeEach(() => {
  onPlay.mockClear();
  openChannel.mockClear();
});

it("opens the channel in the app, by mouse and by keyboard, without playing the video", async () => {
  const user = userEvent.setup();
  fakeBackend();
  renderApp(card(video(), true));
  const link = screen.getByRole("link", { name: "Ann" });
  expect(link.parentElement!.textContent).toBe("Tube · Ann");
  await user.click(link);
  link.focus();
  await user.keyboard("{Enter}");
  expect(openChannel.mock.calls).toEqual([[CHANNEL, "Ann"], [CHANNEL, "Ann"]]);
  expect(onPlay).not.toHaveBeenCalled();
});

it.each([
  ["the source does not list it", video(), false],
  ["the source does not tell where it is", video({ channel_url: null }), true],
])("is plain text when %s", (_, item, listed) => {
  fakeBackend();
  renderApp(card(item, listed));
  expect(screen.queryByRole("link")).toBeNull();
  expect(screen.getByText("Ann")).toBeTruthy();
});

it("a source lists the channels its extension says it does", () => {
  const source = (more: object, collections = true) =>
    ({ id: "tube", enabled: true, capabilities: { collections }, ...more }) as unknown as PluginInfo;
  expect(listsChannel(source({}), CHANNEL)).toBe(true);
  expect(listsChannel(source({ channel_url_contains: ["/@"] }), CHANNEL)).toBe(true);
  expect(listsChannel(source({ channel_url_contains: ["/user/"] }), CHANNEL)).toBe(false);
  expect(listsChannel(source({ enabled: false }), CHANNEL)).toBe(false);
  expect(listsChannel(source({}, false), CHANNEL)).toBe(false);
  expect(listsChannel(undefined, CHANNEL)).toBe(false);
});
