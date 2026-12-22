import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { MarkdownView } from "../components/MarkdownView";

const html = (content: string) => renderToStaticMarkup(<MarkdownView content={content} />);

describe("MarkdownView", () => {
  it("shows lines that only look like another block as text", () => {
    // Each of these once kept the page looping for ever.
    for (const line of ["#hashtag", "##### deep", "| not a table", "#"]) {
      expect(html(`before\n${line}\nafter`)).toContain(line);
    }
  });

  it("loads no video or image from the web by itself", () => {
    const out = html("https://example.com/a.mp4\n\n![x](https://example.com/b.png)");
    expect(out).not.toContain("<video");
    expect(out).not.toContain("<img");
    expect(out).toContain("example.com");
  });

  it("renders headings, lists and tables", () => {
    const out = html("# Title\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |");
    expect(out).toContain("<h1");
    expect(out.match(/<li/g)).toHaveLength(2);
    expect(out).toContain("<table");
  });
});
