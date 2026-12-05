import { Children, isValidElement, type ReactElement, type ReactNode } from "react";
import { invoke, type Channel } from "@tauri-apps/api/core";
import { beforeEach, expect, it, vi } from "vitest";
import { t } from "../i18n";
import { normalizeSettings } from "../lib/settings";
import type { SavedSession } from "../lib/sessions";
import { defaultServerWarnDays, serverScanKey, type ServerConnection, type ServerScan, type StoreSuggestion } from "../lib/servers";
import type { SshPrompt } from "../lib/ssh";
import { ServerSection } from "./ServerSection";
import { ServerConnections } from "./ServerConnections";

const hooks = vi.hoisted(() => ({ slots: [] as unknown[], index: 0 }));
vi.mock("react", async importOriginal => ({
  ...await importOriginal<typeof import("react")>(),
  useState: (initial: unknown) => {
    const index = hooks.index++;
    const slots = hooks.slots;
    if (!(index in slots)) slots[index] = typeof initial === "function" ? initial() : initial;
    return [slots[index], (next: unknown) => {
      slots[index] = typeof next === "function" ? next(slots[index]) : next;
    }];
  },
  useRef: (initial: unknown) => {
    const index = hooks.index++;
    return hooks.slots[index] ??= { current: initial };
  },
  useEffect: (effect: () => void | (() => void), deps: unknown[]) => {
    const index = hooks.index++;
    const previous = hooks.slots[index] as { deps: unknown[]; cleanup?: () => void } | undefined;
    if (previous?.deps.every((value, i) => Object.is(value, deps[i]))) return;
    previous?.cleanup?.();
    hooks.slots[index] = { deps, cleanup: effect() };
  },
  useSyncExternalStore: (_subscribe: unknown, snapshot: () => unknown) => snapshot(),
}));
vi.mock("./useModal", () => ({ useModal: () => ({ current: null }) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

type Element = ReactElement<Record<string, unknown>>;
function find(tree: ReactNode, predicate: (element: Element) => boolean): Element | undefined {
  for (const child of Children.toArray(tree)) {
    if (!isValidElement<Record<string, unknown>>(child)) continue;
    if (predicate(child)) return child;
    const match = find(child.props.children as ReactNode, predicate);
    if (match) return match;
  }
}
function render<T>(slots: unknown[], component: () => T): T {
  hooks.slots = slots;
  hooks.index = 0;
  return component();
}
const button = (tree: ReactNode, label: string) => find(tree, node => node.type === "button" && node.props.children === label)!;
const click = (node: Element) => (node.props.onClick as () => void)();
const change = (node: Element, value: string) => (node.props.onChange as (event: unknown) => void)({ target: { value } });
const flush = async () => { await new Promise<void>(resolve => setTimeout(resolve, 0)); };

const ssh: SavedSession = {
  id: "ssh-1", name: "ssh.example.test", host: "ssh.example.test", port: 22, folder: "", user: "ops",
  kind: "ssh", auth: { type: "default" }, source: null,
};
const otherSsh = { ...ssh, id: "ssh-2", name: "other.example.test", host: "other.example.test" };
const telnet = { ...ssh, id: "telnet", kind: "telnet", host: "telnet.example.test" };
const server: ServerConnection = { id: "server-1", name: "apache.example.test", sessionId: ssh.id, sudo: true };
function harness(initialId: string | null = server.id, connection = server) {
  const dialogSlots: unknown[] = [];
  const editorSlots: unknown[] = [];
  const onUpsert = vi.fn<(connection: ServerConnection) => void>();
  const onDelete = vi.fn();
  const onSaved = vi.fn();
  const onClose = vi.fn();
  const channel = {} as Channel<SshPrompt>;
  const dialog = () => render(dialogSlots, () => ServerConnections({
    connections: [connection], sessions: [ssh, otherSsh, telnet], initialId, promptChannel: () => channel, onUpsert, onDelete, onSaved, onClose,
  }));
  const editor = () => {
    const child = find(dialog(), element => typeof element.type === "function")!;
    return render(editorSlots, () => (child.type as (props: Element["props"]) => ReactNode)(child.props));
  };
  const unmountEditor = () => {
    for (const slot of editorSlots) (slot as { cleanup?: () => void } | null)?.cleanup?.();
  };
  return { dialog, editor, unmountEditor, channel, onUpsert, onDelete, onSaved, onClose };
}

const storeSelect = (tree: ReactNode) => find(tree, node => node.type === "select"
  && !!find(node.props.children as ReactNode, option => option.type === "option" && option.props.value === "nested"))!;
const namedInput = (tree: ReactNode, name: string) => find(tree, node => node.type === "input" && node.props.name === name)!;
const submit = (form: ReactNode) => ((form as Element).props.onSubmit as (event: unknown) => void)({ preventDefault: vi.fn() });
const roots = { schemeFolder: "/etc/apache2/ssl.crt", keyFolder: "/etc/apache2/ssl.key", csrFolder: "/etc/apache2/ssl.csr" };

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(invoke).mockResolvedValue(undefined);
});

it("checks the active SSH session and stores the sudo password only through the keyring command", async () => {
  vi.mocked(invoke).mockResolvedValue(true);
  const { editor, onUpsert, onSaved } = harness();
  const select = find(editor(), node => node.type === "select")!;
  expect(find(select, node => node.type === "option" && node.props.value === telnet.id)).toBeUndefined();
  await flush();
  expect(invoke).toHaveBeenCalledWith("server_certs_has_password", { id: server.id, sessionId: ssh.id });
  change(select, otherSsh.id);
  editor();
  await flush();
  expect(invoke).toHaveBeenCalledWith("server_certs_has_password", { id: server.id, sessionId: otherSsh.id });

  const form = editor() as Element;
  const inputRef = find(form, element => element.type === "input" && element.props.type === "password")!.props.ref as { current: { value: string } };
  const secret = "example keyring secret";
  inputRef.current = { value: secret };
  (form.props.onSubmit as (event: unknown) => void)({ preventDefault: vi.fn() });
  expect(invoke).toHaveBeenCalledWith("server_certs_set_password", { id: server.id, sessionId: otherSsh.id, password: secret });
  await flush();
  expect(inputRef.current.value).toBe("");
  const connection = { ...server, sessionId: otherSsh.id, warnDays: 30, schemeFolder: undefined };
  expect(onUpsert).toHaveBeenCalledExactlyOnceWith(connection);
  expect(onSaved).toHaveBeenCalledExactlyOnceWith(server.id);
  expect(JSON.stringify(normalizeSettings({ serverConnections: [onUpsert.mock.calls[0][0]] }))).not.toContain(secret);
});

it("labels the scheme folder example as a placeholder and describes it with a hint", () => {
  const { editor } = harness();
  expect(storeSelect(editor()).props.value).toBe("none");
  change(storeSelect(editor()), "flat");
  const input = find(editor(), node => node.type === "input" && node.props["aria-describedby"] === "server-scheme-folder-hint")!;
  expect(input.props.placeholder).toBe(t("server.schemeFolder.placeholder"));
  expect(input.props.value).toBe("");
  expect(find(editor(), node => node.props.id === "server-scheme-folder-hint")!.props.children).toBe(t("server.schemeFolder.hint"));
});

it("prefills the nested roots and passes the saved folders to the scan", async () => {
  const { editor, onUpsert } = harness(server.id, { ...server, schemeFolder: "/etc/apache2/cer" });
  expect(storeSelect(editor()).props.value).toBe("flat");
  change(storeSelect(editor()), "nested");
  for (const [field, path] of Object.entries(roots)) {
    expect(namedInput(editor(), field).props).toMatchObject({ value: path, placeholder: path });
  }
  change(namedInput(editor(), "schemeFolder"), "");
  submit(editor());
  expect(onUpsert).not.toHaveBeenCalled();
  expect(JSON.stringify(editor())).toContain(t("server.store.required"));
  change(namedInput(editor(), "schemeFolder"), roots.schemeFolder);
  change(namedInput(editor(), "csrFolder"), "relative");
  submit(editor());
  expect(onUpsert).not.toHaveBeenCalled();
  expect(JSON.stringify(editor())).toContain(t("server.validation.folder"));
  change(namedInput(editor(), "csrFolder"), roots.csrFolder);
  submit(editor());
  await flush();
  const saved = onUpsert.mock.calls[0][0];
  expect(saved).toEqual({ ...server, ...roots, layout: "nested", warnDays: 30 });
  const channel = {} as Channel<SshPrompt>;
  render([], () => ServerSection({
    connection: saved, scanKey: serverScanKey(saved, 0, [ssh]), active: true, paused: false, query: "", onlyProblems: false,
    onSnapshot: vi.fn(), promptChannel: () => channel, onEdit: vi.fn(),
  }));
  await flush();
  expect(invoke).toHaveBeenCalledWith("server_certs_scan", { server: saved, onPrompt: channel });
});

it.each(["flat", "none"])("drops the nested roots when saving the %s store", async store => {
  const { editor, onUpsert } = harness(server.id, { ...server, ...roots, layout: "nested" });
  change(storeSelect(editor()), store);
  const folder = "/etc/apache2/cer";
  if (store === "flat") change(find(editor(), node => node.props["aria-describedby"] === "server-scheme-folder-hint")!, folder);
  submit(editor());
  await flush();
  expect(onUpsert.mock.calls[0][0]).toStrictEqual({
    ...server, schemeFolder: store === "flat" ? folder : undefined, warnDays: 30,
  });
});

it("rejects passwords with line breaks or NUL and keeps the field", async () => {
  const { editor, onUpsert } = harness();
  await flush();
  for (const secret of ["line\nbreak", "carriage\rreturn", "nul\0byte"]) {
    vi.mocked(invoke).mockClear();
    const form = editor() as Element;
    const inputRef = find(form, element => element.type === "input" && element.props.type === "password")!.props.ref as { current: { value: string } };
    inputRef.current = { value: secret };
    (form.props.onSubmit as (event: unknown) => void)({ preventDefault: vi.fn() });
    await flush();
    expect(invoke).not.toHaveBeenCalledWith("server_certs_set_password", expect.anything());
    expect(inputRef.current.value).toBe(secret);
    expect(JSON.stringify(editor())).toContain(t("server.password.invalid"));
  }
  expect(onUpsert).not.toHaveBeenCalled();
});

it("deletes the stored password when sudo is switched off", async () => {
  vi.mocked(invoke).mockResolvedValue(true);
  const { editor, onUpsert } = harness();
  await flush();
  const checkbox = find(editor(), node => node.type === "input" && node.props.type === "checkbox")!;
  (checkbox.props.onChange as (event: unknown) => void)({ target: { checked: false } });
  vi.mocked(invoke).mockClear();
  const form = editor() as Element;
  (form.props.onSubmit as (event: unknown) => void)({ preventDefault: vi.fn() });
  await flush();
  expect(vi.mocked(invoke).mock.calls).toEqual([
    ["server_certs_disconnect", { id: server.id }],
    ["server_certs_delete_password", { id: server.id }],
  ]);
  expect(onUpsert).toHaveBeenCalledExactlyOnceWith({ ...server, sudo: false, warnDays: 30, schemeFolder: undefined });
});

it("deletes the bound password and requests a fresh scan without saving a password in settings", async () => {
  vi.mocked(invoke).mockResolvedValue(true);
  const { editor, onUpsert, onSaved } = harness();
  editor();
  await flush();
  const deletePassword = button(editor(), t("server.password.delete"));
  expect(deletePassword.props.disabled).toBe(false);
  click(deletePassword);
  await flush();
  expect(invoke).toHaveBeenCalledWith("server_certs_delete_password", { id: server.id });
  expect(button(editor(), t("server.password.delete")).props.disabled).toBe(true);
  expect(onSaved).toHaveBeenCalledExactlyOnceWith(server.id);
  expect(onUpsert).not.toHaveBeenCalled();
});

it("disconnects and deletes the stored password before removing a connection", async () => {
  const { dialog, onDelete } = harness(null);
  click(button(dialog(), t("common.delete")));
  const confirm = find(dialog(), node => node.type === "button" && node.props.children === t("common.delete") && node.props.disabled === false)!;
  click(confirm);
  await flush();
  expect(vi.mocked(invoke).mock.calls).toEqual([
    ["server_certs_disconnect", { id: server.id }],
    ["server_certs_delete_password", { id: server.id }],
  ]);
  expect(onDelete).toHaveBeenCalledExactlyOnceWith(server.id);
});

it("removes a connection even when the keyring fails and shows the error", async () => {
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "server_certs_delete_password") throw "SERVER_CERTS_UNAVAILABLE";
  });
  const { dialog, onDelete } = harness(null);
  click(button(dialog(), t("common.delete")));
  const confirm = find(dialog(), node => node.type === "button" && node.props.children === t("common.delete") && node.props.disabled === false)!;
  click(confirm);
  await flush();
  expect(onDelete).toHaveBeenCalledExactlyOnceWith(server.id);
  expect(JSON.stringify(dialog())).toContain(t("error.SERVER_CERTS_UNAVAILABLE"));
});

