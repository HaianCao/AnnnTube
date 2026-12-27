import type { ReactNode } from "react";
import type { RemoteVideoItem } from "../types";
import { SourceLine } from "./ChannelLink";
import { RemoteCard, type CardMenuItem } from "./RemoteCard";

/** The card of a video a source listed. */
export function OnlineCard({
  item,
  subtitle = (
    <SourceLine source={item.plugin_name} sourceId={item.plugin_id} by={item.uploader} url={item.channel_url} />
  ),
  isShort = item.media_kind === "short",
  isNew,
  resolvingUrl,
  onPlay,
  menuFor,
}: {
  item: RemoteVideoItem;
  /** The source and the channel, unless told otherwise. */
  subtitle?: ReactNode;
  isShort?: boolean;
  isNew?: boolean;
  /** The video being looked up, if any. */
  resolvingUrl: string;
  onPlay: () => void;
  menuFor: (r: RemoteVideoItem) => CardMenuItem[];
}) {
  return (
    <RemoteCard
      title={item.title}
      subtitle={subtitle}
      thumbnail={item.thumbnail}
      duration={item.duration}
      details={item}
      isShort={isShort}
      isNew={isNew}
      resolving={resolvingUrl === item.webpage_url}
      onPlay={onPlay}
      menu={menuFor(item)}
    />
  );
}
