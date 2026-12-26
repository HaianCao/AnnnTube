// Reading subtitle files: WebVTT as the sources and the app's server give it,
// SRT as people have it on disk.

export interface SubtitleCue {
  start: number;
  end: number;
  text: string;
  /** More words may come, in a line made while the video plays. */
  open?: boolean;
}

function parseTimestampSec(raw: string): number {
  const parts = raw.trim().replace(",", ".").split(":");
  if (parts.length === 3) {
    return Number(parts[0]) * 3600 + Number(parts[1]) * 60 + Number(parts[2]);
  }
  if (parts.length === 2) {
    return Number(parts[0]) * 60 + Number(parts[1]);
  }
  return NaN;
}

/** Saved with a library video whose subtitles were taken off, as the file
 * beside it would otherwise be picked up again. */
export const NO_SUBTITLE = "none";

/** Text of a subtitle file, read as the app's server reads them: UTF-8, or
 * UTF-16 when marked so, else the encoding of old Windows subtitles. */
export function decodeSubtitle(bytes: Uint8Array): string {
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return new TextDecoder("utf-16le").decode(bytes);
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return new TextDecoder("utf-16be").decode(bytes);
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    return new TextDecoder("windows-1252").decode(bytes);
  }
}

/** The cues of a WebVTT or SRT file, as plain text. */
export function parseVttCues(rawText: string): SubtitleCue[] {
  const clean = rawText.replace(/^\uFEFF/, "").replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  const blocks = clean.split(/\n{2,}/);
  const cues: SubtitleCue[] = [];
  for (const block of blocks) {
    const lines = block.split("\n").map((l) => l.trim()).filter(Boolean);
    const tsIdx = lines.findIndex((l) => l.includes("-->"));
    if (tsIdx < 0) continue;
    const [rawStart, rawEndRest] = lines[tsIdx].split("-->");
    const rawEnd = (rawEndRest ?? "").trim().split(/\s+/)[0] ?? "";
    const start = parseTimestampSec(rawStart);
    const end = parseTimestampSec(rawEnd);
    if (!Number.isFinite(start) || !Number.isFinite(end) || end <= start) continue;
    const textLines = lines
      .slice(tsIdx + 1)
      .map((l) =>
        l
          .replace(/<\d{2}:\d{2}:\d{2}\.\d{3}>/g, "")
          .replace(/<\/?[^>]+>/g, "")
          .replace(/&lt;/g, "<")
          .replace(/&gt;/g, ">")
          .replace(/&nbsp;/g, " ")
          // Last, so an escaped "&amp;lt;" stays the text "&lt;".
          .replace(/&amp;/g, "&")
          .trim(),
      )
      .filter(Boolean);
    if (textLines.length === 0) continue;
    const text = textLines.join("\n");
    cues.push({ start, end, text });
  }
  return cues;
}

/** A link to a subtitle file the user picked, as WebVTT. */
export function srtToVttBlobUrl(text: string, isVtt: boolean): string {
  const clean = text.replace(/^\uFEFF/, "");
  const vtt = isVtt
    ? clean
    : "WEBVTT\n\n" +
      clean
        .replace(/\r+/g, "")
        .replace(/(\d{2}:\d{2}:\d{2}),(\d{3})/g, "$1.$2");
  return URL.createObjectURL(new Blob([vtt], { type: "text/vtt" }));
}
