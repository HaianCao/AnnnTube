import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { acceptPairing, joinPairing, readPairingCode, showPairingCode, stopPairing, type BackupInfo, type PairEvent } from "../api";
import { useI18n } from "../i18n";
import { drawCode, lightness } from "../pairPicture";
import { Dialog } from "./Dialog";
import { RestoreDialog } from "./RestoreDialog";

type Received = { name: string; info: BackupInfo };

function KeysChoice({ on, onChange }: { on: boolean; onChange: (on: boolean) => void }) {
  const { t } = useI18n();
  return (
    <label className="playlist-choice">
      <input type="checkbox" checked={on} onChange={(e) => onChange(e.target.checked)} />
      <span>{t("pair.keys")}</span>
    </label>
  );
}

/** What came from the other computer, to be added. `asked`: this one asked to
 * be let in; the one that agreed keeps its settings and need not agree again. */
function ReceivedDialog({ from, asked, onClose }: { from: Received; asked: boolean; onClose: () => void }) {
  const { t } = useI18n();
  return (
    <RestoreDialog
      path={null}
      info={from.info}
      title={t("pair.from", { name: from.name })}
      usePrefs={asked}
      atOnce={!asked}
      onClose={onClose}
    />
  );
}

type Showing =
  | { type: "starting" | "exchanging" }
  | { type: "code"; minutes: number }
  | Extract<PairEvent, { type: "ask" | "received" | "failed" }>;

/** Shows the code that lets another computer in, and asks when one comes. */
export function ShowCodeDialog({ onClose }: { onClose: () => void }) {
  const { t } = useI18n();
  const [now, setNow] = useState<Showing>({ type: "starting" });
  const [keys, setKeys] = useState(true);
  const [copied, setCopied] = useState<"" | "copied" | "copyFailed">("");
  const [round, setRound] = useState(0);
  const canvas = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    let gone = false;
    setNow({ type: "starting" });
    setCopied("");
    void showPairingCode((e) => {
      if (!gone && e.type !== "waiting") setNow(e);
    })
      .then(({ side, squares, minutes }) => {
        if (gone) return;
        if (canvas.current) drawCode(canvas.current, side, squares);
        setNow({ type: "code", minutes });
      })
      .catch((e: unknown) => {
        if (!gone) setNow({ type: "failed", error: String(e) });
      });
    return () => {
      gone = true;
      void stopPairing();
    };
  }, [round]);

  if (now.type === "received") return <ReceivedDialog from={now} asked={false} onClose={onClose} />;
  const copy = async () => {
    try {
      const picture = new Promise<Blob>((done, fail) =>
        canvas.current?.toBlob((b) => (b ? done(b) : fail(new Error("no picture"))), "image/png"),
      );
      await navigator.clipboard.write([new ClipboardItem({ "image/png": picture })]);
      setCopied("copied");
    } catch {
      setCopied("copyFailed");
    }
  };
  const showsCode = now.type === "code" || now.type === "starting";
  return (
    <Dialog title={t("pair.title")} onClose={onClose}>
      <div className="modal-body">
        <canvas ref={canvas} className="pair-code" role="img" aria-label="QR" hidden={now.type !== "code"} />
        {now.type === "code" && (
          <div className="setting-desc">
            {t("pair.showHelp", { n: now.minutes })} {t("pair.firewall")}
          </div>
        )}
        {copied === "copyFailed" && showsCode && <div className="setting-desc ctx-danger" role="alert">{t("pair.copyFailed")}</div>}
        {now.type === "ask" && (
          <>
            <div role="alert">{t("pair.ask", { name: now.name })}</div>
            <div className="setting-desc">{t("pair.check")}</div>
            <div className="pair-digits">{now.digits}</div>
            <KeysChoice on={keys} onChange={setKeys} />
          </>
        )}
        {now.type === "exchanging" && <div role="status">{t("pair.exchanging")}</div>}
        {now.type === "failed" && <div className="ctx-danger" role="alert">{now.error}</div>}
      </div>
      <div className="modal-foot">
        <button className="ghost-btn" onClick={onClose}>{now.type === "ask" ? t("pair.decline") : t("progress.cancel")}</button>
        {now.type === "code" && (
          <button className="primary-btn" onClick={() => void copy()}>{copied === "copied" ? t("pair.copied") : t("pair.copy")}</button>
        )}
        {now.type === "ask" && (
          <button className="primary-btn" onClick={() => void acceptPairing(keys)}>{t("pair.agree")}</button>
        )}
        {now.type === "failed" && (
          <button className="primary-btn" onClick={() => setRound((r) => r + 1)}>{t("pair.again")}</button>
        )}
      </div>
    </Dialog>
  );
}

