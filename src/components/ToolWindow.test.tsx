import type { createToolDraft } from "../lib/toolDraft";
import { afterEach, expect, it, vi, type Mock } from "vitest";
import { Children, isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { setLanguage } from "../i18n";
import App from "../App";
import { ToolDraftProvider } from "../lib/toolDraft";
import type { ToolName } from "../lib/toolTabs";
import { MenuBar } from "./MenuBar";
import { SshCloseDialog } from "./SshCloseDialog";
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
const mainWindow = vi.hoisted(() => ({ destroyed: 0 }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    label: "main",
    onCloseRequested: async () => () => undefined,
    setTitle: async () => undefined,
    destroy: async () => { mainWindow.destroyed++; },
  }),
}));

const unmounts: (() => void)[] = [];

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
    mount() {
      for (const effect of state.effects) {
        const cleanup = effect();
        if (typeof cleanup === "function") unmounts.push(cleanup as () => void);
      }
    },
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
  // Stop window timers before the mocks are reset.
  try {
    for (const unmount of unmounts.splice(0)) unmount();
  } finally {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.resetAllMocks();
    setLanguage("de");
  }
});

const settle = () => new Promise(resolve => setTimeout(resolve, 0));
const asciiDraft = (query: string) => ({ version: 1, tool: "ascii", fields: { query } });
type Message = { kind: string; [key: string]: unknown };
type OpenArgs = { create: boolean; transferId?: string };
interface FakeBackend {
  window: string | null;
  receive?: (message: Message) => void;
  sent: Message[];
  tunnels: unknown[];
  dockFails: boolean;
  sendFails(message: Message): boolean;
  open: Mock<(args: OpenArgs) => Promise<boolean>>;
  fromWindow(message: Message, generation?: string): void;
  closeWindow(): void;
}

/** Backend stand-in: one tool window with a generation, its IPC channel and the message queue to main. */
function fakeBackend(tool: ToolName = "ascii") {
  vi.stubGlobal("window", { innerWidth: 1200, addEventListener() {}, removeEventListener() {} });
  vi.stubGlobal("document", { addEventListener() {}, removeEventListener() {} });
  const queued: unknown[] = [];
  const sent: Message[] = [];
  const backend: FakeBackend = {
    window: null,
    sent,
    tunnels: [],
    dockFails: false,
    sendFails: () => false,
    open: vi.fn(async ({ create, transferId }: OpenArgs) => {
      if (backend.window !== null) return transferId === undefined;
      if (!create) return false;
      backend.window = transferId ?? "plain";
      return true;
    }),
    fromWindow(message: Message, generation = backend.window!) {
      queued.push({ source: `tool-${tool}`, generation, message });
      vi.mocked(listen).mock.calls.find(([event]) => event === "werkterm-tool-message")?.[1]({
        event: "werkterm-tool-message", id: 1, payload: null,
      });
    },
    closeWindow() {
      const generation = backend.window;
      backend.window = null;
      if (generation !== null) backend.fromWindow({ kind: "closed" }, generation);
    },
  };
  vi.mocked(listen).mockResolvedValue(() => undefined);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const payload = args as { create: boolean; transferId?: string; generation?: string; message: Message; channel?: { onmessage: (message: Message) => void } };
    switch (command) {
      case "open_tool_window": return backend.open(payload);
      case "tool_window_subscribe": backend.receive = payload.channel!.onmessage; return;
      case "tool_window_pull": return queued.splice(0);
      case "tool_window_message": backend.fromWindow(payload.message); return;
      case "tool_window_send":
        // Same rejections as ToolWindows::send in tool_windows.rs.
        if (backend.window === null) throw "Tool window is closed";
        if (payload.generation !== backend.window) throw "Tool window has changed";
        if (backend.sendFails(payload.message)) throw new Error("Send failed");
        sent.push(payload.message);
        backend.receive?.(payload.message);
        return;
      case "abort_tool_transfer":
      case "dock_tool_window":
        if (backend.window === null) throw "Tool window is closed";
        if (payload.generation !== backend.window) throw "Tool window has changed";
        if (backend.dockFails) throw new Error("Dock failed");
        backend.closeWindow();
        return null;
      case "set_tool_windows_closing": return;
      case "tunnel_list_status": return backend.tunnels;
      default: return new Promise(() => {});
    }
  });
  return backend;
}

