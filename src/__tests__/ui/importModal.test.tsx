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

it("gives several videos the subtitles named after them, and says which are left", async () => {
  const backend = fakeBackend({
    import_videos: () => ({ imported: ["D:\\v\\Ep 1.mp4", "D:\\v\\Ep 2 (1).mp4", "D:\\v\\Ep 3.mp4"], skipped: [], failed: [] }),
    import_subtitle: ({ subPath, videoPath }) => `${videoPath}<${subPath}`,
    upsert_media_meta: () => null,
  });
  const done = vi.fn();
  const files = ["Ep 1.mp4", "Ep 1.en.srt", "ep 1.SRT", "Ep 2.mp4", "Ep 2.vi.vtt", "Ep 3.mp4", "Notes.srt"];
  renderApp(
    <ImportModal defaultRoot={"D:\\v"} initialPaths={files.map((f) => `E:\\${f}`)} onClose={vi.fn()} onCompleted={done} />,
  );
  fireEvent.click(document.querySelector(".modal-foot .accent")!);
  await waitFor(() => expect(done).toHaveBeenCalledTimes(1));
  expect(backend.of("import_subtitle")).toEqual([
    { subPath: "E:\\ep 1.SRT", videoPath: "D:\\v\\Ep 1.mp4" },
    { subPath: "E:\\Ep 2.vi.vtt", videoPath: "D:\\v\\Ep 2 (1).mp4" },
  ]);
  const [msg, , withFailures] = done.mock.calls[0];
  expect(msg).toContain("Subtitles not added: 2");
  expect(withFailures).toBe(true);
});

it("does not take a year at the end of a name for a copy", async () => {
  const backend = fakeBackend({
    import_videos: () => ({ imported: ["D:\\v\\Film.mp4", "D:\\v\\Film (2020).mp4"], skipped: [], failed: [] }),
    import_subtitle: ({ subPath }) => subPath,
    upsert_media_meta: () => null,
  });
  const done = vi.fn();
  const files = ["Film.mp4", "Film (2020).mp4", "Film.srt"].map((f) => `E:\\${f}`);
  renderApp(<ImportModal defaultRoot={"D:\\v"} initialPaths={files} onClose={vi.fn()} onCompleted={done} />);
  fireEvent.click(document.querySelector(".modal-foot .accent")!);
  await waitFor(() => expect(done).toHaveBeenCalledTimes(1));
  expect(backend.of("import_subtitle")).toEqual([{ subPath: "E:\\Film.srt", videoPath: "D:\\v\\Film.mp4" }]);
});

it("says nothing of a subtitle taken out of the form", async () => {
  const backend = fakeBackend({
    import_videos: () => ({ imported: ["D:\\v\\a.mp4"], skipped: [], failed: [] }),
  });
  const done = vi.fn();
  renderApp(
    <ImportModal defaultRoot={"D:\\v"} initialPaths={["E:\\a.mp4", "E:\\a.srt"]} onClose={vi.fn()} onCompleted={done} />,
  );
  const row = document.querySelector('.field-path[title="E:\\\\a.srt"]')!.parentElement!;
  fireEvent.click([...row.querySelectorAll("button")].pop()!);
  fireEvent.click(document.querySelector(".modal-foot .accent")!);
  await waitFor(() => expect(done).toHaveBeenCalledTimes(1));
  expect(backend.of("import_subtitle")).toHaveLength(0);
  expect(done.mock.calls[0][0]).not.toContain("Subtitles");
});
