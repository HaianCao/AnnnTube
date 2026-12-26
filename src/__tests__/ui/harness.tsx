// What the UI tests share: a fake Tauri backend and the app's providers.
//
// Components run in jsdom as they do in the app, but every `invoke` goes to
// the handlers a test gives instead of the Rust core, so nothing touches the
// real data folder, network or files. Each test file opts in to jsdom with
// `// @vitest-environment jsdom` at its top.

import type { ReactNode } from "react";
import { cleanup, configure, render } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach } from "vitest";
import { I18nProvider, LANG_KEY } from "../../i18n";

// A busy computer may take longer than the usual second to show something.
configure({ asyncUtilTimeout: 5000 });

// jsdom lays nothing out, so it has no ResizeObserver; sizes never change.
if (typeof globalThis.ResizeObserver === "undefined") {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
}
// Nor an IntersectionObserver; nothing ever comes into view.
if (typeof globalThis.IntersectionObserver === "undefined") {
  globalThis.IntersectionObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof IntersectionObserver;
}

// Nor does it scroll.
if (typeof Element.prototype.scrollTo !== "function") {
  Element.prototype.scrollTo = () => undefined;
}

type Handler = (args: Record<string, unknown>) => unknown;

/** The commands the component sent, in order, with their arguments. */
export interface Backend {
  calls: { cmd: string; args: Record<string, unknown> }[];
  /** The calls of one command. */
  of(cmd: string): Record<string, unknown>[];
}

/** Answers the commands in `handlers` (a missing one fails the call, as an
 * unknown command would) and lets the test send events (`emit`). */
export function fakeBackend(handlers: Record<string, Handler> = {}): Backend {
  const calls: Backend["calls"] = [];
  mockIPC(
    (cmd, payload) => {
      const args = (payload ?? {}) as Record<string, unknown>;
      calls.push({ cmd, args });
      const h = handlers[cmd];
      if (!h) throw new Error(`The fake backend has no command ${cmd}`);
      return h(args);
    },
    { shouldMockEvents: true },
  );
  return { calls, of: (cmd) => calls.filter((c) => c.cmd === cmd).map((c) => c.args) };
}

/** Renders `ui` the way the app does, in English. */
export function renderApp(ui: ReactNode) {
  localStorage.setItem(LANG_KEY, "en");
  return render(<I18nProvider>{ui}</I18nProvider>);
}

afterEach(async () => {
  cleanup();
  // Components stop listening to events when unmounted, a tick later: let
  // them before the fake backend goes.
  await new Promise((resolve) => setTimeout(resolve, 0));
  clearMocks();
  localStorage.clear();
});
