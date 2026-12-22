import { Component, type ErrorInfo, type ReactNode } from "react";
import { useI18n } from "../i18n";

function CrashNotice({ error }: { error: Error }) {
  const { t } = useI18n();
  return (
    <div className="crash" data-tauri-drag-region role="alert">
      <h1>{t("app.crashed")}</h1>
      <p>{t("app.crashedDesc")}</p>
      <pre>{error.message}</pre>
      <button className="btn accent" onClick={() => window.location.reload()}>
        {t("app.reload")}
      </button>
    </div>
  );
}

/** Shows an error met while drawing the page, which React would otherwise
 * answer by leaving the window blank. */
export class ErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error(error, info.componentStack);
  }

  render() {
    return this.state.error ? <CrashNotice error={this.state.error} /> : this.props.children;
  }
}