async function openAsciiTab(query = () => "space") {
  const main = harness(App);
  main.render();
  main.mount();
  find(main.render(), MenuBar)!.props.onAction("ascii");
  await vi.waitFor(() => expect(find(main.render(), ToolDialog)).toBeTruthy());
  const tab = find(main.render(), ToolDraftProvider)!;
  tab.props.instance.register("query", query);
  const detach = () => find(tab.props.children, ToolDialog)!.props.relocate!.run();
  return { main, tab, detach };
}

function mountWindow(tool: ToolName) {
  const window = ToolWindow({ tool }) as ReactElement<{ tool: ToolName }>;
  const standalone = harness(() => (window.type as (props: typeof window.props) => ReactNode)(window.props));
  standalone.render();
  standalone.mount();
  return standalone;
}

const draftSends = () => vi.mocked(invoke).mock.calls.filter(([command, args]) =>
  command === "tool_window_send" && (args as { message: Message }).message.kind === "draft").length;

it.each([
  ["ascii", "ASCII-Tabelle"],
  ["keygen", "SSH-Schlüssel erzeugen"],
  ["certificates", "Zertifikate"],
  ["ports", "Offene lokale Ports"],
  ["tunnels", "SSH-Tunnel"],
] as const)("renders %s as a standalone tool", async (tool, title) => {
  const backend = fakeBackend(tool);
  backend.window = "plain";
  const standalone = mountWindow(tool);
  await vi.waitFor(() => expect(backend.receive).toBeDefined());
  backend.receive!({ kind: "draft", draft: null });
  const html = renderToStaticMarkup(standalone.render());
  expect(html).toContain('class="tool-window"');
  expect(html).toContain("Als Tab öffnen");
  const titleId = html.match(/<section class="tool-page[^"]*" aria-labelledby="([^"]+)"/)?.[1];
  expect(titleId).toBeTruthy();
  expect(html).toContain(`<h2 id="${titleId}" tabindex="-1">${title}</h2>`);
  expect(html).not.toContain('role="menubar"');
});

it("loads a draft before mounting the detached tool and returns edits to a new tab", async () => {
  const backend = fakeBackend();
  let resolveOpen!: () => void;
  const opening = new Promise<void>(resolve => { resolveOpen = resolve; });
  backend.dockFails = true;
  const { main, detach } = await openAsciiTab();
  // As in Rust, the generation is registered before the window is built and can send "ready".
  backend.open.mockImplementation(async args => { backend.window = args.transferId!; await opening; return true; });
  detach();

  const standalone = mountWindow("ascii");
  expect(renderToStaticMarkup(standalone.render())).toContain("Lädt…");
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("tool_window_message", { message: { kind: "ready" } }));
  // The tab stays until the new window exists.
  expect(find(main.render(), ToolDraftProvider)).toBeTruthy();
  expect(backend.sent).toEqual([]);
  resolveOpen();
  await vi.waitFor(() => expect(backend.sent).toEqual([
    expect.objectContaining({ kind: "snapshot" }),
    { kind: "draft", draft: asciiDraft("space") },
  ]));
  expect(backend.window).toMatch(/^transfer-/);
  expect(find(main.render(), ToolDraftProvider)).toBeUndefined();
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("tool_window_message", { message: { kind: "draft-applied" } }));

  const detached = find(standalone.render(), ToolDraftProvider)!;
  expect(renderToStaticMarkup(detached)).toContain('value="space"');
  detached.props.instance.register("query", () => "line feed");
  find(detached.props.children, ToolDialog)!.props.relocate!.run();
  expect((standalone.render() as ReactElement<{ inert: boolean }>).props.inert).toBe(true);
  await vi.waitFor(() => expect(backend.sent).toContainEqual({ kind: "dock-failed", error: "Dock failed" }));
  expect((standalone.render() as ReactElement<{ inert: boolean }>).props.inert).toBe(false);
  expect(find(standalone.render(), ToolDraftProvider)?.props.instance).toBe(detached.props.instance);

  backend.dockFails = false;
  find(detached.props.children, ToolDialog)!.props.relocate!.run();
  await vi.waitFor(() => {
    const docked = find(main.render(), ToolDraftProvider);
    expect(docked?.props.instance.initial).toEqual({ query: "line feed" });
    expect(renderToStaticMarkup(docked!)).toContain('value="line feed"');
  });
});

