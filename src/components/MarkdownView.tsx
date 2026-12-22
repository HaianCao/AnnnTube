import { useState, type ReactNode } from "react";
import { openExternalUrl } from "../api";
import { useI18n } from "../i18n";

const VIDEO_EXT_RE = /\.(mp4|webm|mov|m4v|ogv)(\?.*)?$/i;

const RASTER_DATA_IMG_RE = /^data:image\/(png|jpeg|jpg|webp|gif);base64,/i;

function isSafeMediaUrl(url: string): boolean {
  const u = url.trim();
  return u.startsWith("https://") || RASTER_DATA_IMG_RE.test(u);
}

function isSafeLinkUrl(url: string): boolean {
  return url.trim().startsWith("https://");
}

/** An image or video of a README. One from the web is fetched only when
 * the user asks: a README is written by an extension's author, and loading
 * it by itself would tell any host they pick that the page was opened. */
function MarkdownMedia({ url, alt }: { url: string; alt: string }) {
  const { t } = useI18n();
  const remote = !RASTER_DATA_IMG_RE.test(url.trim());
  const [shown, setShown] = useState(!remote);
  const video = VIDEO_EXT_RE.test(url);
  if (!shown) {
    let host = url;
    try {
      host = new URL(url).host;
    } catch {
      /* keep the link */
    }
    return (
      <button type="button" className="md-media-placeholder" onClick={() => setShown(true)} title={url}>
        {t(video ? "ext.mdShowVideo" : "ext.mdShowImage", { host })}
        {alt ? ` · ${alt}` : ""}
      </button>
    );
  }
  return video ? (
    <video className="md-video" src={url} controls playsInline preload="metadata" title={alt} />
  ) : (
    <img className="md-img" src={url} alt={alt} loading="lazy" referrerPolicy="no-referrer" />
  );
}

