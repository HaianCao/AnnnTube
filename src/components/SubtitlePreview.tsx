import { useI18n } from "../i18n";
import { subtitleCss, type SubtitleStyle } from "../subtitleStyle";

/** A line of subtitles in a style, over a scene as in a video. */
export function SubtitlePreview({ style, large }: { style: SubtitleStyle; large?: boolean }) {
  const { t } = useI18n();
  return (
    <div className={`sub-preview${large ? " large" : ""}`} aria-hidden="true">
      <span style={subtitleCss(style)}>{t("subs.sample")}</span>
    </div>
  );
}
