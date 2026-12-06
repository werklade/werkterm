import { isValidElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { openUrl } from "@tauri-apps/plugin-opener";
import { setLanguage } from "../i18n";
import { createMenus } from "../lib/actions";
import { MANUAL_HOME, MANUAL_QUICK_START, manualPage } from "../lib/manual";
import { followManualLink, manualHistory, type ManualEntry, type ManualLinkTargets } from "../lib/manualNav";
import { MarkdownView, parseMarkdown } from "../lib/markdown";
import { defaultSettings } from "../lib/settings";
import { getOrOpenManualTab, forgetToolTab, tabToolIcons, isToolName, type TabToolName, type ToolTab } from "../lib/toolTabs";
import { ManualView } from "./ManualView";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn(async () => undefined) }));
afterEach(() => { setLanguage("de"); vi.clearAllMocks(); });

const helpItems = () => createMenus({ savedSessions: [], settings: defaultSettings, hasWsl: false, activeId: 1, multiExec: false, isLinux: true })
  .find(menu => menu.id === "help")!.items;

describe("help menu entries", () => {
  it("lists the quick guide and the manual first in German", () => {
    expect(helpItems().slice(0, 2).map(item => [item.label, item.action])).toEqual([["Kurzanleitung", "quickGuide"], ["Handbuch", "manual"]]);
  });
  it("lists them first in English", () => {
    setLanguage("en");
    expect(helpItems().slice(0, 2).map(item => [item.label, item.action])).toEqual([["Quick guide", "quickGuide"], ["User manual", "manual"]]);
  });
});

describe("manual tab", () => {
  it("reuses one tab, asks it to navigate and stays out of window mode", () => {
    const tabs = new Map<TabToolName, ToolTab>();
    let nextId = 10;
    const first = getOrOpenManualTab(tabs, () => nextId++, MANUAL_QUICK_START);
    const again = getOrOpenManualTab(tabs, () => nextId++, MANUAL_HOME);
    expect(again.id).toBe(first.id);
    expect(first.manualRequest).toEqual({ key: 1, page: MANUAL_QUICK_START });
    expect(again.manualRequest).toEqual({ key: 2, page: MANUAL_HOME });
    expect(tabToolIcons.manual).toBe("help");
    expect(isToolName("manual")).toBe(false);
    forgetToolTab(tabs, first.id);
    expect(tabs.size).toBe(0);
  });
});

function anchors(node: ReactNode, found: { href: string; onClick(event: { preventDefault(): void }): void }[] = []) {
  if (Array.isArray(node)) node.forEach(child => anchors(child, found));
  else if (isValidElement<{ children?: ReactNode; href?: string; onClick?: never }>(node)) {
    if (node.type === "a" && node.props.href !== undefined) found.push({ href: node.props.href, onClick: node.props.onClick! });
    anchors(node.props.children, found);
  }
  return found;
}

describe("ManualView", () => {
  it("renders the quick guide when asked for it", () => {
    const html = renderToStaticMarkup(<ManualView request={{ key: 1, page: MANUAL_QUICK_START }} />);
    expect(html).toContain("<h1");
    expect(html).toContain('class="manual-article"');
    expect(html).toContain("Zurück</button>");
    expect(html).toContain("Inhalt</button>");
    expect(html).toMatch(/<button[^>]*disabled=""[^>]*>Zurück/);
  });
  it("shows the contents page by default", () => {
    expect(renderToStaticMarkup(<ManualView />)).toContain("Schnellstart");
  });
  it("reports an unknown page with a link to the contents", () => {
    const html = renderToStaticMarkup(<ManualView request={{ key: 1, page: "gibt-es-nicht.md" }} />);
    expect(html).toContain("Seite nicht gefunden");
    expect(html).toContain('href="README.md"');
  });

  const quick = () => manualPage("de", MANUAL_QUICK_START)!;
  const click = (href: string, targets: ManualLinkTargets) => {
    const view = MarkdownView({ blocks: parseMarkdown(quick().markdown), onLink: link => followManualLink("de", MANUAL_QUICK_START, link, targets), resolveImage: () => null });
    const link = anchors(view).find(item => item.href === href);
    expect(link, href).toBeDefined();
    const event = { preventDefault: vi.fn() };
    link!.onClick(event);
    expect(event.preventDefault).toHaveBeenCalled();
  };
  const targets = () => ({ navigate: vi.fn(), scrollTo: vi.fn(), openExternal: vi.fn() });

  it("navigates on an internal link and Back returns", () => {
    const spy = targets();
    click("sessions.md", spy);
    expect(spy.navigate).toHaveBeenCalledWith({ lang: "de", page: "sessions.md", anchor: null });
    const start: ManualEntry[] = [{ lang: null, page: MANUAL_QUICK_START, anchor: null }];
    const visited = manualHistory(start, { type: "go", entry: spy.navigate.mock.calls[0][0] });
    expect(visited).toHaveLength(2);
    expect(manualHistory(visited, { type: "back" })).toEqual(start);
    expect(manualHistory(start, { type: "back" })).toEqual(start);
  });
  it("opens an external link only on click, via the opener", () => {
    const spy = targets();
    const openExternal = vi.fn((url: string) => { void openUrl(url); });
    expect(openUrl).not.toHaveBeenCalled();
    click("../../../README.de.md#installation", { ...spy, openExternal });
    expect(openExternal).toHaveBeenCalledOnce();
    expect(openExternal.mock.calls[0][0]).toMatch(/^https:\/\/github\.com\/werklade\/werkterm\//);
    expect(openUrl).toHaveBeenCalledOnce();
    expect(spy.navigate).not.toHaveBeenCalled();
  });
  it("never opens http, javascript or file links", () => {
    for (const href of ["http://example.com", "javascript:alert(1)", "file:///etc/passwd", "//example.com", "/etc/passwd", "data:text/html,x"]) {
      const spy = targets();
      followManualLink("de", MANUAL_QUICK_START, href, spy);
      expect(spy.openExternal, href).not.toHaveBeenCalled();
      expect(spy.navigate, href).not.toHaveBeenCalled();
    }
    expect(openUrl).not.toHaveBeenCalled();
  });
  it("scrolls to an anchor inside the page", () => {
    const spy = targets();
    followManualLink("de", MANUAL_QUICK_START, "#weiter", spy);
    expect(spy.scrollTo).toHaveBeenCalledWith("weiter");
  });
});
