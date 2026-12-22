import type { ReactNode } from "react";
import { pressable } from "../a11y";
import { useI18n, type I18nKey } from "../i18n";
import type { CollectionKind, RemoteVideoItem } from "../types";
import { cardThumbnail, sourceLine } from "../mediaFormat";
import { CardTitle } from "./CardTitle";
import { GridIcon } from "./Icons";

const KIND_LABEL: Record<CollectionKind, I18nKey> = {
  channel: "coll.channel",
  playlist: "coll.playlist",
  series: "coll.series",
};

export function collectionKindLabel(kind: CollectionKind | undefined): I18nKey {
  return KIND_LABEL[kind ?? "playlist"] ?? "coll.playlist";
}

/** A channel, playlist or series in a list of results; opens as its own page. */
export function CollectionCard({ item, onOpen }: { item: RemoteVideoItem; onOpen: () => void }) {
  const { t } = useI18n();
  const kind = item.collection_kind ?? "playlist";
  const label = t(collectionKindLabel(kind));
  return (
    <div className={`card collection-card kind-${kind}`}>
      <div className="thumb-wrap" {...pressable(onOpen, t("coll.openNamed", { title: item.title }))}>
        {item.thumbnail ? (
          <img className="thumb-img" src={cardThumbnail(item.thumbnail, false) ?? undefined} alt="" loading="lazy" referrerPolicy="no-referrer" />
        ) : (
          <div className="thumb-placeholder">
            <GridIcon size={30} />
          </div>
        )}
        <span className="collection-badge">
          <GridIcon size={12} />
          <span>
            {label}
            {item.item_count ? ` · ${t("coll.count", { n: item.item_count })}` : ""}
          </span>
        </span>
      </div>
      <div className="card-meta">
        <CardTitle text={item.title} />
        <div className="card-sub">{sourceLine(item.plugin_name, item.uploader)}</div>
        <div className="remote-card-actions">
          <button className="btn accent" onClick={onOpen}>
            <GridIcon size={12} />
            <span>{t("coll.open")}</span>
          </button>
        </div>
      </div>
    </div>
  );
}

/** One row of collections that scrolls sideways; keeps its height while loading. */
export function CollectionShelf({
  title,
  items,
  loading,
  action,
  onOpen,
}: {
  title: string;
  items: RemoteVideoItem[];
  loading: boolean;
  action?: ReactNode;
  onOpen: (item: RemoteVideoItem) => void;
}) {
  if (!loading && items.length === 0) return null;
  return (
    <section className="collection-shelf">
      <div className="library-toolbar">
        <h3 className="section-title">{title}</h3>
        {action}
      </div>
      <div className="collection-shelf-row">
        {loading && items.length === 0
          ? Array.from({ length: 4 }, (_, i) => (
              <div key={i} className="card collection-card skeleton" aria-hidden="true">
                <div className="thumb-wrap skeleton-block" />
                <div className="card-meta">
                  <div className="skeleton-line skeleton-block" />
                  <div className="skeleton-line short skeleton-block" />
                  <div className="skeleton-button skeleton-block" />
                </div>
              </div>
            ))
          : items.map((it) => <CollectionCard key={it.webpage_url} item={it} onOpen={() => onOpen(it)} />)}
      </div>
    </section>
  );
}
