import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Fragment, isValidElement, type ReactElement, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { t } from "../i18n";
import { defaultSettings } from "../lib/settings";
import type { SavedSession } from "../lib/sessions";
import { collectToolDraft, createToolDraft, normalizeToolDraft, ToolDraftProvider } from "../lib/toolDraft";
import { CertificateTool } from "./CertificateTool";
import { ToolDialog } from "./ToolDialog";
import { TunnelDialog } from "./TunnelDialog";

// No DOM in this repo's tests: a small renderer runs every component of the tree with the real
// JSX handlers, state, refs, context and (layout) effects, so draft fields register as in the app.
const hooks = vi.hoisted(() => ({
  current: null as { slots: unknown[]; index: number } | null,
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
    const cell = slot(() => ({ deps: undefined as readonly unknown[] | undefined, cleanup: undefined as unknown, mounted: false }));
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

interface Host { type: string; props: Record<string, unknown>; children: (Host | string)[] }
type Component = (props: Record<string, unknown>) => ReactNode;
const CONTEXT = Symbol.for("react.context");
const MEMO = Symbol.for("react.memo");
const FORWARD_REF = Symbol.for("react.forward_ref");

function createRoot(element: ReactElement) {
  const instances = new Map<string, { slots: unknown[]; index: number }>();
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
    const key = `${path}/${render.name}`;
    const instance = instances.get(key) ?? { slots: [], index: 0 };
    instances.set(key, instance);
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
      root.tree = visit(element, "root");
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
  vi.stubGlobal("document", { addEventListener() {}, removeEventListener() {} });
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
});

afterEach(() => {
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
