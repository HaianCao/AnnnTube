import { useEffect, useRef, type ReactNode } from "react";
import { useEscape } from "../a11y";
import { useI18n } from "../i18n";
import { CloseIcon } from "./Icons";

/** A small dialog over the page; Escape, × and a click beside it close it. */
export function Dialog({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  const { t } = useI18n();
  const ref = useRef<HTMLDivElement>(null);
  useEscape(onClose);
  // Closing gives the focus back to what opened it.
  useEffect(() => {
    const opener = document.activeElement;
    ref.current?.querySelector<HTMLElement>("input")?.focus();
    return () => {
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus({ preventScroll: true });
    };
  }, []);
  return (
    <div className="modal-backdrop" onClick={(e) => e.target === e.currentTarget && onClose()}>
      <div className="modal-card small-dialog" role="dialog" aria-modal="true" aria-label={title} ref={ref}>
        <div className="modal-head">
          <h3>{title}</h3>
          <button className="ghost-btn icon-only" onClick={onClose} title={t("app.close")} aria-label={t("app.close")}>
            <CloseIcon size={14} />
          </button>
        </div>
        {children}
      </div>
    </div>
  );
}