it("keeps the tab and its draft when the window fails to open or already exists", async () => {
  const backend = fakeBackend();
  const { main, tab, detach } = await openAsciiTab();
  backend.open.mockClear();
  backend.open.mockRejectedValueOnce(new Error("Open failed"));
  detach();
  await vi.waitFor(() => expect(backend.open).toHaveBeenCalledOnce());
  await settle();
  expect(find(main.render(), ToolDraftProvider)?.props.instance).toBe(tab.props.instance);
  expect(renderToStaticMarkup(main.render())).toContain("Open failed");

  // An existing window is only focused: open_tool_window reports false for a transfer.
  backend.window = "plain";
  detach();
  await vi.waitFor(() => expect(backend.open).toHaveBeenCalledTimes(2));
  expect(backend.open.mock.lastCall![0]).toEqual(expect.objectContaining({ create: true, existingSource: null, transferId: expect.stringMatching(/^transfer-/) }));
  await settle();
  expect(find(main.render(), ToolDraftProvider)?.props.instance).toBe(tab.props.instance);
  expect(backend.window).toBe("plain");
});

it("keeps oversized input in the tab without opening a window", async () => {
  const backend = fakeBackend();
  const oversized = "x".repeat(64 * 1024);
  const { main, tab, detach } = await openAsciiTab(() => oversized);
  backend.open.mockClear();
  detach();

  await vi.waitFor(() => expect(renderToStaticMarkup(main.render())).toContain("Eingaben zu groß"));
  expect(backend.open).not.toHaveBeenCalled();
  const instance = find(main.render(), ToolDraftProvider)!.props.instance;
  expect(instance).toBe(tab.props.instance);
  expect((instance as ReturnType<typeof createToolDraft>).collect().query).toBe(oversized);
});

it("keeps the tab when input exceeds the limit while its window opens", async () => {
  const backend = fakeBackend();
  let query = "space";
  const { main, tab, detach } = await openAsciiTab(() => query);
  let finishOpening!: () => void;
  backend.open.mockImplementationOnce(async ({ transferId }) => {
    backend.window = transferId!;
    await new Promise<void>(resolve => { finishOpening = resolve; });
    return true;
  });
  detach();
  await vi.waitFor(() => expect(finishOpening).toBeDefined());
  query = "x".repeat(64 * 1024);
  finishOpening();

  await vi.waitFor(() => expect(renderToStaticMarkup(main.render())).toContain("Eingaben zu groß"));
  expect(invoke).toHaveBeenCalledWith("abort_tool_transfer", {
    tool: "ascii", generation: expect.stringMatching(/^transfer-/),
  });
  expect(invoke).not.toHaveBeenCalledWith("dock_tool_window", expect.anything());
  expect(backend.window).toBeNull();
  const instance = find(main.render(), ToolDraftProvider)!.props.instance;
  expect(instance).toBe(tab.props.instance);
  expect((instance as ReturnType<typeof createToolDraft>).collect().query).toBe(query);
});

