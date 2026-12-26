import { useState } from "react";
import { useI18n } from "../i18n";
import type { Follows } from "../hooks/useFollows";
import { sourceLabel } from "../media/adapter";
import { matcher } from "../textMatch";
import type { Follow, RemoteVideoItem } from "../types";
import { collectionKindLabel } from "./CollectionCard";
import { ContextMenu } from "./ContextMenu";
import { BellIcon, GridIcon, RefreshIcon, TrashIcon } from "./Icons";
import { OnlineCard } from "./OnlineCard";
import type { CardMenuItem } from "./RemoteCard";
import { VirtualGrid } from "./VirtualGrid";

/** The channels, playlists and series the user follows, and their videos, the
 * newest first. */
export function FollowingPage({
  follows,
  source,
  query,
  cols,
  resolvingUrl,
  onOpen,
  onPlay,
  menuFor,
}: {
  follows: Follows;
  /** Only this source, or "all". */
  source: string;
  /** Empty for all of them. */
  query: string;
  cols: number;
  resolvingUrl: string;
  onOpen: (f: Follow) => void;
  onPlay: (r: RemoteVideoItem) => void;
  menuFor: (r: RemoteVideoItem) => CardMenuItem[];
}) {
  const { t } = useI18n();
  const [menu, setMenu] = useState<{ x: number; y: number; of: Follow } | null>(null);
  const { feed, fresh, progress } = follows;
  const from = (id: string) => source === "all" || source === id;
  const fits = matcher(query);
  const items = feed.items.filter((i) => from(i.plugin_id) && fits(`${i.title} ${i.uploader ?? ""}`));
  const list = feed.follows.filter((f) => from(f.source_id));

  if (feed.follows.length === 0) {
    return (
      <div className="empty">
        <BellIcon size={30} />
        <p>{t("follow.empty")}</p>
      </div>
    );
  }
  return (
    <section className="following-page">
      <div className="library-toolbar">
        <h3 className="section-title">{t("nav.following")}</h3>
        <button className="ghost-btn" disabled={!!progress} onClick={follows.refresh}>
          <RefreshIcon size={14} className={progress ? "spin" : ""} />
          <span>{progress ? `${progress.done}/${progress.total}` : t("follow.refresh")}</span>
        </button>
      </div>
      <div className="follow-row">
        {list.map((f) => {
          const note = !f.available ? t("follow.off") : f.failed ? t("follow.failed") : "";
          const showMenu = (x: number, y: number) => setMenu({ x, y, of: f });
          return (
            <button
              key={f.url}
              className={`follow-chip${f.available ? "" : " off"}`}
              title={[f.title, `${t(collectionKindLabel(f.kind))} · ${sourceLabel(f.source_id)}`, note]
                .filter(Boolean)
                .join("\n")}
              onClick={(e) => (f.available ? onOpen(f) : showMenu(e.clientX, e.clientY))}
              onContextMenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                showMenu(e.clientX, e.clientY);
              }}
            >
              {f.thumbnail ? (
                <img src={f.thumbnail} alt="" loading="lazy" referrerPolicy="no-referrer" />
              ) : (
                <span className="follow-letter" aria-hidden="true">
                  {[...f.title.trim()][0]?.toUpperCase() ?? <GridIcon size={16} />}
                </span>
              )}
              <span className="follow-name">{f.title || f.url}</span>
              {note && <span className="follow-note">{note}</span>}
            </button>
          );
        })}
      </div>
      {items.length === 0 ? (
        <div className="empty">{progress ? t("follow.looking") : t(query ? "lib.emptyFiltered" : "follow.noVideos")}</div>
      ) : (
        <VirtualGrid
          className="grid"
          cols={cols}
          items={items}
          render={(r) => (
            <OnlineCard
              key={r.webpage_url}
              item={r}
              isNew={fresh.has(r.webpage_url)}
              resolvingUrl={resolvingUrl}
              onPlay={() => onPlay(r)}
              menuFor={menuFor}
            />
          )}
        />
      )}
      {menu && (
        <ContextMenu x={menu.x} y={menu.y} onClose={() => setMenu(null)}>
          <button
            role="menuitem"
            onClick={() => {
              const f = menu.of;
              setMenu(null);
              follows.toggle(f.url, f.kind, f.title);
            }}
          >
            <TrashIcon size={15} />
            <span>{t("follow.unfollow")}</span>
          </button>
        </ContextMenu>
      )}
    </section>
  );
}
