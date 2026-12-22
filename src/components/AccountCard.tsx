import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import {
  cancelSignIn,
  getAccount,
  getSetting,
  openExternalUrl,
  signIn,
  signOut,
  type AccountState,
  type AccountUpdate,
} from "../api";
import { useCapabilities } from "../capabilities";
import { useI18n } from "../i18n";
import { setPref } from "../prefs";
import { BrowserCookies } from "./BrowserCookies";
import { CheckIcon, GlobeIcon, RefreshIcon } from "./Icons";

interface Props {
  id: string;
  name: string;
  loginUrl: string;
  /** The extension names the cookie that tells the app the user is signed in. */
  inApp: boolean;
  justInstalled: boolean;
}

/**
 * Signing in to a source: in a window of the app where the source and the
 * device support it, with the button showing how it goes; otherwise in the
 * user's own browser, whose cookies are then read.
 */
export function AccountCard({ id, name, loginUrl, inApp, justInstalled }: Props) {
  const { t } = useI18n();
  const caps = useCapabilities();
  const ownWindow = inApp && caps.sign_in_window;
  const [state, setState] = useState<AccountState>("signed_out");
  const [leaving, setLeaving] = useState(false);
  const [error, setError] = useState("");
  const [browser, setBrowser] = useState("default");

  useEffect(() => {
    let alive = true;
    // An update that came while asking is newer than the answer.
    let told = false;
    setState("signed_out");
    setError("");
    setBrowser("default");
    const updates = listen<AccountUpdate>("account://update", (ev) => {
      if (!alive || ev.payload.id !== id) return;
      told = true;
      setState(ev.payload.state);
      setError(ev.payload.error ?? "");
    });
    void updates
      .then(() => getAccount(id))
      .then((s) => {
        if (alive && !told) setState(s);
      })
      .catch(() => undefined);
    void getSetting(`plugin.${id}.cookies_browser`)
      .then((v) => {
        if (alive) setBrowser(v || "default");
      })
      .catch(() => undefined);
    return () => {
      alive = false;
      void updates.then((stop) => stop()).catch(() => undefined);
    };
  }, [id]);

  const say = (e: unknown) => setError(String(e));

  async function leave() {
    setLeaving(true);
    setError("");
    try {
      await signOut(id);
    } catch (e) {
      say(e);
    } finally {
      setLeaving(false);
    }
  }

  const busy = state === "waiting" || state === "checking";
  const picker = caps.browser_cookies && (
    <BrowserCookies
      value={browser}
      withDefault
      onChange={(v) => {
        setBrowser(v);
        setPref(`plugin.${id}.cookies_browser`, v);
      }}
    />
  );

  return (
    <div className="ext-auth-card">
      <div>
        <div className="setting-label">{t("ext.accountTitle")}</div>
        <div className="setting-desc">
          {ownWindow
            ? t(state === "signed_in" ? "account.hintSignedIn" : "account.hint", { name })
            : t(justInstalled ? "ext.justInstalledAuth" : "ext.accountHint")}
        </div>
      </div>
      <div className="ext-auth-controls">
        {!ownWindow ? (
          <button className="btn accent" onClick={() => void openExternalUrl(loginUrl).catch(say)}>
            <GlobeIcon size={14} />
            <span>{t("ext.openLoginPage")}</span>
          </button>
        ) : (
          <>
            <button
              className={state === "signed_in" ? "btn signed-in" : "btn accent"}
              disabled={state === "checking" || state === "signed_in"}
              aria-busy={busy}
              onClick={() => {
                setError("");
                // While waiting this brings the sign-in window back up.
                void signIn(id, t("account.window", { name })).catch(say);
              }}
            >
              {busy ? (
                <RefreshIcon size={14} className="spin" />
              ) : state === "signed_in" ? (
                <CheckIcon size={14} />
              ) : (
                <GlobeIcon size={14} />
              )}
              <span role="status">
                {t(
                  state === "waiting"
                    ? "account.waiting"
                    : state === "checking"
                      ? "account.checking"
                      : state === "signed_in"
                        ? "account.signedIn"
                        : "ext.openLoginPage",
                )}
              </span>
            </button>
            {state === "waiting" && (
              <button className="btn" onClick={() => void cancelSignIn(id).catch(say)}>
                {t("account.cancel")}
              </button>
            )}
            {state === "signed_in" && (
              <button className="btn" disabled={leaving} onClick={() => void leave()}>
                {leaving && <RefreshIcon size={14} className="spin" />}
                <span>{t(leaving ? "account.signingOut" : "account.signOut")}</span>
              </button>
            )}
          </>
        )}
        {!ownWindow && picker}
      </div>
      {error && <div className="setting-desc account-error" role="alert">{error}</div>}
      {ownWindow && state === "signed_out" && picker && (
        <details className="account-other">
          <summary>{t("account.useBrowser")}</summary>
          {picker}
        </details>
      )}
    </div>
  );
}