it("keeps oversized input in the standalone window and allows a retry", async () => {
  const backend = fakeBackend();
  backend.window = "plain";
  const standalone = mountWindow("ascii");
  await vi.waitFor(() => expect(backend.receive).toBeDefined());
  backend.receive!({ kind: "draft", draft: null });
  const oversized = "x".repeat(64 * 1024);
  let query = oversized;
  const draft = find(standalone.render(), ToolDraftProvider)!;
  draft.props.instance.register("query", () => query);
  const dock = find(draft.props.children, ToolDialog)!.props.relocate!.run;
  dock();

  expect(renderToStaticMarkup(standalone.render())).toContain("Eingaben zu groß");
  expect(invoke).not.toHaveBeenCalledWith("tool_window_message", {
    message: expect.objectContaining({ kind: "dock" }),
  });
  expect(backend.window).toBe("plain");
  expect((standalone.render() as ReactElement<{ inert: boolean }>).props.inert).toBe(false);
  const instance = find(standalone.render(), ToolDraftProvider)!.props.instance;
  expect(instance).toBe(draft.props.instance);
  expect((instance as ReturnType<typeof createToolDraft>).collect().query).toBe(oversized);

  query = "space";
  dock();
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("tool_window_message", {
    message: { kind: "dock", draft: asciiDraft(query) },
  }));
});

it("ignores a queued dock from a destroyed generation after reopening", async () => {
  const backend = fakeBackend();
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  const oldGeneration = backend.window!;
  backend.closeWindow();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeDefined());
  find(main.render(), ToolDraftProvider)!.props.instance.register("query", () => "new draft");
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  const newGeneration = backend.window;
  expect(newGeneration).toBeTruthy();
  expect(newGeneration).not.toBe(oldGeneration);

  backend.fromWindow({ kind: "dock", draft: asciiDraft("obsolete") }, oldGeneration);
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("dock_tool_window", {
    tool: "ascii", generation: oldGeneration,
  }));
  await settle();
  expect(backend.window).toBe(newGeneration);
  expect(find(main.render(), ToolDraftProvider)).toBeUndefined();
  expect(invoke).not.toHaveBeenCalledWith("tool_window_send", expect.objectContaining({
    message: expect.objectContaining({ kind: "dock-failed" }),
  }));

  backend.fromWindow({ kind: "dock", draft: null });
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)?.props.instance.initial).toEqual({ query: "new draft" }));
});

it("retries a failed draft delivery once and then returns the tool as a tab", async () => {
  const backend = fakeBackend();
  backend.sendFails = message => message.kind === "draft";
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  const generation = backend.window;
  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(draftSends()).toBe(1));
  await settle();
  expect(find(main.render(), ToolDraftProvider)).toBeUndefined();
  expect(invoke).not.toHaveBeenCalledWith("dock_tool_window", expect.anything());

  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)?.props.instance.initial).toEqual({ query: "space" }));
  expect(draftSends()).toBe(2);
  expect(invoke).toHaveBeenCalledWith("dock_tool_window", { tool: "ascii", generation });
  expect(backend.window).toBeNull();
});

it("quietly restores the draft when the retry finds the window already closed", async () => {
  const backend = fakeBackend();
  backend.sendFails = message => message.kind === "draft";
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  const generation = backend.window!;
  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(draftSends()).toBe(1));

  // The retry was queued before the window closed, and the closed message has yet to arrive.
  backend.window = null;
  backend.fromWindow({ kind: "ready" }, generation);
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)?.props.instance.initial).toEqual({ query: "space" }));
  expect(invoke).toHaveBeenCalledWith("dock_tool_window", { tool: "ascii", generation });
  expect(renderToStaticMarkup(main.render())).not.toContain("Tool window is closed");
});