it("waits for the disconnect and only scans the latest SSH route", async () => {
  function deferred<T>() {
    let resolve!: (value: T) => void;
    const promise = new Promise<T>(done => { resolve = done; });
    return { promise, resolve };
  }
  const oldScan = deferred<ServerScan>();
  const disconnect = deferred<void>();
  const newScan = deferred<ServerScan>();
  const snapshot: ServerScan = {
    serverId: server.id, scannedAt: 1_800_000_000, status: "apacheNotFound", apacheFound: false, serverRoot: null,
    sudoStatus: "notNeeded", vhosts: [], folders: [], domains: [], warnings: [], skipped: 0,
  };
  vi.mocked(invoke).mockReturnValueOnce(oldScan.promise).mockReturnValueOnce(disconnect.promise)
    .mockReturnValueOnce(newScan.promise);
  const slots: unknown[] = [];
  const onSnapshot = vi.fn();
  const view = (sessions: SavedSession[]) => render(slots, () => ServerSection({
    connection: server, scanKey: serverScanKey(server, 0, sessions), active: true, paused: false, query: "", onlyProblems: false,
    onSnapshot, promptChannel: () => ({}) as Channel<SshPrompt>, onEdit: vi.fn(),
  }));
  const target = { ...ssh, jumpSessionId: otherSsh.id };
  view([target, otherSsh]);
  await flush();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("server_certs_scan", expect.anything());

  const editedTarget = { ...target, host: "edited.example.test" };
  view([editedTarget, otherSsh]);
  await flush();
  const latest = [editedTarget, { ...otherSsh, port: 2222 }];
  view(latest);
  oldScan.resolve(snapshot);
  await flush();
  expect(vi.mocked(invoke).mock.calls.map(([command]) => command)).toEqual([
    "server_certs_scan", "server_certs_disconnect",
  ]);
  expect(onSnapshot).not.toHaveBeenCalledWith(snapshot);

  disconnect.resolve();
  await flush();
  expect(vi.mocked(invoke).mock.calls.map(([command]) => command)).toEqual([
    "server_certs_scan", "server_certs_disconnect", "server_certs_scan",
  ]);
  expect(view(latest).props.state).toEqual({ kind: "loading" });

  newScan.resolve(snapshot);
  await flush();
  expect(onSnapshot).toHaveBeenLastCalledWith(snapshot);
  expect(view(latest).props.state).toEqual({ kind: "data", scan: snapshot });
});

