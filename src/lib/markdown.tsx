import { Fragment, type ReactNode } from "react";
import { headingSlug } from "./manual";

export type Inline =
  | { kind: "text" | "code"; text: string }
  | { kind: "bold" | "italic"; children: Inline[] }
  | { kind: "link"; href: string; children: Inline[] }
  | { kind: "image"; src: string; alt: string };

export type Block =
  | { kind: "heading"; level: 1 | 2 | 3 | 4; id: string; children: Inline[] }
  | { kind: "paragraph"; children: Inline[] }
  | { kind: "list"; ordered: boolean; start: number; items: Block[][] }
  | { kind: "blockquote"; blocks: Block[] }
  | { kind: "code"; language: string; text: string }
  | { kind: "table"; header: Inline[][]; rows: Inline[][][] }
  | { kind: "rule" };

const escapePunctuation = /\\([!-/:-@[-`{-~])/g;

function parseInline(source: string, allowLinks = true): Inline[] {
  const tokens: Inline[] = [];
  const escape = /\\([!-/:-@[-`{-~])/y;
  const code = /`([^`]+)`/y;
  const link = /(!?)\[((?:\\.|[^\]\\])*)\]\(((?:\\.|[^()\s\\])*)\)/y;
  const emphasis = /\*\*((?:\\.|[^*\\]|\*(?!\*))+)\*\*|\*((?:\\.|[^*\\])+)\*|_((?:\\.|[^_\\])+)_(?![\p{L}\p{N}])/uy;
  let plain = "";

  function emit(token: Inline) {
    if (plain) tokens.push({ kind: "text", text: plain });
    plain = "";
    tokens.push(token);
  }

  for (let index = 0; index < source.length;) {
    escape.lastIndex = code.lastIndex = link.lastIndex = emphasis.lastIndex = index;
    const escaped = escape.exec(source);
    if (escaped) {
      plain += escaped[1];
      index = escape.lastIndex;
      continue;
    }
    const literal = code.exec(source);
    if (literal) {
      emit({ kind: "code", text: literal[1] });
      index = code.lastIndex;
      continue;
    }
    const reference = allowLinks ? link.exec(source) : null;
    if (reference) {
      const [, image, label, destination] = reference;
      const href = destination.replace(escapePunctuation, "$1");
      emit(image
        ? { kind: "image", src: href, alt: label.replace(escapePunctuation, "$1") }
        : { kind: "link", href, children: parseInline(label, false) });
      index = link.lastIndex;
      continue;
    }
    const marker = source[index];
    const insideWord = marker === "_" && /[\p{L}\p{N}]/u.test(source[index - 1] ?? "");
    const styled = insideWord ? null : emphasis.exec(source);
    if (styled) {
      const content = styled[1] ?? styled[2] ?? styled[3];
      if (content.trim() === content) {
        emit({ kind: styled[1] ? "bold" : "italic", children: parseInline(content, allowLinks) });
        index = emphasis.lastIndex;
        continue;
      }
    }
    // Consume an unmatched delimiter run together so its tail cannot open a new span.
    const literalRun = marker === "*" || marker === "_" || marker === "`"
      ? source.slice(index).match(/^(?:\*+|_+|`+)/)?.[0] ?? marker
      : marker;
    plain += literalRun;
    index += literalRun.length;
  }

  if (plain) tokens.push({ kind: "text", text: plain });
  return tokens;
}

function inlineText(tokens: Inline[]): string {
  return tokens.map(token => {
    if ("children" in token) return inlineText(token.children);
    return token.kind === "image" ? token.alt : token.text;
  }).join("");
}

const heading = /^(#{1,4})[ \t]+(.+?)\s*$/;
const quote = /^> (.*)$/;
const fence = /^```([^\s`]*)[ \t]*$/;
const rule = /^---[ \t]*$/;
const listMarker = /^( *)([-*]|\d+\.) +(.+)$/;

function tableCells(line: string): string[] {
  const cells = line.trim().split(/(?<!\\)\|/);
  if (cells[0] === "") cells.shift();
  if (cells[cells.length - 1] === "") cells.pop();
  return cells.map(cell => cell.trim());
}

function tableHeader(line: string, separator: string): string[] | null {
  if (!line.includes("|")) return null;
  const header = tableCells(line);
  const alignment = tableCells(separator);
  return header.length > 0 && header.length === alignment.length
    && alignment.every(cell => /^:?-+:?$/.test(cell)) ? header : null;
}

function startsBlock(line: string, next: string): boolean {
  return heading.test(line) || quote.test(line) || fence.test(line) || rule.test(line)
    || listMarker.test(line) || tableHeader(line, next) !== null;
}

export function parseMarkdown(source: string): Block[] {
  const usedIds = new Set<string>();

  function parseBlocks(lines: string[]): Block[] {
    const blocks: Block[] = [];
    let index = 0;
    while (index < lines.length) {
      const line = lines[index++];
      if (!line.trim()) continue;
      const title = heading.exec(line);
      const openingFence = fence.exec(line);
      const marker = listMarker.exec(line);
      const header = tableHeader(line, lines[index] ?? "");

      if (title) {
        const level = title[1].length as 1 | 2 | 3 | 4;
        const children = parseInline(title[2].replace(/[ \t]+#+$/, "").trim());
        const slug = headingSlug(inlineText(children));
        let id = slug;
        for (let suffix = 1; usedIds.has(id); suffix++) id = `${slug}-${suffix}`;
        usedIds.add(id);
        blocks.push({ kind: "heading", level, id, children });
      } else if (openingFence) {
        const body: string[] = [];
        while (index < lines.length && !/^```[ \t]*$/.test(lines[index])) {
          body.push(lines[index++]);
        }
        const closed = index < lines.length;
        if (closed) index++;
        blocks.push({
          kind: "code",
          language: openingFence[1],
          text: body.join("\n") + (closed && body.length ? "\n" : ""),
        });
      } else if (rule.test(line)) {
        blocks.push({ kind: "rule" });
      } else if (quote.test(line)) {
        const quoted = [line.slice(2)];
        while (index < lines.length && quote.test(lines[index])) quoted.push(lines[index++].slice(2));
        blocks.push({ kind: "blockquote", blocks: parseBlocks(quoted) });
      } else if (marker) {
        const indent = marker[1].length;
        const ordered = marker[2].endsWith(".");
        const items: Block[][] = [];
        let item: RegExpExecArray | null = marker;
        while (item && item[1].length === indent && item[2].endsWith(".") === ordered) {
          const content = [item[3]];
          while (index < lines.length && lines[index].startsWith(" ".repeat(indent + 2))) {
            content.push(lines[index++].slice(indent + 2));
          }
          items.push(parseBlocks(content));
          item = listMarker.exec(lines[index] ?? "");
          if (item && item[1].length === indent && item[2].endsWith(".") === ordered) index++;
        }
        blocks.push({ kind: "list", ordered, start: ordered ? parseInt(marker[2], 10) : 1, items });
      } else if (header) {
        index++;
        const rows: Inline[][][] = [];
        while (index < lines.length && lines[index].includes("|") && !startsBlock(lines[index], "")) {
          const cells = tableCells(lines[index++]);
          rows.push(header.map((_, column) => parseInline(cells[column] ?? "")));
        }
        blocks.push({ kind: "table", header: header.map(cell => parseInline(cell)), rows });
      } else {
        const paragraph = [line.trim()];
        while (index < lines.length && lines[index].trim()
          && !startsBlock(lines[index], lines[index + 1] ?? "")) {
          paragraph.push(lines[index++].trim());
        }
        blocks.push({ kind: "paragraph", children: parseInline(paragraph.join(" ")) });
      }
    }
    return blocks;
  }

  return parseBlocks(source.replace(/\r\n?/g, "\n").split("\n"));
}

