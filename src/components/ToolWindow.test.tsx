import { expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { setLanguage } from "../i18n";
import { ToolWindow } from "./ToolWindow";

it.each([
  ["ascii", "ASCII-Tabelle"],
  ["keygen", "SSH-Schlüssel erzeugen"],
  ["certificates", "Zertifikate"],
  ["ports", "Offene lokale Ports"],
  ["tunnels", "SSH-Tunnel"],
])("renders %s as a standalone tool", (tool, title) => {
  setLanguage("de");
  const html = renderToStaticMarkup(<ToolWindow tool={tool} />);
  expect(html).toContain('class="tool-window"');
  expect(html).toContain("Als Tab öffnen");
  const titleId = html.match(/<section class="tool-page[^"]*" aria-labelledby="([^"]+)"/)?.[1];
  expect(titleId).toBeTruthy();
  expect(html).toContain(`<h2 id="${titleId}" tabindex="-1">${title}</h2>`);
  expect(html).not.toContain('role="menubar"');
});

it("rejects unknown and inherited tool IDs", () => {
  setLanguage("en");
  for (const tool of ["", "constructor", "unsupported"]) {
    expect(renderToStaticMarkup(<ToolWindow tool={tool} />)).toBe('<p role="alert">Unknown tool</p>');
  }
});
