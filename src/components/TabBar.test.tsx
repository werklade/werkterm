import { expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { TabBar, type TerminalTab } from "./TabBar";

const tab = (id: number, profile?: string): TerminalTab => ({ id, kind: "local", title: `Tab ${id}`, exited: false, ...(profile ? { profile } : {}) });

it("marks administrator tabs with the shield icon", () => {
  const html = renderToStaticMarkup(createElement(TabBar, { tabs: [tab(1, "admin:cmd"), tab(2, "cmd"), tab(3)], activeId: 1, hasWsl: false, onSelect: () => undefined, onClose: () => undefined, onOpen: () => undefined }));
  expect(html.match(/class="elevated-indicator"/g)).toHaveLength(1);
  expect(html).toContain('aria-label="Als Administrator ausgeführt"');
  expect(html).toContain("icon-tabler-shield");
  // The marker sits in the first tab, before its title.
  expect(html.indexOf("elevated-indicator")).toBeLessThan(html.indexOf("<span>Tab 1<"));
  expect(html.indexOf("elevated-indicator")).toBeGreaterThan(html.indexOf('id="tab-1"'));
});