it("restores the tab when the window closes before the draft arrived", async () => {
  const backend = fakeBackend();
  backend.sendFails = message => message.kind === "draft";
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(draftSends()).toBe(1));
  backend.closeWindow();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)?.props.instance.initial).toEqual({ query: "space" }));
});

it("ignores a late closed message of an older window", async () => {
  const backend = fakeBackend();
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  backend.fromWindow({ kind: "closed" }, "transfer-older");
  await settle();
  expect(find(main.render(), ToolDraftProvider)).toBeUndefined();
  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(backend.sent).toContainEqual({ kind: "draft", draft: asciiDraft("space") }));
  // Applied: closing the window now must not bring the tab back.
  backend.fromWindow({ kind: "draft-applied" });
  backend.closeWindow();
  await settle();
  await settle();
  expect(find(main.render(), ToolDraftProvider)).toBeUndefined();
});

it("keeps the transfer until the window applied the draft", async () => {
  const backend = fakeBackend();
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(draftSends()).toBe(1));
  // An acknowledgement of an older window does not count.
  backend.fromWindow({ kind: "draft-applied" }, "transfer-older");
  // The window rendered through its fallback and ignored the late draft.
  backend.fromWindow({ kind: "draft-ignored" });
  await settle();
  backend.closeWindow();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)?.props.instance.initial).toEqual({ query: "space" }));
});

it("docks a fallback-rendered window with the fields typed there while its transfer is pending", async () => {
  const backend = fakeBackend();
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  const generation = backend.window;
  backend.fromWindow({ kind: "dock", draft: asciiDraft("typed in window") });
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)?.props.instance.initial).toEqual({ query: "typed in window" }));
  // The transfer is gone: the "closed" of the docked window adds nothing.
  const docked = find(main.render(), ToolDraftProvider)!.props.instance;
  await settle();
  await settle();
  expect(find(main.render(), ToolDraftProvider)!.props.instance).toBe(docked);
  expect(invoke).toHaveBeenCalledWith("dock_tool_window", { tool: "ascii", generation });

  // Without a usable window draft the pending transfer draft is used.
  find(main.render(), ToolDraftProvider)!.props.instance.register("query", () => "from tab");
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  backend.fromWindow({ kind: "dock", draft: null });
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)?.props.instance.initial).toEqual({ query: "from tab" }));
});

it("sends snapshot and pending draft again on a repeated ready", async () => {
  const backend = fakeBackend();
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(draftSends()).toBe(1));
  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(draftSends()).toBe(2));
  expect(backend.sent.filter(message => message.kind === "snapshot")).toHaveLength(2);
  expect(backend.sent.filter(message => message.kind === "draft")).toEqual([
    { kind: "draft", draft: asciiDraft("space") }, { kind: "draft", draft: asciiDraft("space") },
  ]);
  backend.fromWindow({ kind: "draft-applied" });
  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(draftSends()).toBe(3));
  expect(backend.sent[backend.sent.length - 1]).toEqual({ kind: "draft", draft: null });
});

it("restores a pending transfer instead of opening the tool twice when its window is gone", async () => {
  const backend = fakeBackend();
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  // Destroyed, but its "closed" is not processed yet.
  const generation = backend.window!;
  backend.window = null;
  backend.open.mockClear();
  find(main.render(), MenuBar)!.props.onAction("ascii");
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)?.props.instance.initial).toEqual({ query: "space" }));
  expect(backend.open.mock.calls.map(([args]) => args.create)).toEqual([false]);
  const tab = find(main.render(), ToolDraftProvider)!.props.instance;
  backend.fromWindow({ kind: "closed" }, generation);
  await settle();
  await settle();
  expect(find(main.render(), ToolDraftProvider)!.props.instance).toBe(tab);
});

async function syncedAsciiWindow() {
  const backend = fakeBackend();
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(draftSends()).toBe(1));
  backend.fromWindow({ kind: "draft-applied" });
  await settle();
  return { backend, main };
}
const snapshotSends = () => vi.mocked(invoke).mock.calls.filter(([command, args]) =>
  command === "tool_window_send" && (args as { message: Message }).message.kind === "snapshot").length;