function renderInline(text: string, keyPrefix: string): ReactNode[] {
  const nodes: ReactNode[] = [];
  // Matches: ![alt](url) | [label](url) | `code` | **bold** | *italic*
  const re = /!\[([^\]]*)\]\(([^)\s]+)\)|\[([^\]]+)\]\(([^)\s]+)\)|`([^`]+)`|\*\*([^*]+)\*\*|\*([^*]+)\*/g;
  let last = 0;
  let match: RegExpExecArray | null;
  let idx = 0;

  while ((match = re.exec(text)) !== null) {
    if (match.index > last) {
      nodes.push(text.slice(last, match.index));
    }
    const key = `${keyPrefix}-${idx++}`;
    if (match[1] !== undefined && match[2] !== undefined) {
      const alt = match[1];
      const url = match[2];
      if (isSafeMediaUrl(url)) {
        nodes.push(<MarkdownMedia key={key} url={url} alt={alt} />);
      }
    } else if (match[3] !== undefined && match[4] !== undefined) {
      const label = match[3];
      const url = match[4];
      if (isSafeLinkUrl(url)) {
        nodes.push(
          <a
            key={key}
            className="md-link"
            href={url}
            onClick={(e) => {
              e.preventDefault();
              void openExternalUrl(url).catch(() => undefined);
            }}
          >
            {label}
          </a>,
        );
      } else {
        nodes.push(label);
      }
    } else if (match[5] !== undefined) {
      nodes.push(
        <code key={key} className="md-code">
          {match[5]}
        </code>,
      );
    } else if (match[6] !== undefined) {
      nodes.push(<strong key={key}>{match[6]}</strong>);
    } else if (match[7] !== undefined) {
      nodes.push(<em key={key}>{match[7]}</em>);
    }
    last = re.lastIndex;
  }

  if (last < text.length) {
    nodes.push(text.slice(last));
  }
  return nodes;
}

export function MarkdownView({ content }: { content: string }) {
  const lines = content.replace(/\r\n/g, "\n").split("\n");
  const blocks: ReactNode[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    if (!trimmed) {
      i++;
      continue;
    }

    // Fenced code block
    if (trimmed.startsWith("```")) {
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith("```")) {
        codeLines.push(lines[i]);
        i++;
      }
      if (i < lines.length) i++;
      blocks.push(
        <pre key={`pre-${i}`} className="md-pre">
          <code>{codeLines.join("\n")}</code>
        </pre>,
      );
      continue;
    }

    // Horizontal rule
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      blocks.push(<hr key={`hr-${i}`} className="md-hr" />);
      i++;
      continue;
    }

    // Headings
    const hMatch = /^(#{1,4})\s+(.+)$/.exec(trimmed);
    if (hMatch) {
      const level = hMatch[1].length;
      const body = renderInline(hMatch[2], `h-${i}`);
      if (level === 1) blocks.push(<h1 key={`h-${i}`} className="md-h1">{body}</h1>);
      else if (level === 2) blocks.push(<h2 key={`h-${i}`} className="md-h2">{body}</h2>);
      else if (level === 3) blocks.push(<h3 key={`h-${i}`} className="md-h3">{body}</h3>);
      else blocks.push(<h4 key={`h-${i}`} className="md-h4">{body}</h4>);
      i++;
      continue;
    }

    // Standalone bare https:// video URL
    if (trimmed.startsWith("https://") && VIDEO_EXT_RE.test(trimmed) && !/\s/.test(trimmed)) {
      blocks.push(<MarkdownMedia key={`vid-${i}`} url={trimmed} alt="" />);
      i++;
      continue;
    }

    // Blockquote
    if (trimmed.startsWith("> ")) {
      const quoteLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith("> ")) {
        quoteLines.push(lines[i].trim().slice(2));
        i++;
      }
      blocks.push(
        <blockquote key={`bq-${i}`} className="md-quote">
          {renderInline(quoteLines.join(" "), `bq-${i}`)}
        </blockquote>,
      );
      continue;
    }

    // GFM Table
    if (
      trimmed.startsWith("|") &&
      i + 1 < lines.length &&
      /^\|?[\s:-]+\|[\s|:-]+$/.test(lines[i + 1].trim())
    ) {
      const parseRow = (r: string) =>
        r
          .trim()
          .replace(/^\|/, "")
          .replace(/\|$/, "")
          .split("|")
          .map((c) => c.trim());
      const headers = parseRow(trimmed);
      i += 2;
      const rows: string[][] = [];
      while (i < lines.length && lines[i].trim().startsWith("|")) {
        rows.push(parseRow(lines[i]));
        i++;
      }
      blocks.push(
        <div key={`tbl-${i}`} className="md-table-wrap">
          <table className="md-table">
            <thead>
              <tr>
                {headers.map((h, ci) => (
                  <th key={ci}>{renderInline(h, `th-${i}-${ci}`)}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((r, ri) => (
                <tr key={ri}>
                  {r.map((c, ci) => (
                    <td key={ci}>{renderInline(c, `td-${i}-${ri}-${ci}`)}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>,
      );
      continue;
    }

    // Unordered list
    if (/^[-*]\s+/.test(trimmed)) {
      const items: ReactNode[] = [];
      while (i < lines.length && /^[-*]\s+/.test(lines[i].trim())) {
        items.push(
          <li key={`li-${i}`}>{renderInline(lines[i].trim().replace(/^[-*]\s+/, ""), `li-${i}`)}</li>,
        );
        i++;
      }
      blocks.push(<ul key={`ul-${i}`} className="md-ul">{items}</ul>);
      continue;
    }

    // Ordered list
    if (/^\d+\.\s+/.test(trimmed)) {
      const items: ReactNode[] = [];
      while (i < lines.length && /^\d+\.\s+/.test(lines[i].trim())) {
        items.push(
          <li key={`oli-${i}`}>{renderInline(lines[i].trim().replace(/^\d+\.\s+/, ""), `oli-${i}`)}</li>,
        );
        i++;
      }
      blocks.push(<ol key={`ol-${i}`} className="md-ol">{items}</ol>);
      continue;
    }

    // Paragraph. The first line is always taken: one that only looks like
    // another block (`#tag`, a lone `|`) must not be left for the next round,
    // which would never end.
    const pLines: string[] = [trimmed];
    i++;
    while (
      i < lines.length &&
      lines[i].trim() &&
      !lines[i].trim().startsWith("#") &&
      !lines[i].trim().startsWith("```") &&
      !lines[i].trim().startsWith("> ") &&
      !lines[i].trim().startsWith("|") &&
      !/^(-{3,}|\*{3,}|_{3,})$/.test(lines[i].trim()) &&
      !/^[-*]\s+/.test(lines[i].trim()) &&
      !/^\d+\.\s+/.test(lines[i].trim())
    ) {
      pLines.push(lines[i].trim());
      i++;
    }
    blocks.push(
      <p key={`p-${i}`} className="md-p">
        {renderInline(pLines.join(" "), `p-${i}`)}
      </p>,
    );
  }

  return <div className="md-root">{blocks}</div>;
}