it("scans on activation and refresh, passes the SSH channel, and disconnects on unmount", async () => {
  const snapshot: ServerScan = {
    serverId: server.id, scannedAt: 1_800_000_000, status: "apacheNotFound", apacheFound: false, serverRoot: null,
    sudoStatus: "notNeeded", vhosts: [], folders: [], domains: [], warnings: [], skipped: 0,
  };
  vi.mocked(invoke).mockResolvedValue(snapshot);
  const channel = {} as Channel<SshPrompt>;
  const promptChannel = vi.fn(() => channel);
  const onSnapshot = vi.fn();
  const onEdit = vi.fn();
  const slots: unknown[] = [];
  const view = (active: boolean) => render(slots, () => ServerSection({
    connection: server, scanKey: "0", active, paused: false, query: "", onlyProblems: false,
    onSnapshot, promptChannel, onEdit,
  }));
  view(false);
  await flush();
  expect(invoke).not.toHaveBeenCalled();
  view(true);
  await flush();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("server_certs_scan", { server, onPrompt: channel });
  expect(onSnapshot).toHaveBeenLastCalledWith(snapshot);
  await flush();
  expect(promptChannel).toHaveBeenCalledOnce();

  (view(true).props.onRefresh as () => void)();
  await flush();
  expect(invoke).toHaveBeenCalledTimes(2);
  for (const slot of slots) (slot as { cleanup?: () => void } | null)?.cleanup?.();
  await flush();
  expect(invoke).toHaveBeenLastCalledWith("server_certs_disconnect", { id: server.id });
});

