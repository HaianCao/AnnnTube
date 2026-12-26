// @vitest-environment jsdom
import { expect, it, vi } from "vitest";
import { waitFor } from "@testing-library/react";
import { emit } from "@tauri-apps/api/event";
import QueuePanel from "../../components/QueuePanel";
import { I18nProvider } from "../../i18n";
import { fakeBackend, renderApp } from "./harness";

it("goes on listening when the app renders again, and tells its latest caller", async () => {
  const backend = fakeBackend({ list_jobs: () => [] });
  const [first, latest] = [vi.fn(), vi.fn()];
  const queue = (onChanged: () => void) => (
    <I18nProvider>
      <QueuePanel videos={[]} onChanged={onChanged} onError={vi.fn()} />
    </I18nProvider>
  );
  const { rerender } = renderApp(null);
  rerender(queue(first));
  await waitFor(() => expect(backend.of("list_jobs")).toHaveLength(1));
  rerender(queue(latest));
  await emit("job://update", { status: "done" });
  await waitFor(() => expect(latest).toHaveBeenCalledOnce());
  expect(first).not.toHaveBeenCalled();
  // Once at first and once for the event, none for the render.
  expect(backend.of("list_jobs")).toHaveLength(2);
});