it("keeps a synced window in the broadcasts when a repeated ready fails", async () => {
  const { backend, main } = await syncedAsciiWindow();
  backend.tunnels = [{ id: "tunnel", state: "running" }];
  backend.sendFails = message => message.kind === "snapshot";
  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(renderToStaticMarkup(main.render())).toContain("Send failed"));
  backend.sendFails = () => false;
  find(main.render(), MenuBar)!.props.onAction("quit");
  await vi.waitFor(() => expect(backend.sent).toContainEqual({ kind: "closing" }));
  await vi.waitFor(() => expect(find(main.render(), SshCloseDialog)).toBeTruthy());
  find(main.render(), SshCloseDialog)!.props.onAnswer(false, false);
  await vi.waitFor(() => expect(backend.sent).toContainEqual({ kind: "reopen" }));
});

it("shows no error when a ready comes from a window that is already gone", async () => {
  const backend = fakeBackend();
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  const generation = backend.window!;
  backend.window = null;
  backend.fromWindow({ kind: "ready" }, generation);
  await vi.waitFor(() => expect(snapshotSends()).toBe(1));
  await settle();
  expect(renderToStaticMarkup(main.render())).not.toContain("Tool window is closed");
});

it("shows no error when a settings broadcast reaches a window that is already gone", async () => {
  const { backend, main } = await syncedAsciiWindow();
  const before = snapshotSends();
  backend.window = null;
  // Rerun the effects: the snapshot broadcast effect publishes to every synced window.
  main.render();
  main.mount();
  await vi.waitFor(() => expect(snapshotSends()).toBeGreaterThan(before));
  await settle();
  expect(renderToStaticMarkup(main.render())).not.toContain("Tool window is closed");
});

it("closes the app when a tool window is already gone", async () => {
  const backend = fakeBackend();
  mainWindow.destroyed = 0;
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(draftSends()).toBe(1));
  backend.fromWindow({ kind: "draft-applied" });
  await settle();
  // Destroyed, but its "closed" is not processed yet: the "closing" broadcast fails for it.
  backend.window = null;
  find(main.render(), MenuBar)!.props.onAction("quit");
  await vi.waitFor(() => expect(mainWindow.destroyed).toBe(1));
  expect(renderToStaticMarkup(main.render())).not.toContain("Tool window is closed");
});

it("keeps pending drafts when closing the app is cancelled", async () => {
  const backend = fakeBackend();
  backend.tunnels = [{ id: "tunnel", state: "running" }];
  const { main, detach } = await openAsciiTab();
  detach();
  await vi.waitFor(() => expect(find(main.render(), ToolDraftProvider)).toBeUndefined());
  find(main.render(), MenuBar)!.props.onAction("quit");
  await vi.waitFor(() => expect(find(main.render(), SshCloseDialog)).toBeTruthy());
  find(main.render(), SshCloseDialog)!.props.onAnswer(false, false);
  await vi.waitFor(() => expect(invoke).toHaveBeenLastCalledWith("set_tool_windows_closing", { closing: false }));
  await settle();
  backend.fromWindow({ kind: "ready" });
  await vi.waitFor(() => expect(backend.sent).toContainEqual({ kind: "draft", draft: asciiDraft("space") }));
});

