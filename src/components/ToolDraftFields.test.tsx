import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Fragment, isValidElement, type ReactElement, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { setLanguage, t } from "../i18n";
import { defaultSettings } from "../lib/settings";
import type { SavedSession } from "../lib/sessions";
import { collectToolDraft, createToolDraft, normalizeToolDraft, ToolDraftProvider } from "../lib/toolDraft";
import { CertificateTool } from "./CertificateTool";
import { ToolDialog } from "./ToolDialog";
import { ToolWindow } from "./ToolWindow";
import { TunnelDialog } from "./TunnelDialog";

// No DOM in this repo's tests: a small renderer runs every component of the tree with the real
// JSX handlers, state, refs, context and (layout) effects, so draft fields register as in the app.
const hooks = vi.hoisted(() => ({
  current: null as { slots: unknown[]; index: number; cleanups: { cleanup: unknown }[] } | null,
  contexts: new Map<unknown, unknown>(),
  effects: [] as (() => void)[],
  layoutEffects: [] as (() => void)[],
  ids: 0,
}));

vi.mock("react", async importOriginal => {
  const react = await importOriginal<typeof import("react")>();
  const slot = <T,>(create: () => T): T => {
    const current = hooks.current!;
    const index = current.index++;
    if (!(index in current.slots)) current.slots[index] = create();
    return current.slots[index] as T;
  };
  const changed = (previous: readonly unknown[] | undefined, next: readonly unknown[] | undefined) =>
    !previous || !next || next.length !== previous.length || next.some((value, index) => !Object.is(value, previous[index]));
  const effect = (queue: (() => void)[]) => (run: () => unknown, deps?: readonly unknown[]) => {
    const owner = hooks.current!;
    const cell = slot(() => {
      const created = { deps: undefined as readonly unknown[] | undefined, cleanup: undefined as unknown, mounted: false };
      owner.cleanups.push(created);
      return created;
    });
    if (cell.mounted && !changed(cell.deps, deps)) return;
    cell.mounted = true;
    cell.deps = deps;
    queue.push(() => {
      if (typeof cell.cleanup === "function") cell.cleanup();
      cell.cleanup = run();
    });
  };
  const memo = (compute: () => unknown, deps?: readonly unknown[]) => {
    const cell = slot(() => ({ deps: undefined as readonly unknown[] | undefined, value: undefined as unknown, ready: false }));
    if (!cell.ready || changed(cell.deps, deps)) { cell.value = compute(); cell.deps = deps; cell.ready = true; }
    return cell.value;
  };
  const active = <A extends unknown[], R>(mocked: (...args: A) => R, real: (...args: A) => R) =>
    (...args: A) => hooks.current ? mocked(...args) : real(...args);
  return {
    ...react,
    useState: active((initial: unknown) => {
      const cell = slot(() => ({ value: typeof initial === "function" ? (initial as () => unknown)() : initial }));
      return [cell.value, (next: unknown) => { cell.value = typeof next === "function" ? (next as (value: unknown) => unknown)(cell.value) : next; }];
    }, react.useState as (initial: unknown) => unknown),
    useRef: active((initial: unknown) => slot(() => ({ current: initial })), react.useRef as (initial: unknown) => unknown),
    useEffect: active(effect(hooks.effects), react.useEffect as (run: () => unknown, deps?: readonly unknown[]) => void),
    useLayoutEffect: active(effect(hooks.layoutEffects), react.useLayoutEffect as (run: () => unknown, deps?: readonly unknown[]) => void),
    useMemo: active(memo, react.useMemo as typeof memo),
    useCallback: active((callback: unknown, deps?: readonly unknown[]) => memo(() => callback, deps), react.useCallback as (callback: unknown, deps?: readonly unknown[]) => unknown),
    useContext: active((context: { _currentValue: unknown }) => hooks.contexts.has(context) ? hooks.contexts.get(context) : context._currentValue,
      react.useContext as unknown as (context: { _currentValue: unknown }) => unknown),
    useId: active(() => slot(() => `id-${++hooks.ids}`), react.useId),
    useImperativeHandle: active(() => undefined, react.useImperativeHandle as () => undefined),
    useSyncExternalStore: (_subscribe: unknown, snapshot: () => unknown) => snapshot(),
  };
});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  Channel: class { constructor(public onmessage?: (message: unknown) => void) {} },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));
vi.mock("@tauri-apps/api/path", () => ({ join: async (...parts: string[]) => parts.join("/") }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "tool-keygen", setTitle: async () => undefined }) }));
// Window chrome of ToolWindow that needs a real DOM or webview.
vi.mock("../lib/designs", async importOriginal => ({ ...await importOriginal<typeof import("../lib/designs")>(), applyDesign: () => undefined }));
vi.mock("../lib/uiScale", async importOriginal => ({ ...await importOriginal<typeof import("../lib/uiScale")>(), uiScaler: { apply: async () => undefined } }));
vi.mock("../lib/iconSets", async importOriginal => ({ ...await importOriginal<typeof import("../lib/iconSets")>(), activateIconSet: async () => undefined }));
vi.mock("../lib/settings", async importOriginal => {
  const settings = await importOriginal<typeof import("../lib/settings")>();
  return { ...settings, loadSettings: () => settings.defaultSettings };
});

