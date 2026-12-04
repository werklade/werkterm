import { afterEach, expect, it, vi } from "vitest";
import { Children, isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { setLanguage } from "../i18n";
import App from "../App";
import { ToolDraftProvider } from "../lib/toolDraft";
import { MenuBar } from "./MenuBar";
import { ToolDialog } from "./ToolDialog";
import { ToolWindow } from "./ToolWindow";

const hooks = vi.hoisted(() => ({
  current: null as { slots: unknown[]; index: number; effects: (() => unknown)[] } | null,
}));

vi.mock("react", async importOriginal => {
  const react = await importOriginal<typeof import("react")>();
  return {
    ...react,
    useState(initial: unknown) {
      const current = hooks.current;
      if (!current) return react.useState(initial);
      const index = current.index++;
      if (!(index in current.slots)) current.slots[index] = typeof initial === "function" ? initial() : initial;
      return [current.slots[index], (next: unknown) => {
        current.slots[index] = typeof next === "function" ? next(current.slots[index]) : next;
      }];
    },
    useRef(initial: unknown) {
      const current = hooks.current;
      return current ? current.slots[current.index++] ??= { current: initial } : react.useRef(initial);
    },
    useEffect(effect: () => void, deps?: readonly unknown[]) {
      if (hooks.current) hooks.current.effects.push(effect);
      else react.useEffect(effect, deps);
    },
    useLayoutEffect: (effect: () => void, deps?: readonly unknown[]) => { if (!hooks.current) react.useLayoutEffect(effect, deps); },
    useMemo: (compute: () => unknown, deps: readonly unknown[]) => hooks.current ? compute() : react.useMemo(compute, deps),
    useCallback: (callback: () => unknown, deps: readonly unknown[]) => hooks.current ? callback : react.useCallback(callback, deps),
    useSyncExternalStore: (_subscribe: unknown, snapshot: () => unknown) => snapshot(),
  };
});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  Channel: class { constructor(public onmessage: (message: unknown) => void) {} },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    label: "main",
    onCloseRequested: async () => () => undefined,
    setTitle: async () => undefined,
  }),
}));

function harness(component: () => ReactNode) {
  const state = { slots: [], index: 0, effects: [] } as NonNullable<typeof hooks.current>;
  return {
    render() {
      state.index = 0;
      state.effects = [];
      hooks.current = state;
      try { return component(); }
      finally { hooks.current = null; }
    },
    mount() { state.effects.forEach(effect => effect()); },
  };
}

function find<P>(node: ReactNode, type: (props: P) => ReactNode): ReactElement<P> | undefined {
  for (const child of Children.toArray(node)) {
    if (!isValidElement<{ children?: ReactNode }>(child)) continue;
    if (child.type === type) return child as ReactElement<P>;
    const next = find(child.props.children, type);
    if (next) return next;
  }
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetAllMocks();
  setLanguage("de");
});

it("loads a draft before mounting the detached tool and returns edits to a new tab", async () => {
  vi.stubGlobal("window", { innerWidth: 1200, addEventListener() {} });
  vi.stubGlobal("document", { addEventListener() {} });
  const queued: unknown[] = [];
  const messages: unknown[] = [];
  let receive!: (message: unknown) => void;
  let dockFails = true;
  let resolveOpen!: (created: boolean) => void;
  const opening = new Promise<boolean>(resolve => { resolveOpen = resolve; });
  vi.mocked(listen).mockResolvedValue(() => undefined);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const payload = args as { create?: boolean; message?: unknown; channel?: { onmessage: typeof receive } };
    switch (command) {
      case "open_tool_window": return payload.create ? opening : false;
      case "tool_window_subscribe": receive = payload.channel!.onmessage; return;
      case "tool_window_pull": return queued.splice(0);
      case "tool_window_message":
        queued.push({ source: "tool-ascii", message: payload.message });
        vi.mocked(listen).mock.calls.find(([event]) => event === "werkterm-tool-message")?.[1]({
          event: "werkterm-tool-message", id: 1, payload: null,
        });
        return;
      case "tool_window_send":
        messages.push(payload.message);
        receive(payload.message);
        return;
      case "dock_tool_window":
        if (dockFails) throw new Error("Dock failed");
        return null;
      default: return new Promise(() => {});
    }
  });

  const main = harness(App);
  main.render();
  main.mount();
  find(main.render(), MenuBar)!.props.onAction("ascii");
  await vi.waitFor(() => expect(find(main.render(), ToolDialog)).toBeTruthy());
  const tab = find(main.render(), ToolDraftProvider)!;
  tab.props.instance.register("query", () => "space");
  find(tab.props.children, ToolDialog)!.props.relocate!.run();

  const window = ToolWindow({ tool: "ascii" }) as ReactElement<{ tool: "ascii" }>;
  const standalone = harness(() => (window.type as (props: typeof window.props) => ReactNode)(window.props));
  expect(renderToStaticMarkup(standalone.render())).toContain("Lädt…");
  standalone.mount();
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("tool_window_message", { message: { kind: "ready" } }));
  expect(messages).toEqual([]);
  resolveOpen(true);
  await vi.waitFor(() => expect(messages).toEqual([
    { kind: "draft", draft: { version: 1, tool: "ascii", fields: { query: "space" } } },
    expect.objectContaining({ kind: "snapshot" }),
  ]));

  const detached = find(standalone.render(), ToolDraftProvider)!;
  expect(renderToStaticMarkup(detached)).toContain('value="space"');
  detached.props.instance.register("query", () => "line feed");
  find(detached.props.children, ToolDialog)!.props.relocate!.run();
  expect((standalone.render() as ReactElement<{ inert: boolean }>).props.inert).toBe(true);
  await vi.waitFor(() => expect(messages).toContainEqual({ kind: "dock-failed", error: "Dock failed" }));
  expect((standalone.render() as ReactElement<{ inert: boolean }>).props.inert).toBe(false);
  expect(find(standalone.render(), ToolDraftProvider)?.props.instance).toBe(detached.props.instance);

  dockFails = false;
  find(detached.props.children, ToolDialog)!.props.relocate!.run();
  await vi.waitFor(() => {
    const docked = find(main.render(), ToolDraftProvider);
    expect(docked?.props.instance.initial).toEqual({ query: "line feed" });
    expect(renderToStaticMarkup(docked!)).toContain('value="line feed"');
  });
});

it("rejects unknown and inherited tool IDs", () => {
  setLanguage("en");
  for (const tool of ["", "constructor", "unsupported"]) {
    expect(renderToStaticMarkup(<ToolWindow tool={tool} />)).toBe('<p role="alert">Unknown tool</p>');
  }
});
