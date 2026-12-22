import { describe, expect, it } from "vitest";
import { parseVttCues } from "../subtitles";

describe("parseVttCues", () => {
  it("reads WebVTT and leaves out tags and cue settings", () => {
    const vtt =
      "\uFEFFWEBVTT\r\n\r\n1\r\n00:00:01.500 --> 00:00:03.000 align:start position:0%\r\n<i>Xin chào</i> &amp; tạm biệt\r\nDòng hai\r\n";
    expect(parseVttCues(vtt)).toEqual([{ start: 1.5, end: 3, text: "Xin chào & tạm biệt\nDòng hai" }]);
  });

  it("reads SRT times, and times without hours", () => {
    const text = "1\n00:01:00,250 --> 00:01:02,000\nA\n\n00:05.000 --> 00:06.000\nB";
    expect(parseVttCues(text)).toEqual([
      { start: 60.25, end: 62, text: "A" },
      { start: 5, end: 6, text: "B" },
    ]);
  });

  it("skips blocks that are not cues", () => {
    expect(parseVttCues("NOTE hello\n\n00:03.000 --> 00:01.000\nbackwards\n\n00:01.000 --> 00:02.000\n\n")).toEqual([]);
  });
});