interface Host { type: string; props: Record<string, unknown>; children: (Host | string)[] }
type Component = (props: Record<string, unknown>) => ReactNode;
const CONTEXT = Symbol.for("react.context");
const MEMO = Symbol.for("react.memo");
const FORWARD_REF = Symbol.for("react.forward_ref");

function createRoot(element: ReactElement) {
  const instances = new Map<string, NonNullable<typeof hooks.current>>();
  let visited = new Set<string>();
  const visit = (node: ReactNode, path: string): (Host | string)[] => {
    if (node === null || node === undefined || typeof node === "boolean") return [];
    if (typeof node === "string" || typeof node === "number") return [String(node)];
    if (Array.isArray(node)) return node.flatMap((child, index) => visit(child as ReactNode, `${path}[${(child as ReactElement)?.key ?? index}]`));
    if (!isValidElement<Record<string, unknown>>(node)) return [];
    let type = node.type as unknown;
    const props = node.props;
    if (type === Fragment) return visit(props.children as ReactNode, `${path}/#`);
    if (typeof type === "string") {
      const { children, ...rest } = props;
      return [{ type, props: rest, children: visit(children as ReactNode, `${path}/${type}`) }];
    }
    const tagged = type as { $$typeof?: symbol; type?: unknown; render?: Component };
    if (tagged.$$typeof === CONTEXT) {
      const had = hooks.contexts.has(type);
      const previous = hooks.contexts.get(type);
      hooks.contexts.set(type, props.value);
      try { return visit(props.children as ReactNode, `${path}/ctx`); }
      finally { if (had) hooks.contexts.set(type, previous); else hooks.contexts.delete(type); }
    }
    if (tagged.$$typeof === MEMO) type = tagged.type;
    const render: Component = (type as { $$typeof?: symbol }).$$typeof === FORWARD_REF ? (type as { render: Component }).render : type as Component;
    // A changed key yields a new path: the old instance unmounts, a new one mounts.
    const key = `${path}/${node.key ?? ""}:${render.name}`;
    const instance = instances.get(key) ?? { slots: [], index: 0, cleanups: [] };
    instances.set(key, instance);
    visited.add(key);
    instance.index = 0;
    hooks.current = instance;
    let output: ReactNode;
    try { output = render(props); }
    finally { hooks.current = null; }
    return visit(output, key);
  };
  const root = {
    tree: [] as (Host | string)[],
    render() {
      visited = new Set();
      root.tree = visit(element, "root");
      for (const [key, instance] of instances) {
        if (visited.has(key)) continue;
        instances.delete(key);
        for (const cell of instance.cleanups) if (typeof cell.cleanup === "function") cell.cleanup();
      }
      for (const queue of [hooks.layoutEffects, hooks.effects]) for (const run of queue.splice(0)) run();
      return root;
    },
    async settle() {
      for (let round = 0; round < 3; round++) {
        await new Promise(resolve => setTimeout(resolve, 0));
        root.render();
      }
      return root;
    },
    find(predicate: (host: Host) => boolean) {
      const search = (nodes: (Host | string)[]): Host | undefined => {
        for (const node of nodes) {
          if (typeof node === "string") continue;
          if (predicate(node)) return node;
          const match = search(node.children);
          if (match) return match;
        }
      };
      return search(root.tree);
    },
    text: (host: Host): string => host.children.map(child => typeof child === "string" ? child : root.text(child)).join(""),
  };
  return root.render();
}

const type = (input: Host | undefined, value: string) =>
  (input!.props.onChange as (event: unknown) => void)({ target: { value }, currentTarget: { value } });
const toggle = (input: Host | undefined, checked: boolean) =>
  (input!.props.onChange as (event: unknown) => void)({ target: { checked }, currentTarget: { checked } });

