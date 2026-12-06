import { Children, isValidElement, type MouseEvent, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import {
  headingSlug, MANUAL_HOME, MANUAL_QUICK_START, manualLang, manualPage, resolveManualLink,
  type ManualLang,
} from "./manual";
import { MarkdownView, parseMarkdown, type Block } from "./markdown";

describe("manual catalog", () => {
  it.each([["de", "de"], ["de-AT", "de"], ["en-US", "en"], ["fr", "en"], ["deutsch", "en"]])(
    "chooses the language for %s", (locale, expected) => {
      expect(manualLang(locale)).toBe(expected);
    },
  );

  it("finds pages and rejects unknown pages and unsafe filenames", () => {
    expect(manualPage("de", MANUAL_HOME)).toEqual({
      lang: "de", page: "README.md", markdown: expect.any(String),
    });
    for (const page of ["unknown.md", "../x.md", "en/updates.md", "README.md\n"]) {
      expect(manualPage("de", page)).toBeNull();
    }
  });

  it("uses the English page if the German source is missing", async () => {
    // Every real page currently has a translation. Simulate an absent German bundle entry.
    vi.doMock("../../docs/manual/de/quick-start.md?raw", () => ({ default: undefined }));
    vi.resetModules();
    try {
      const { manualPage: lookup } = await import("./manual");
      const english = lookup("en", MANUAL_QUICK_START);
      expect(english?.lang).toBe("en");
      expect(lookup("de", MANUAL_QUICK_START)).toEqual(english);
    } finally {
      vi.doUnmock("../../docs/manual/de/quick-start.md?raw");
      vi.resetModules();
    }
  });
});

describe("manual links", () => {
  const resolve = (href: string) => resolveManualLink("de", MANUAL_HOME, href);

  it("resolves pages in either language and decodes fragments", () => {
    expect(resolve("sessions.md")).toEqual({ kind: "page", lang: "de", page: "sessions.md", anchor: null });
    expect(resolve("./certificates.md#server-zertifikate-ab-180")).toEqual({
      kind: "page", lang: "de", page: "certificates.md", anchor: "server-zertifikate-ab-180",
    });
    expect(resolve("../en/updates.md")).toEqual({ kind: "page", lang: "en", page: "updates.md", anchor: null });
    expect(resolve("#bekannte-einschr%C3%A4nkungen")).toEqual({
      kind: "anchor", anchor: "bekannte-einschränkungen",
    });
  });

  it("resolves bundled images and links to repository files", () => {
    expect(resolve("../../screenshots/editor-colors.png")).toEqual({ kind: "image", url: expect.any(String) });
    expect(resolve("../../appstream/werkterm-home-1.png")).toEqual({ kind: "image", url: expect.any(String) });
    expect(resolve("../../../README.de.md#installation")).toEqual({
      kind: "external", url: "https://github.com/werklade/werkterm/blob/main/README.de.md#installation",
    });
    expect(resolve("../../elevate.md")).toEqual({
      kind: "external", url: "https://github.com/werklade/werkterm/blob/main/docs/elevate.md",
    });
    expect(resolve("../README.md")).toEqual({
      kind: "external", url: "https://github.com/werklade/werkterm/blob/main/docs/manual/README.md",
    });
  });

  it.each([
    "../../../../x.md", "../../../%2e%2e/x.md", "unknown.md", "../../screenshots/unknown.png",
    "http://example.com", "javascript:alert(1)", "data:text/html,test", "mailto:a@example.com",
    "file:///tmp/x", "//example.com", "/README.md", "#bad%xy",
  ])("rejects %s", href => {
    expect(resolve(href)).toEqual({ kind: "invalid" });
  });

  it("keeps an HTTPS URL intact", () => {
    const url = "https://example.com/a?b=c#d";
    expect(resolve(url)).toEqual({ kind: "external", url });
  });
});

describe("manual Markdown", () => {
  it("creates GitHub-style heading IDs and suffixes duplicates", () => {
    expect(headingSlug("Server-Zertifikate (ab 1.8.0)")).toBe("server-zertifikate-ab-180");
    expect(headingSlug("Bekannte Einschränkungen")).toBe("bekannte-einschränkungen");
    expect(parseMarkdown("# **Gleich**\n## Gleich\n### Gleich\n#### Gleich-1")).toMatchObject([
      { kind: "heading", level: 1, id: "gleich" },
      { kind: "heading", level: 2, id: "gleich-1" },
      { kind: "heading", level: 3, id: "gleich-2" },
      { kind: "heading", level: 4, id: "gleich-1-1" },
    ]);
  });

  it("parses nested lists, tables, quotes, rules, and verbatim code", () => {
    const source = [
      "1. Parent", "   - Child", "     * Grandchild", "2. Sibling", "",
      "| Setting | Value |", "| :--- | ---: |", "| **Tabs** | 4 |", "",
      "> A quote", "> on two lines.", "", "---", "",
      "```bash", "  echo '*literal*'  ", "", "<example>", "```",
    ].join("\n");
    expect(parseMarkdown(source)).toMatchObject([
      { kind: "list", ordered: true, items: [
        [{ kind: "paragraph" }, { kind: "list", ordered: false, items: [
          [{ kind: "paragraph" }, { kind: "list", ordered: false, items: [[{ kind: "paragraph" }]] }],
        ] }],
        [{ kind: "paragraph" }],
      ] },
      { kind: "table",
        header: [[{ kind: "text", text: "Setting" }], [{ kind: "text", text: "Value" }]],
        rows: [[[{ kind: "bold" }], [{ kind: "text", text: "4" }]]],
      },
      { kind: "blockquote", blocks: [{ kind: "paragraph", children: [
        { kind: "text", text: "A quote on two lines." },
      ] }] },
      { kind: "rule" },
      { kind: "code", language: "bash", text: "  echo '*literal*'  \n\n<example>\n" },
    ]);
  });

  it("parses inline markup and preserves escaped and unclosed markers", () => {
    expect(parseMarkdown("**bold** *italic* _also italic_ `**verbatim**` [link](sessions.md) ![alt](image.png)\n\\*literal\\* **open")).toEqual([
      { kind: "paragraph", children: [
        { kind: "bold", children: [{ kind: "text", text: "bold" }] },
        { kind: "text", text: " " },
        { kind: "italic", children: [{ kind: "text", text: "italic" }] },
        { kind: "text", text: " " },
        { kind: "italic", children: [{ kind: "text", text: "also italic" }] },
        { kind: "text", text: " " },
        { kind: "code", text: "**verbatim**" },
        { kind: "text", text: " " },
        { kind: "link", href: "sessions.md", children: [{ kind: "text", text: "link" }] },
        { kind: "text", text: " " },
        { kind: "image", alt: "alt", src: "image.png" },
        { kind: "text", text: " *literal* **open" },
      ] },
    ]);
  });

  it("renders raw HTML as text and delegates link clicks after preventing navigation", () => {
    const script = "<script>alert(1)</script>";
    const blocks = parseMarkdown(`[Sessions](sessions.md)\n\n${script}\n\n![Missing image](missing.png)`);
    expect(blocks[1]).toEqual({ kind: "paragraph", children: [{ kind: "text", text: script }] });

    const preventDefault = vi.fn();
    const onLink = vi.fn(() => expect(preventDefault).toHaveBeenCalledOnce());
    const view = MarkdownView({ blocks, onLink, resolveImage: () => null });
    const markup = renderToStaticMarkup(view);
    expect(markup).toContain('<a href="sessions.md" draggable="false">Sessions</a>');
    expect(markup).toContain("&lt;script&gt;alert(1)&lt;/script&gt;");
    expect(markup).not.toContain("<script");
    expect(markup).toContain("<p>Missing image</p>");

    type ElementProps = { children?: ReactNode; onClick?: (event: MouseEvent) => void };
    const [paragraph] = Children.toArray(view.props.children) as ReactElement<ElementProps>[];
    const [link] = Children.toArray(paragraph.props.children);
    expect(isValidElement<ElementProps>(link) && link.type).toBe("a");
    if (!isValidElement<ElementProps>(link)) throw new Error("Expected a React link element");
    link.props.onClick?.({ preventDefault } as unknown as MouseEvent);
    expect(onLink).toHaveBeenCalledExactlyOnceWith("sessions.md");
  });
});

const sources = import.meta.glob<string>("../../docs/manual/{de,en}/*.md", {
  query: "?raw", import: "default", eager: true,
});

function headingIds(blocks: Block[]): string[] {
  return blocks.flatMap(block => {
    if (block.kind === "heading") return [block.id];
    if (block.kind === "blockquote") return headingIds(block.blocks);
    if (block.kind === "list") return block.items.flatMap(headingIds);
    return [];
  });
}

it("resolves every bundled link and checks all manual fragments against rendered heading IDs", () => {
  expect(Object.keys(sources).length).toBeGreaterThan(0);
  const anchors = new Map(Object.entries(sources).map(([path, markdown]) => [
    path, new Set(headingIds(parseMarkdown(markdown))),
  ]));
  const broken: string[] = [];
  for (const [path, markdown] of Object.entries(sources)) {
    const [, , , , language, page] = path.split("/");
    const lang = language as ManualLang;
    for (const [, href] of markdown.matchAll(/!?\[[^\]\n]*\]\(([^)\n]+)\)/g)) {
      const link = resolveManualLink(lang, page, href);
      const location = `${lang}/${page}: ${href}`;
      if (link.kind === "invalid") {
        broken.push(`${location} (invalid target)`);
      } else if ((link.kind === "anchor" || link.kind === "page") && link.anchor !== null) {
        const target = link.kind === "anchor" ? path : `../../docs/manual/${link.lang}/${link.page}`;
        if (!anchors.get(target)?.has(link.anchor)) broken.push(`${location} (missing heading)`);
      }
    }
  }
  expect(broken).toEqual([]);
});
