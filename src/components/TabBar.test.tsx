import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Children, createElement, isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { TabBar, type TerminalTab } from "./TabBar";
import { InlineRename } from "./InlineRename";
import { MenuBar } from "./MenuBar";

const host = vi.hoisted(() => ({ state: null as unknown[] | null, index: 0 }));
vi.mock("react", async importOriginal => {
  const react = await importOriginal<typeof import("react")>();
  return {
    ...react,
    useCallback: (callback: () => unknown, deps: unknown[]) => host.state ? callback : react.useCallback(callback, deps),
    useRef: (initial: unknown) => host.state ? { current: initial } : react.useRef(initial),
    useEffect: (effect: () => void) => { if (!host.state) react.useEffect(effect); },
    useLayoutEffect: (effect: () => void) => { if (!host.state) react.useLayoutEffect(effect); },
    useSyncExternalStore: (subscribe: () => () => void, snapshot: () => unknown, server: () => unknown) => host.state ? snapshot() : react.useSyncExternalStore(subscribe, snapshot, server),
    useState: (initial: unknown) => {
      const current = host.state;
      if (!current) return react.useState(initial);
      const index = host.index++;
      return [index in current ? current[index] : typeof initial === "function" ? initial() : initial, (value: unknown) => { current[index] = value; }];
    },
  };
});

const focus = vi.fn();
beforeEach(() => {
  focus.mockClear();
  vi.stubGlobal("window", { innerWidth: 1024, innerHeight: 768 });
  vi.stubGlobal("document", { documentElement: {}, getElementById: () => ({ focus }) });
  const vars = { "--bg-tab": "#222c36", "--bg-tab-active": "#33414f", "--fg-primary": "#e4e7eb" };
  vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: (key: keyof typeof vars) => vars[key] }));
});
afterEach(() => vi.unstubAllGlobals());

const tab = (id: number, profile?: string): TerminalTab => ({ id, kind: "local", title: `Tab ${id}`, exited: false, ...(profile ? { profile } : {}) });

