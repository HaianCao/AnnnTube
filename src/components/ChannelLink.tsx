import { createContext, useContext, type SyntheticEvent } from "react";
import { useI18n } from "../i18n";

/** Opens a channel as a page of the app. */
export type OpenChannel = (url: string, name: string) => void;

/** How to open the channel at `url` of a source; null when the app cannot list it. */
export const ChannelOpenerContext = createContext<(sourceId: string, url: string) => OpenChannel | null>(() => null);

/** Who a video is by: a link to their channel, when its source lists it, or only the name. */
export function ChannelLink({
  sourceId,
  name,
  url,
  className = "",
}: {
  sourceId: string;
  name: string;
  url: string | null | undefined;
  className?: string;
}) {
  const { t } = useI18n();
  const openerOf = useContext(ChannelOpenerContext);
  const openChannel = url ? openerOf(sourceId, url) : null;
  if (!url || !openChannel) return <span className={className}>{name}</span>;
  const open = (e: SyntheticEvent) => {
    // Not what it is on: a card, or the Short playing.
    e.stopPropagation();
    e.preventDefault();
    openChannel(url, name);
  };
  // Not a <button>: a long name must be cut short like the text around it.
  return (
    <span
      role="link"
      tabIndex={0}
      className={`channel-link ${className}`.trim()}
      title={t("player.openChannel")}
      onClick={open}
      onKeyDown={(e) => {
        if (e.key === "Enter") open(e);
      }}
    >
      {name}
    </span>
  );
}

/** "Source · channel", as under a card's title; the source once when both have its name. */
export function SourceLine({
  source,
  sourceId,
  by,
  url,
}: {
  source: string;
  sourceId: string;
  by: string | null | undefined;
  url?: string | null;
}) {
  if (!by) return <>{source}</>;
  return (
    <>
      {by !== source && `${source} · `}
      <ChannelLink sourceId={sourceId} name={by} url={url} />
    </>
  );
}