const suggestion: StoreSuggestion = {
  status: "ok", sudoStatus: "notNeeded", layout: "nested",
  schemeFolder: "/srv/a.example.test/ssl.crt", keyFolder: "/srv/a.example.test/ssl.key", csrFolder: null,
  matched: 8, total: 10, reason: null, warnings: [],
};
const detectButton = (tree: ReactNode) => button(tree, t("server.detect.start"));
function proposal(tree: ReactNode) {
  const node = find(tree, element => typeof element.type === "function" && "suggestion" in element.props)!;
  return (node.type as (props: Element["props"]) => ReactNode)(node.props);
}

it("enables detection with a saved SSH session even when store and warning fields are invalid", async () => {
  const { editor, channel } = harness(server.id, {
    ...server, sessionId: "", ...roots, schemeFolder: undefined, layout: "nested", warnDays: 0,
  });
  expect(detectButton(editor()).props.disabled).toBe(true);
  change(find(editor(), node => node.type === "select")!, otherSsh.id);
  expect(namedInput(editor(), "schemeFolder").props.value).toBe("");
  const sudo = find(editor(), node => node.type === "input" && node.props.type === "checkbox")!;
  (sudo.props.onChange as (event: unknown) => void)({ target: { checked: false } });
  vi.mocked(invoke).mockResolvedValue(suggestion);
  expect(detectButton(editor()).props.disabled).toBe(false);
  click(detectButton(editor()));
  expect(invoke).toHaveBeenCalledWith("server_certs_detect_store", {
    server: { ...server, sessionId: otherSsh.id, sudo: false, warnDays: defaultServerWarnDays },
    onPrompt: channel,
    run: expect.any(Number),
  });
  await flush();
});