/** Prefix of rendered heading ids, so they never collide with ids of the app (e.g. tab-<n>, tool-<n>). */
export const HEADING_ID_PREFIX = "manual-";

export function MarkdownView({ blocks, onLink, resolveImage }: {
  blocks: Block[];
  onLink(href: string): void;
  resolveImage(src: string): string | null;
}) {
  function renderInline(tokens: Inline[]): ReactNode {
    return tokens.map((token, index) => {
      switch (token.kind) {
        case "text": return <Fragment key={index}>{token.text}</Fragment>;
        case "code": return <code key={index}>{token.text}</code>;
        case "bold": return <strong key={index}>{renderInline(token.children)}</strong>;
        case "italic": return <em key={index}>{renderInline(token.children)}</em>;
        case "link":
          // Middle click (auxclick) and drag must not navigate the webview past the link handler.
          return <a key={index} href={token.href} draggable={false} onAuxClick={event => event.preventDefault()} onClick={event => {
            event.preventDefault();
            onLink(token.href);
          }}>{renderInline(token.children)}</a>;
        case "image": {
          const url = resolveImage(token.src);
          return url === null
            ? <Fragment key={index}>{token.alt}</Fragment>
            : <img key={index} src={url} alt={token.alt} />;
        }
      }
    });
  }

  function renderBlocks(content: Block[]): ReactNode {
    return content.map((block, index) => {
      switch (block.kind) {
        case "heading": {
          const Tag = `h${block.level}` as const;
          return <Tag key={index} id={`${HEADING_ID_PREFIX}${block.id}`} tabIndex={-1}>{renderInline(block.children)}</Tag>;
        }
        case "paragraph": return <p key={index}>{renderInline(block.children)}</p>;
        case "list": {
          const items = block.items.map((item, itemIndex) => <li key={itemIndex}>{renderBlocks(item)}</li>);
          return block.ordered ? <ol key={index} start={block.start}>{items}</ol> : <ul key={index}>{items}</ul>;
        }
        case "blockquote": return <blockquote key={index}>{renderBlocks(block.blocks)}</blockquote>;
        case "code":
          return <pre key={index}><code className={block.language ? `language-${block.language}` : undefined}>
            {block.text}
          </code></pre>;
        case "table":
          return <div key={index} className="manual-table"><table>
            <thead><tr>{block.header.map((cell, column) => <th key={column}>{renderInline(cell)}</th>)}</tr></thead>
            <tbody>{block.rows.map((row, rowIndex) => <tr key={rowIndex}>
              {row.map((cell, column) => <td key={column}>{renderInline(cell)}</td>)}
            </tr>)}</tbody>
          </table></div>;
        case "rule": return <hr key={index} />;
      }
    });
  }

  return <>{renderBlocks(blocks)}</>;
}