const markup = (tabs: TerminalTab[]) => renderToStaticMarkup(createElement(TabBar, {
  tabs, activeId: 1, hasWsl: false, onColor: () => undefined, onRename: () => undefined, onSelect: () => undefined, onClose: () => undefined, onOpen: () => undefined,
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

type Element = ReactElement<Record<string, unknown>>;
type Handler = (event: unknown) => void;

function elements(node: ReactNode): Element[] {
  return Children.toArray(node).flatMap(child => isValidElement<Record<string, unknown>>(child) ? [child, ...elements(child.props.children as ReactNode)] : []);
}

function interactive(tabs: TerminalTab[], activeId = 0) {
  const state: unknown[] = [];
  const onRename = vi.fn(), onSelect = vi.fn(), onClose = vi.fn(), onColor = vi.fn();
  const render = () => {
    host.state = state;
    host.index = 0;
    try {
      return elements(TabBar({ tabs, activeId, hasWsl: false, onRename, onColor, onSelect, onClose, onOpen() {} }));
    } finally {
      host.state = null;
    }
  };
  const button = () => render().find(item => item.props.id === `tab-${tabs[0].id}`)!;
  const openMenu = () => {
    const wrapper = render().find(item => item.props.onContextMenu)!;
    (wrapper.props.onContextMenu as Handler)({ preventDefault() {}, clientX: 0, clientY: 0 });
    return render().filter(item => item.props.role === "menuitem");
  };
  return { render, button, openMenu, onRename, onSelect, onColor };
}

it("offers Rename first and applies a cleaned title without selecting the tab", () => {
  const view = interactive([tab(1)]);
  const menu = view.openMenu();
  expect(menu[0].props.children).toBe("Tab umbenennen");
  expect(menu.map(item => item.props.children)).not.toContain("Ursprünglichen Namen verwenden");
  (menu[0].props.onClick as Handler)({});
  const field = view.render().find(item => item.type === InlineRename)!;
  expect(field.props).toMatchObject({ name: "Tab 1", file: false, label: "Name für Tab Tab 1" });
  (field.props.onDone as Handler)("  New\tname ");
  expect(view.onRename).toHaveBeenCalledExactlyOnceWith(1, "New name");
  expect(view.onSelect).not.toHaveBeenCalled();
});

it("keeps the automatic title when the name is applied unchanged and resets when the original is typed", () => {
  const plain = interactive([tab(1)]);
  (plain.openMenu()[0].props.onClick as Handler)({});
  (plain.render().find(item => item.type === InlineRename)!.props.onDone as Handler)(" Tab 1 ");
  expect(plain.onRename).not.toHaveBeenCalled();
  const custom = interactive([{ ...tab(1), customTitle: "Custom" }]);
  (custom.openMenu()[0].props.onClick as Handler)({});
  (custom.render().find(item => item.type === InlineRename)!.props.onDone as Handler)("Tab 1");
  expect(custom.onRename).toHaveBeenCalledExactlyOnceWith(1, undefined);
});

it("uses the custom title in the tab list and offers a reset", () => {
  const view = interactive([{ ...tab(1), customTitle: "Custom", tooltip: "Jump host" }, tab(2)]);
  const list = view.render().find(item => item.type === MenuBar)!;
  expect(list.props.menus).toMatchObject([{ items: [{ label: "Custom", tooltip: "Custom\nJump host" }, { label: "Tab 2" }] }]);
  const menu = view.openMenu();
  expect(menu[1].props.children).toBe("Ursprünglichen Namen verwenden");
  (menu[1].props.onClick as Handler)({});
  expect(view.onRename).toHaveBeenCalledExactlyOnceWith(1, undefined);
  expect(focus).toHaveBeenCalledOnce();
});

it.each(["editor", "diff", "folderDiff"] as const)("does not offer renaming for %s tabs", kind => {
  const view = interactive([{ ...tab(1), kind }]);
  expect(view.openMenu().map(item => item.props.children)).not.toContain("Tab umbenennen");
  (view.button().props.onDoubleClick as Handler)({});
  (view.button().props.onKeyDown as Handler)({ key: "F2" });
  expect(view.render().some(item => item.type === InlineRename)).toBe(false);
});

it("starts from F2 or double click and cancels without applying", () => {
  const view = interactive([{ ...tab(1), customTitle: "Custom", tooltip: "Tab 1" }]);
  expect(view.button().props.title).toBe("Custom\nTab 1");
  (view.button().props.onKeyDown as Handler)({ key: "F2", preventDefault() {}, stopPropagation() {} });
  expect(view.render().find(item => item.type === InlineRename)?.props.name).toBe("Custom");
  const stopPropagation = vi.fn();
  const event = { button: 1, stopPropagation };
  (view.button().props.onMouseDown as Handler)(event);
  (view.button().props.onAuxClick as Handler)(event);
  expect(stopPropagation).toHaveBeenCalledTimes(2);
  (view.render().find(item => item.type === InlineRename)!.props.onDone as Handler)(null);
  expect(view.onRename).not.toHaveBeenCalled();
  (view.button().props.onDoubleClick as Handler)({});
  (view.render().find(item => item.type === InlineRename)!.props.onDone as Handler)(" ");
  expect(view.onRename).toHaveBeenCalledExactlyOnceWith(1, undefined);
  expect(view.onSelect).not.toHaveBeenCalled();
});

it.each([undefined, "red"])("offers terminal colour controls for %s", color => {
  const view = interactive([{ ...tab(1), color }], 1);
  expect(view.render().find(item => item.props.onContextMenu)?.props.style).toEqual(color ? {
    "--tab-bar": "#f47067",
    background: "color-mix(in srgb, #f47067 22%, var(--bg-tab-active))",
  } : undefined);
  const colorItem = view.openMenu().find(item => item.props.children === "Tab-Farbe")!;
  expect(colorItem.props["aria-expanded"]).toBe(false);
  expect(view.render().filter(item => item.props.role === "menuitemradio")).toHaveLength(0);
  (colorItem.props.onClick as Handler)({});
  const expanded = view.render();
  expect(expanded.find(item => item.props.children === "Tab-Farbe")?.props["aria-expanded"]).toBe(true);
  const swatches = expanded.filter(item => item.props.role === "menuitemradio");
  expect(swatches).toHaveLength(8);
  expect(swatches[0].props["aria-checked"]).toBe(!!color);
  const reset = expanded.find(item => item.props.children === "Farbe zurücksetzen")!;
  expect(reset.props.disabled).toBe(!color);
  if (color) {
    (reset.props.onClick as Handler)({});
    expect(view.onColor).toHaveBeenLastCalledWith(1, undefined);
  } else {
    const green = swatches.find(item => item.props["aria-label"] === "Grün")!;
    expect(green.props.style).toEqual({ background: "#7bc96f" });
    (green.props.onClick as Handler)({});
    expect(view.onColor).toHaveBeenLastCalledWith(1, "green");
  }
  expect(view.render().some(item => item.props.role === "menuitem")).toBe(false);
  expect(view.onSelect).not.toHaveBeenCalled();
});