type Reading = { type: "picture"; error?: string } | { type: "connecting" } | Extract<PairEvent, { type: "waiting" | "exchanging" | "received" }>;

/** Runs `onPicture` with an image that is pasted anywhere. */
function usePastedPicture(onPicture: RefObject<(picture: Blob) => void>) {
  useEffect(() => {
    const paste = (e: ClipboardEvent) => {
      const file = [...(e.clipboardData?.files ?? [])].find((f) => f.type.startsWith("image/"));
      if (!file) return;
      e.preventDefault();
      onPicture.current(file);
    };
    window.addEventListener("paste", paste);
    return () => window.removeEventListener("paste", paste);
  }, [onPicture]);
}

/** Takes the picture of another computer's code and connects to it. */
export function ReadCodeDialog({ onClose }: { onClose: () => void }) {
  const { t } = useI18n();
  const [now, setNow] = useState<Reading>({ type: "picture" });
  const [keys, setKeys] = useState(true);
  const file = useRef<HTMLInputElement>(null);
  const gone = useRef(false);

  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
      void stopPairing();
    };
  }, []);

  const read = useCallback(async (picture: Blob) => {
    setNow({ type: "connecting" });
    try {
      const points = await lightness(picture);
      if (!points) throw t("err.pair.noCode");
      const code = await readPairingCode(points);
      if (gone.current) return;
      await joinPairing(code, keys, (e) => {
        if (gone.current || e.type === "ask") return;
        setNow(e.type === "failed" ? { type: "picture", error: e.error } : e);
      });
    } catch (e) {
      setNow({ type: "picture", error: String(e) });
    }
  }, [keys, t]);
  const onPicture = useRef<(picture: Blob) => void>(() => undefined);
  onPicture.current = (picture) => {
    if (now.type === "picture") void read(picture);
  };
  usePastedPicture(onPicture);

  if (now.type === "received") return <ReceivedDialog from={now} asked onClose={onClose} />;
  return (
    <Dialog title={t("pair.read")} onClose={onClose}>
      <div className="modal-body">
        {now.type === "picture" && (
          <>
            <div className="pair-drop">{t("pair.paste")}</div>
            {now.error && <div className="ctx-danger" role="alert">{now.error}</div>}
            <KeysChoice on={keys} onChange={setKeys} />
            <input
              ref={file}
              type="file"
              accept="image/*"
              hidden
              aria-label={t("pair.choose")}
              onChange={(e) => {
                const chosen = e.target.files?.[0];
                e.target.value = "";
                if (chosen) onPicture.current(chosen);
              }}
            />
          </>
        )}
        {now.type === "connecting" && <div role="status">{t("pair.connecting")}</div>}
        {now.type === "waiting" && (
          <>
            <div role="status">{t("pair.waiting")}</div>
            <div className="pair-digits">{now.digits}</div>
          </>
        )}
        {now.type === "exchanging" && <div role="status">{t("pair.exchanging")}</div>}
      </div>
      <div className="modal-foot">
        <button className="ghost-btn" onClick={onClose}>{t("progress.cancel")}</button>
        {now.type === "picture" && (
          <button className="primary-btn" onClick={() => file.current?.click()}>{t("pair.choose")}</button>
        )}
      </div>
    </Dialog>
  );
}
