import { expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { TabBar, type TerminalTab } from "./TabBar";

const tab = (id: number, profile?: string): TerminalTab => ({ id, kind: "local", title: `Tab ${id}`, exited: false, ...(profile ? { profile } : {}) });

const markup = (tabs: TerminalTab[]) => renderToStaticMarkup(createElement(TabBar, {
  tabs, activeId: 1, hasWsl: false, onSelect: () => undefined, onClose: () => undefined, onOpen: () => undefined,
}));

it("marks administrator tabs with the shield icon", () => {
  const html = markup([tab(1, "admin:cmd"), tab(2, "cmd"), tab(3)]);
  expect(html.match(/class="elevated-indicator"/g)).toHaveLength(1);
  expect(html).toContain('aria-label="Als Administrator ausgeführt"');
  expect(html).toContain("icon-tabler-shield");
  // The marker sits in the first tab, before its title.
  expect(html.indexOf("elevated-indicator")).toBeLessThan(html.indexOf('<span class="tab-title">Tab 1<'));
  expect(html.indexOf("elevated-indicator")).toBeGreaterThan(html.indexOf('id="tab-1"'));
});

it("shows the open-tabs button with two tabs", () => {
  expect(markup([tab(1), tab(2)])).toContain('aria-label="Offene Tabs anzeigen"');
});

it.each([0, 1])("hides the open-tabs button with %i tabs", (count) => {
  expect(markup([tab(1)].slice(0, count))).not.toContain('aria-label="Offene Tabs anzeigen"');
});

it("does not render scroll arrows before measuring overflow", () => {
  const html = markup([tab(1), tab(2)]);
  expect(html).not.toContain('aria-label="Tabs nach links scrollen"');
  expect(html).not.toContain('aria-label="Tabs nach rechts scrollen"');
});

it("renders the title in its own span", () => {
  expect(markup([tab(1)])).toContain('<span class="tab-title">Tab 1</span>');
});