beforeEach(() => {
  vi.stubGlobal("window", { innerWidth: 1200, addEventListener() {}, removeEventListener() {} });
  vi.stubGlobal("document", { addEventListener() {}, removeEventListener() {}, documentElement: { lang: "" } });
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
});

afterEach(() => {
  vi.useRealTimers();
  setLanguage("de");
  hooks.contexts.clear();
  hooks.effects.length = 0;
  hooks.layoutEffects.length = 0;
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

it("collects what was typed into the ASCII search field", () => {
  const draft = createToolDraft();
  const root = createRoot(<ToolDraftProvider instance={draft}><ToolDialog kind="ascii" /></ToolDraftProvider>);
  expect(draft.edited).toBe(false);
  type(root.find(host => host.type === "input" && host.props["aria-label"] === t("ascii.search.label")), "space");
  root.render();
  expect(root.find(host => host.type === "input" && host.props["aria-label"] === t("ascii.search.label"))!.props.value).toBe("space");
  expect(collectToolDraft("ascii", draft)?.fields).toEqual({ query: "space", extended: false });
  // Typing is a user edit; it decides whether a tool window keeps its own fields.
  expect(draft.edited).toBe(true);
});

it("keeps a restored key comment when key generation starts and collects a typed one", async () => {
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "platform") return "linux";
    if (command === "keygen_begin") return { id: 7, comment: "user@host", directory: "/home/user/.ssh" };
    return new Promise(() => {});
  });
  const commentField = (root: ReturnType<typeof createRoot>) =>
    root.find(host => host.type === "input" && host.props.maxLength === 1024);

  const restored = createToolDraft({ comment: "work laptop" });
  const root = createRoot(<ToolDraftProvider instance={restored}><ToolDialog kind="keygen" /></ToolDraftProvider>);
  await root.settle();
  expect(invoke).toHaveBeenCalledWith("keygen_begin");
  expect(commentField(root)!.props.value).toBe("work laptop");
  expect(restored.edited).toBe(false);
  expect(collectToolDraft("keygen", restored)?.fields).toEqual({ kind: "ed25519", bits: 3072, comment: "work laptop" });
  type(commentField(root), "deploy key");
  root.render();
  expect(collectToolDraft("keygen", restored)?.fields.comment).toBe("deploy key");
  expect(restored.edited).toBe(true);

  // Without a restored comment the suggestion from keygen_begin fills the field.
  const fresh = createToolDraft();
  const other = createRoot(<ToolDraftProvider instance={fresh}><ToolDialog kind="keygen" /></ToolDraftProvider>);
  await other.settle();
  expect(collectToolDraft("keygen", fresh)?.fields.comment).toBe("user@host");
  // The backend suggestion is restored programmatically, not edited.
  expect(fresh.edited).toBe(false);
});

it("opens the restored certificate view source again", async () => {
  const draft = createToolDraft(normalizeToolDraft("certificates", {
    version: 1, tool: "certificates", fields: { tab: "view", "view.source": { kind: "file", path: "/restored.pem" } },
  })!.fields);
  const root = createRoot(<ToolDraftProvider instance={draft}>
    <CertificateTool settings={defaultSettings} onSettingsChange={() => undefined} />
  </ToolDraftProvider>);
  await root.settle();
  expect(invoke).toHaveBeenCalledWith("cert_view_file", { path: "/restored.pem", password: null });
  // Reopening the restored source sets the same value again: no edit.
  expect(draft.edited).toBe(false);
  expect(collectToolDraft("certificates", draft)?.fields).toEqual(expect.objectContaining({
    tab: "view", "view.source": { kind: "file", path: "/restored.pem" },
  }));
});

