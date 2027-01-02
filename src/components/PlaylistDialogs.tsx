import { useState, type FormEvent } from "react";
import type { SavedVideo } from "../api";
import type { Playlists } from "../hooks/usePlaylists";
import { useI18n } from "../i18n";
import type { Playlist } from "../types";
import { Dialog } from "./Dialog";
import { PlusIcon } from "./Icons";

const NAME_LENGTH = 100;

/** Which lists a video is in, each checked or not at once, and a new one for it. */
export function SaveDialog({
  video,
  playlists,
  countOf,
  onClose,
}: {
  video: SavedVideo;
  playlists: Playlists;
  /** How many videos of a list are there to be played. */
  countOf: (list: Playlist) => number;
  onClose: () => void;
}) {
  const { t } = useI18n();
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const run = async (work: Promise<unknown>) => {
    setBusy(true);
    await work;
    setBusy(false);
  };
  const create = (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim() || busy) return;
    void run(playlists.create(name, video).then((id) => id && setName("")));
  };
  return (
    <Dialog title={t("playlist.saveTo")} onClose={onClose}>
      <div className="modal-body">
        <div className="playlist-video" title={video.title}>{video.title}</div>
        <div className="playlist-choices">
          {playlists.lists.map((l) => (
            <label key={l.id} className="playlist-choice">
              <input
                type="checkbox"
                checked={playlists.has(video.uri, l.id)}
                // Kept focusable: a disabled box would lose the keyboard's place.
                aria-disabled={busy}
                onChange={() => !busy && void run(playlists.toggle(l.id, video))}
              />
              <span className="playlist-choice-name">{playlists.nameOf(l)}</span>
              <span className="muted">{countOf(l)}</span>
            </label>
          ))}
        </div>
        <form className="field-row" onSubmit={create}>
          <input
            className="field-input"
            value={name}
            maxLength={NAME_LENGTH}
            placeholder={t("playlist.newName")}
            aria-label={t("playlist.newName")}
            onChange={(e) => setName(e.target.value)}
          />
          <button className="btn accent" disabled={!name.trim() || busy}>
            <PlusIcon size={14} />
            <span>{t("playlist.create")}</span>
          </button>
        </form>
      </div>
    </Dialog>
  );
}

/** Asks for the name of a list, a new one or one that has a name. */
export function NameDialog({
  title,
  name: old = "",
  onDone,
  onClose,
}: {
  title: string;
  name?: string;
  onDone: (name: string) => void;
  onClose: () => void;
}) {
  const { t } = useI18n();
  const [name, setName] = useState(old);
  const done = (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;
    onClose();
    if (name.trim() !== old) onDone(name.trim());
  };
  return (
    <Dialog title={title} onClose={onClose}>
      <form onSubmit={done}>
        <div className="modal-body">
          <input
            className="field-input"
            value={name}
            maxLength={NAME_LENGTH}
            placeholder={t("playlist.newName")}
            aria-label={t("playlist.newName")}
            onFocus={(e) => e.target.select()}
            onChange={(e) => setName(e.target.value)}
          />
        </div>
        <div className="modal-foot">
          <button type="button" className="btn" onClick={onClose}>{t("progress.cancel")}</button>
          <button className="btn accent" disabled={!name.trim()}>{t(old ? "import.save" : "playlist.create")}</button>
        </div>
      </form>
    </Dialog>
  );
}
