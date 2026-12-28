import { useI18n } from "../i18n";
import { MORE_MINUTES, setSleepTimer, SLEEP_MINUTES, sleepLater, useSleepTimer, type SleepTimer } from "../sleepTimer";
import { CheckIcon } from "./Icons";

/** The timer in a few words, for the player's settings. */
export function SleepState() {
  const { t } = useI18n();
  const { chosen, minutesLeft } = useSleepTimer();
  if (chosen === "end") return t("sleep.end");
  return minutesLeft === null ? t("player.off") : t("sleep.minutes", { n: minutesLeft });
}

/** The choices; `endless` for a live stream, which has no end to wait for. */
export function SleepChoices({ endless, onChosen }: { endless: boolean; onChosen: () => void }) {
  const { t } = useI18n();
  const { chosen } = useSleepTimer();
  const choices: SleepTimer["chosen"][] = [null, ...SLEEP_MINUTES, ...(endless ? [] : ["end" as const])];
  return choices.map((c) => (
    <button
      key={String(c)}
      className={`psm-row${chosen === c ? " active" : ""}`}
      onClick={() => {
        setSleepTimer(c);
        onChosen();
      }}
    >
      <span>{c === null ? t("player.off") : c === "end" ? t("sleep.end") : t("sleep.minutes", { n: c })}</span>
      {chosen === c && <CheckIcon size={14} />}
    </button>
  ));
}

/** Over the video: that it is about to stop, and then why it did. */
export function SleepBanner() {
  const { t } = useI18n();
  const { soon, asleep } = useSleepTimer();
  if (asleep) return <div className="resume-banner" role="status">{t("sleep.done")}</div>;
  if (soon === null) return null;
  return (
    <div className="resume-banner">
      <span>{t("sleep.soon", { s: soon })}</span>
      <button onClick={sleepLater}>{t("sleep.more", { n: MORE_MINUTES })}</button>
      <button onClick={() => setSleepTimer(null)}>{t("player.cancel")}</button>
    </div>
  );
}