it("renders a nested proposal and applies the roots to the draft only", async () => {
  const { editor, onUpsert } = harness(server.id, { ...server, ...roots, layout: "nested" });
  vi.mocked(invoke).mockResolvedValue(suggestion);
  click(detectButton(editor()));
  await flush();
  const panel = proposal(editor());
  expect(JSON.stringify(panel)).toContain(t("server.detect.summary", { layout: t("server.detect.nested"), matched: 8, total: 10 }));
  expect(JSON.stringify(panel)).toContain(suggestion.schemeFolder);
  expect(JSON.stringify(panel)).toContain(suggestion.keyFolder);
  expect(JSON.stringify(panel)).toContain(t("server.detect.noCsr"));

  click(button(panel, t("server.detect.apply")));
  expect(storeSelect(editor()).props.value).toBe("nested");
  expect(namedInput(editor(), "schemeFolder").props.value).toBe(suggestion.schemeFolder);
  expect(namedInput(editor(), "keyFolder").props.value).toBe(suggestion.keyFolder);
  expect(namedInput(editor(), "csrFolder").props.value).toBe(roots.csrFolder);
  expect(onUpsert).not.toHaveBeenCalled();
});

it("keeps both entered folders when a nested proposal has no key or CSR root", async () => {
  const { editor } = harness(server.id, { ...server, ...roots, layout: "nested" });
  vi.mocked(invoke).mockResolvedValue({ ...suggestion, keyFolder: null, csrFolder: null });
  click(detectButton(editor()));
  await flush();
  click(button(proposal(editor()), t("server.detect.apply")));
  expect(namedInput(editor(), "keyFolder").props.value).toBe(roots.keyFolder);
  expect(namedInput(editor(), "csrFolder").props.value).toBe(roots.csrFolder);
});

it("uses the warning notice class when detection reports warnings", async () => {
  const { editor } = harness();
  vi.mocked(invoke).mockResolvedValue({ ...suggestion, warnings: ["SERVER_CERTS_TIMEOUT"] });
  click(detectButton(editor()));
  await flush();
  expect((proposal(editor()) as Element).props.className).toContain("cert-notice-warn");
});

