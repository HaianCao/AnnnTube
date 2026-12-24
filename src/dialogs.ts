import { confirm } from "@tauri-apps/plugin-dialog";
import { translateNow } from "./i18n";

/** Asks before something that cannot be undone, in a system dialog whose
 * buttons are in the app's language too. */
export const askConfirm = (text: string) =>
  confirm(text, {
    title: "AnnnTube",
    kind: "warning",
    okLabel: translateNow("dialog.ok"),
    cancelLabel: translateNow("progress.cancel"),
  });
