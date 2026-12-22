import { useEffect, useLayoutEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { moveMenuFocus } from "../a11y";

/** Space kept between the menu and the window's edges. */
const EDGE_PX = 8;

/** Where a menu of `size` asked for at `at` goes so that all of it shows. */
export function menuOffset(at: number, size: number, room: number): number {
  return Math.max(EDGE_PX, Math.min(at, room - size - EDGE_PX));
}

/** A menu at x, y of the window; its entries carry `role="menuitem"`. A click
 * elsewhere, scrolling or Escape closes it. Drawn outside the page, as a card
 * clips whatever is inside it. */
export function ContextMenu({
  x,
  y,
  onClose,
  children,
}: {
  x: number;
  y: number;
  onClose: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.style.left = `${menuOffset(x, el.offsetWidth, window.innerWidth)}px`;
    el.style.top = `${menuOffset(y, el.offsetHeight, window.innerHeight)}px`;
  }, [x, y, children]);

  // The first entry takes the focus, so the arrows go through the menu at
  // once; closing gives it back to what opened the menu.
  useEffect(() => {
    const opener = document.activeElement;
    ref.current?.querySelector<HTMLElement>("[role='menuitem']")?.focus({ preventScroll: true });
    return () => {
      if (document.activeElement === document.body && opener instanceof HTMLElement && opener.isConnected) {
        opener.focus({ preventScroll: true });
      }
    };
  }, [x, y]);

  useEffect(() => {
    // Heard before the page itself, so a click that stops there (another
    // card's menu button) closes this menu too.
    const onOutside = (e: Event) => {
      const target = e.target instanceof Element ? e.target : null;
      if (target && ref.current?.contains(target)) return;
      // The button that opened the menu closes it itself.
      if (target?.closest("[aria-haspopup='menu'][aria-expanded='true']")) return;
      closeRef.current();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") closeRef.current();
    };
    const onMove = () => closeRef.current();
    window.addEventListener("click", onOutside, true);
    window.addEventListener("contextmenu", onOutside, true);
    window.addEventListener("scroll", onMove, true);
    window.addEventListener("resize", onMove);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", onOutside, true);
      window.removeEventListener("contextmenu", onOutside, true);
      window.removeEventListener("scroll", onMove, true);
      window.removeEventListener("resize", onMove);
      window.removeEventListener("keydown", onKey);
    };
  }, []);

  return createPortal(
    <div
      ref={ref}
      className="ctx-menu"
      role="menu"
      onKeyDown={moveMenuFocus}
      // React passes these on to the card that holds the menu.
      onClick={(e) => e.stopPropagation()}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
      }}
    >
      {children}
    </div>,
    document.body,
  );
}
