// @vitest-environment jsdom
//
// Adding videos: one already copied must not be copied a second time.
import { expect, it, vi } from "vitest";
import { fireEvent, waitFor } from "@testing-library/react";
import { ImportModal } from "../../components/ImportModal";
import { fakeBackend, renderApp } from "./harness";

it("ends the import when only the title could not be saved, and says so", async () => {
  const backend = fakeBackend({
    import_videos: () => ({ imported: ["D:\\v\\a.mp4"], skipped: [], failed: [] }),
    upsert_media_meta: () => Promise.reject("database is locked"),
  });
  const done = vi.fn();
  renderApp(<ImportModal defaultRoot={"D:\\v"} initialPaths={["E:\\a.mp4"]} onClose={vi.fn()} onCompleted={done} />);
  fireEvent.change(document.querySelector("#import-title")!, { target: { value: "My title" } });
  fireEvent.click(document.querySelector(".modal-foot .accent")!);
  await waitFor(() => expect(done).toHaveBeenCalledTimes(1));
  const [msg, imported, withFailures] = done.mock.calls[0];
  expect(msg).toContain("database is locked");
  expect(imported).toEqual(["D:\\v\\a.mp4"]);
  expect(withFailures).toBe(true);
  expect(backend.of("import_videos")).toHaveLength(1);
});
