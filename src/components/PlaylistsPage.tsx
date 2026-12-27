import { useState } from "react";
import { pressable } from "../a11y";
import { useDragOrder } from "../hooks/useDragOrder";
import type { Playlists } from "../hooks/usePlaylists";
import { LATER } from "../hooks/usePlaylists";
import { useI18n } from "../i18n";
import { matcher } from "../textMatch";
import type { Playlist, VideoItem } from "../types";
import { CardTitle } from "./CardTitle";
import { ContextMenu } from "./ContextMenu";
import { BookmarkIcon, EditIcon, GripIcon, PlaylistIcon, PlusIcon, TrashIcon } from "./Icons";
import { Thumb } from "./LibraryCard";
import { NameDialog } from "./PlaylistDialogs";

/** All the lists of the user, Watch Later first. */
export function PlaylistsPage({
  playlists,
  videosOf,
  query,
  cols,
  onOpen,
  onDelete,
}: {
  playlists: Playlists;
  /** The videos of a list that are there to be played. */
  videosOf: (list: Playlist) => VideoItem[];
  /** Empty for all of them. */
  query: string;
  cols: number;
  onOpen: (id: string) => void;
  onDelete: (list: Playlist) => void;
}) {
  const { t } = useI18n();
  const [naming, setNaming] = useState<Playlist | "new" | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; of: Playlist } | null>(null);
  const fits = matcher(query);
  const shown = playlists.lists.filter((l) => fits(playlists.nameOf(l)));
  // Watch Later stays first.
  const own = shown.filter((l) => l.id !== LATER).map((l) => l.id);
  const order = useDragOrder(own, (id, before) => void playlists.moveList(id, before), true);
  const canMove = !query && own.length > 1;
  return (
    <section>
      <div className="library-toolbar">
        <h3 className="section-title">{t("nav.playlists")}</h3>
        <button className="ghost-btn" onClick={() => setNaming("new")}>
          <PlusIcon size={14} />
          <span>{t("playlist.new")}</span>
        </button>
      </div>
      {shown.length === 0 && <div className="empty">{t("lib.emptyFiltered")}</div>}
      <div
        ref={order.listRef}
        className={order.dragging ? "grid playlist-cards dragging" : "grid playlist-cards"}
        style={cols > 0 ? { gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))` } : undefined}
      >
        {shown.map((l) => {
          const videos = videosOf(l);
          const name = playlists.nameOf(l);
          const place = own.indexOf(l.id);
          return (
            <div
              key={l.id}
              data-row={place < 0 ? undefined : place}
              className={`card collection-card ${place < 0 ? "" : order.classOf(place)}`}
              onContextMenu={(e) => {
                e.preventDefault();
                if (l.id !== LATER) setMenu({ x: e.clientX, y: e.clientY, of: l });
              }}
            >
              <div className="thumb-wrap" {...pressable(() => onOpen(l.id), t("coll.openNamed", { title: name }))}>
                {videos.length > 0 ? (
                  <Thumb item={videos[0]} />
                ) : (
                  <div className="thumb-placeholder">
                    {l.id === LATER ? <BookmarkIcon size={30} /> : <PlaylistIcon size={30} />}
                  </div>
                )}
                <span className="collection-badge">
                  <PlaylistIcon size={12} />
                  <span>{t("playlist.count", { n: videos.length })}</span>
                </span>
              </div>
              <div className="card-meta">
                <CardTitle text={name} />
                {canMove && place >= 0 && (
                  <button
                    className="playlist-grip"
                    title={t("playlist.move")}
                    aria-label={t("playlist.moveNamed", { title: name })}
                    {...order.grip(l.id)}
                  >
                    <GripIcon size={16} />
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>
      {menu && (
        <ContextMenu x={menu.x} y={menu.y} onClose={() => setMenu(null)}>
          <button role="menuitem" onClick={() => { setNaming(menu.of); setMenu(null); }}>
            <EditIcon size={15} />
            <span>{t("playlist.rename")}</span>
          </button>
          <button role="menuitem" className="ctx-danger" onClick={() => { onDelete(menu.of); setMenu(null); }}>
            <TrashIcon size={15} />
            <span>{t("playlist.delete")}</span>
          </button>
        </ContextMenu>
      )}
      {naming && (
        <NameDialog
          title={t(naming === "new" ? "playlist.new" : "playlist.rename")}
          name={naming === "new" ? "" : naming.name}
          onDone={(name) => {
            if (naming !== "new") void playlists.rename(naming.id, name);
            else void playlists.create(name).then((id) => id && onOpen(id));
          }}
          onClose={() => setNaming(null)}
        />
      )}
    </section>
  );
}
