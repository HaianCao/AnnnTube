import { confirm } from "@tauri-apps/plugin-dialog";
import { translate } from "./i18n";

/** Asks before something that cannot be undone, in a system dialog whose
 * buttons are in the app's language too. */
export const askConfirm = (text: string) =>
  confirm(text, {
    title: "AnnnTube",
    kind: "warning",
    okLabel: translate("dialog.ok"),
    cancelLabel: translate("progress.cancel"),
  });