it("renders with an empty draft after the draft timeout", async () => {
  vi.useFakeTimers();
  const backend = fakeBackend();
  backend.window = "plain";
  const standalone = mountWindow("ascii");
  await vi.advanceTimersByTimeAsync(0);
  const readies = () => vi.mocked(invoke).mock.calls.filter(([command, args]) =>
    command === "tool_window_message" && (args as { message: Message }).message.kind === "ready").length;
  expect(readies()).toBe(1);
  await vi.advanceTimersByTimeAsync(1000);
  expect(readies()).toBe(2);
  expect(renderToStaticMarkup(standalone.render())).toContain("Lädt…");
  await vi.advanceTimersByTimeAsync(2000);
  const provider = find(standalone.render(), ToolDraftProvider)!;
  expect(provider.props.instance.initial).toEqual({});
  expect(find(provider.props.children, ToolDialog)!.props.relocate).toBeTruthy();
  expect(renderToStaticMarkup(standalone.render())).toContain("Als Tab öffnen");
  expect(invoke).not.toHaveBeenCalledWith("tool_window_message", { message: { kind: "draft-applied" } });
});

/** A window that rendered through the 3 s fallback; its transfer draft has not arrived. */
async function fallbackWindow() {
  vi.useFakeTimers();
  const backend = fakeBackend();
  backend.window = "plain";
  const standalone = mountWindow("ascii");
  await vi.advanceTimersByTimeAsync(3000);
  const provider = find(standalone.render(), ToolDraftProvider)!;
  provider.props.instance.register("query", () => "typed in window");
  const windowMessages = () => vi.mocked(invoke).mock.calls
    .filter(([command]) => command === "tool_window_message")
    .map(([, args]) => (args as { message: Message }).message)
    .filter(message => message.kind !== "ready");
  const dock = () => find(find(standalone.render(), ToolDraftProvider)!.props.children, ToolDialog)!.props.relocate!.run();
  return { backend, standalone, provider, windowMessages, dock };
}

it("applies a late draft to an unedited fallback and acknowledges it", async () => {
  const { backend, standalone, provider, windowMessages } = await fallbackWindow();
  expect(provider.props.instance.edited).toBe(false);
  backend.receive!({ kind: "draft", draft: asciiDraft("late") });
  const replaced = find(standalone.render(), ToolDraftProvider)!;
  expect(replaced.props.instance).not.toBe(provider.props.instance);
  expect(replaced.key).not.toBe(provider.key);
  expect(replaced.props.instance.initial).toEqual({ query: "late" });
  expect(renderToStaticMarkup(replaced)).toContain('value="late"');
  expect(windowMessages()).toEqual([{ kind: "draft-applied" }]);
  // A repeated draft after the acknowledgement is not applied again.
  backend.receive!({ kind: "draft", draft: asciiDraft("again") });
  expect(find(standalone.render(), ToolDraftProvider)!.props.instance).toBe(replaced.props.instance);
});

it("ignores a late draft after the user edited the fallback and docks with the window fields", async () => {
  const { backend, standalone, provider, windowMessages, dock } = await fallbackWindow();
  // Stand-in for a user setter call (useToolDraft marking is covered in ToolDraftFields.test.tsx).
  provider.props.instance.markEdited!();
  backend.receive!({ kind: "draft", draft: asciiDraft("late") });
  expect(find(standalone.render(), ToolDraftProvider)!.props.instance).toBe(provider.props.instance);
  expect(renderToStaticMarkup(standalone.render())).not.toContain('value="late"');
  dock();
  await vi.advanceTimersByTimeAsync(0);
  expect(windowMessages()).toEqual([
    { kind: "draft-ignored" },
    { kind: "dock", draft: asciiDraft("typed in window") },
  ]);
});

it("docks an unedited fallback without a draft so main uses the pending one", async () => {
  const { windowMessages, dock } = await fallbackWindow();
  dock();
  await vi.advanceTimersByTimeAsync(0);
  expect(windowMessages()).toEqual([{ kind: "dock", draft: null }]);
});

it("rejects unknown and inherited tool IDs", () => {
  setLanguage("en");
  for (const tool of ["", "constructor", "unsupported"]) {
    expect(renderToStaticMarkup(<ToolWindow tool={tool} />)).toBe('<p role="alert">Unknown tool</p>');
  }
});