it("asks again before saving a restored tunnel editor with a public bind address", async () => {
  const session = { id: "s1", kind: "ssh", name: "Server", folder: "", host: "example.test", port: 22, user: "admin" } as SavedSession;
  const editing = {
    id: "t1", name: "Public", kind: "local", session_id: "s1", bind_address: "0.0.0.0", bind_port: 8080,
    target_host: "localhost", target_port: 80, autostart: false, reconnect: false, allow_public: true,
  };
  const restored = normalizeToolDraft("tunnels", { version: 1, tool: "tunnels", fields: { editing } })!;
  expect(restored.fields.editing).toEqual({ ...editing, allow_public: false });
  vi.mocked(invoke).mockResolvedValue(undefined);
  const draft = createToolDraft(restored.fields);
  const root = createRoot(<ToolDraftProvider instance={draft}>
    <TunnelDialog sessions={[session]} tunnels={[]} statuses={[]} reload={async () => undefined} start={async () => undefined} />
  </ToolDraftProvider>);
  const save = () => root.find(host => host.type === "button" && host.props.type === "submit")!;
  const submit = () => (root.find(host => host.type === "form")!.props.onSubmit as (event: unknown) => void)({ preventDefault() {} });
  expect(save().props.disabled).toBe(true);
  expect(root.find(host => host.props.role === "status" && root.text(host) === t("tunnel.validate.public"))).toBeTruthy();
  submit();
  await root.settle();
  expect(invoke).not.toHaveBeenCalledWith("tunnel_save", expect.anything());

  const warning = root.find(host => host.props.className === "tunnel-warning")!;
  const consent = createRoot(<></>);
  consent.tree = warning.children;
  toggle(consent.find(host => host.type === "input" && host.props.type === "checkbox"), true);
  root.render();
  expect(save().props.disabled).toBe(false);
  submit();
  await root.settle();
  expect(invoke).toHaveBeenCalledWith("tunnel_save", { tunnel: { ...editing, allow_public: true }, publicConfirmed: true });
});

/** A keygen tool window that rendered through the 3 s fallback; its transfer draft has not arrived. */
async function fallbackKeygenWindow() {
  vi.useFakeTimers();
  let channel!: (message: unknown) => void;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    switch (command) {
      case "tool_window_subscribe": channel = (args as { channel: { onmessage: (message: unknown) => void } }).channel.onmessage; return;
      case "tool_window_message": return;
      case "platform": return "linux";
      case "keygen_begin": return { id: 7, comment: "user@host", directory: "/home/user/.ssh" };
      case "keygen_generate": return { public_key: "ssh-ed25519 AAAAgenerated user@host", fingerprint: "SHA256:generated" };
      case "keygen_close": return;
      default: return new Promise(() => {});
    }
  });
  const root = createRoot(<ToolWindow tool="keygen" />);
  const advance = async (ms: number) => {
    for (let round = 0; round < 3; round++) { await vi.advanceTimersByTimeAsync(round ? 0 : ms); root.render(); }
  };
  await advance(3000);
  expect(root.find(host => host.type === "button" && root.text(host) === t("keygen.generate"))).toBeTruthy();
  const windowMessages = () => vi.mocked(invoke).mock.calls
    .filter(([command]) => command === "tool_window_message")
    .map(([, args]) => (args as { message: { kind: string } }).message.kind)
    .filter(kind => kind !== "ready");
  const lateDraft = async () => {
    channel({ kind: "draft", draft: { version: 1, tool: "keygen", fields: { comment: "late comment" } } });
    await advance(0);
  };
  return { root, advance, windowMessages, lateDraft };
}

it("keeps a generated key when a late draft reaches a window the user interacted with", async () => {
  const { root, advance, windowMessages, lateDraft } = await fallbackKeygenWindow();
  const main = () => root.find(host => host.type === "main" && host.props.className === "tool-window")!;
  // Same path as a real click: the capture handler on the window root.
  (main().props.onPointerDownCapture as () => void)();
  (root.find(host => host.type === "button" && root.text(host) === t("keygen.generate"))!.props.onClick as () => void)();
  await advance(0);
  expect(invoke).toHaveBeenCalledWith("keygen_generate", expect.objectContaining({ id: 7 }));
  const publicKey = () => root.find(host => host.type === "textarea")?.props.value;
  expect(publicKey()).toBe("ssh-ed25519 AAAAgenerated user@host");

  await lateDraft();
  expect(publicKey()).toBe("ssh-ed25519 AAAAgenerated user@host");
  expect(invoke).not.toHaveBeenCalledWith("keygen_close", expect.anything());
  expect(windowMessages()).toEqual(["draft-ignored"]);
  vi.useRealTimers();
});

it("applies a late draft to an untouched fallback window", async () => {
  const { root, windowMessages, lateDraft } = await fallbackKeygenWindow();
  await lateDraft();
  // The remount closes the unused key session of the fallback and opens a new one.
  expect(invoke).toHaveBeenCalledWith("keygen_close", { id: 7 });
  expect(root.find(host => host.type === "input" && host.props.maxLength === 1024)!.props.value).toBe("late comment");
  expect(windowMessages()).toEqual(["draft-applied"]);
  vi.useRealTimers();
});
