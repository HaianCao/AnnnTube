import type { KeyboardEvent } from "react";

/** Props that make an element that is clicked (a card, a thumbnail) work as
 * a button too: reached with Tab, pressed with Enter or Space, and named for
 * screen readers. For elements that cannot be a real <button> because they
 * hold other buttons or block content. */
export function pressable(onPress: () => void, label?: string) {
  return {
    role: "button" as const,
    tabIndex: 0,
    "aria-label": label,
    onClick: onPress,
    onKeyDown: (e: KeyboardEvent<HTMLElement>) => {
      // Only for the element itself, not a button inside it.
      if (e.target !== e.currentTarget) return;
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        onPress();
      }
    },
  };
}