it("renders a flat proposal and preserves the draft when discarded", async () => {
  const { editor, onUpsert } = harness(server.id, { ...server, ...roots, layout: "nested" });
  vi.mocked(invoke).mockResolvedValue({ ...suggestion, layout: "flat", keyFolder: null });
  click(detectButton(editor()));
  await flush();
  const panel = proposal(editor());
  expect(JSON.stringify(panel)).toContain(t("server.detect.flat"));
  expect(JSON.stringify(panel)).not.toContain(t("server.detect.noCsr"));
  expect(JSON.stringify(panel)).toContain(t("server.detect.sharedKeys"));
  click(button(panel, t("server.detect.discard")));
  expect(storeSelect(editor()).props.value).toBe("nested");
  for (const [field, path] of Object.entries(roots)) expect(namedInput(editor(), field).props.value).toBe(path);
  expect(onUpsert).not.toHaveBeenCalled();
});

it.each(["noTlsVhosts", "noPattern"] as const)("renders %s without an Apply action", async reason => {
  const { editor } = harness();
  vi.mocked(invoke).mockResolvedValue({ ...suggestion, layout: "none", schemeFolder: null, keyFolder: null, matched: 0, reason });
  click(detectButton(editor()));
  await flush();
  const panel = proposal(editor());
  expect(JSON.stringify(panel)).toContain(t(`server.detect.${reason}`));
  expect(button(panel, t("server.detect.apply"))).toBeUndefined();
});

it("shows the translated detection error", async () => {
  const { editor } = harness();
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "server_certs_detect_store") throw "SERVER_CERTS_CANCELLED";
  });
  click(detectButton(editor()));
  await flush();
  expect(find(editor(), node => node.props.role === "alert")?.props.children).toBe(t("error.SERVER_CERTS_CANCELLED"));
});

it("cancels only the running detection when the dialog editor closes", async () => {
  const { dialog, editor, unmountEditor, onUpsert } = harness();
  let resolve!: (value: StoreSuggestion) => void;
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "server_certs_detect_store") return new Promise<StoreSuggestion>(done => { resolve = done; });
  });
  click(detectButton(editor()));
  expect(detectButton(editor()).props.disabled).toBe(true);
  const status = find(proposal(editor()), node => node.props.role === "status")!;
  expect(status.props["aria-live"]).toBe("polite");
  expect(status.props.children).toBe(t("server.detect.running"));
  const [, args] = vi.mocked(invoke).mock.calls.find(([command]) => command === "server_certs_detect_store")!;
  (dialog().props.onCancel as (event: unknown) => void)({ preventDefault: vi.fn(), stopPropagation: vi.fn() });
  expect(find(dialog(), node => typeof node.type === "function")).toBeUndefined();
  unmountEditor();
  const run = args && "run" in args ? args.run : undefined;
  expect(run).toEqual(expect.any(Number));
  expect(invoke).toHaveBeenCalledWith("server_certs_cancel_detect", { id: server.id, run });
  expect(vi.mocked(invoke).mock.calls.some(([command]) => command === "server_certs_disconnect")).toBe(false);
  resolve(suggestion);
  await flush();
  expect(onUpsert).not.toHaveBeenCalled();
});

it.each([
  ["apacheNotFound", "off", "server.apache.missing"],
  ["dumpUnavailable", "passwordMissing", "error.SERVER_CERTS_DUMP_UNAVAILABLE"],
] as const)("shows the existing message for %s", async (status, sudoStatus, text) => {
  const { editor } = harness();
  vi.mocked(invoke).mockResolvedValue({
    ...suggestion, status, sudoStatus, layout: "none", schemeFolder: null, keyFolder: null, matched: 0, total: 0,
  });
  click(detectButton(editor()));
  await flush();
  const panel = proposal(editor());
  expect(JSON.stringify(panel)).toContain(t(text));
  if (sudoStatus === "passwordMissing") {
    expect(JSON.stringify(panel)).toContain(t("server.sudo.passwordMissing"));
    expect((panel as Element).props.className).toContain("cert-notice-warn");
  }
  expect(button(panel, t("server.detect.apply"))).toBeUndefined();
});
