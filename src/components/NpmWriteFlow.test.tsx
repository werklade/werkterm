import { Children, isValidElement, type ReactElement, type ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { defaultOverviewView } from "../lib/certProject";
import { listStore, type StoreEntry } from "../lib/certs";
import { writeNpmCertificate, type NpmConnection, type NpmSnapshot, type NpmWriteResult } from "../lib/npm";
import { CertificateOverview, EntryCard, OverviewResults } from "./CertificateOverview";
import { NpmConnections } from "./NpmConnections";
import { NpmSection } from "./NpmSection";
import { NpmWriteDialog, type NpmDialogAction } from "./NpmWriteDialog";

// As in PasteDialog.test.tsx, replace the hook host and drive the real JSX handlers.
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
  useEffect: () => undefined,
  useContext: () => null,
  useLayoutEffect: () => undefined,
  useMemo: (compute: () => unknown) => compute(),
  useCallback: (callback: unknown) => callback,
  useId: () => "npm-write-test",
  useSyncExternalStore: (_subscribe: unknown, snapshot: () => unknown) => snapshot(),
}));
vi.mock("./useModal", () => ({ useModal: () => ({ current: null }) }));
vi.mock("../lib/certs", async importOriginal => ({
  ...await importOriginal<typeof import("../lib/certs")>(),
  listStore: vi.fn(),
}));
vi.mock("../lib/npm", async importOriginal => ({
  ...await importOriginal<typeof import("../lib/npm")>(),
  writeNpmCertificate: vi.fn(),
}));

type Element = ReactElement<Record<string, unknown>>;
function find(tree: ReactNode, predicate: (element: Element) => boolean): Element | undefined {
  for (const child of Children.toArray(tree)) {
    if (!isValidElement<Record<string, unknown>>(child)) continue;
    if (predicate(child)) return child;
    const match = find(child.props.children as ReactNode, predicate);
    if (match) return match;
  }
}

function render<T>(component: () => T): T {
  hooks.index = 0;
  return component();
}

const noop = () => undefined;
const connection: NpmConnection = {
  id: "one", name: "One", transport: "https", host: "npm.test", port: 443, sessionId: null,
  email: "ops@example.test", pinnedSha256: null, allowHttp: false,
};
const snapshot: NpmSnapshot = {
  version: { major: 2, minor: 13, revision: 4 }, fetchedAt: 1, truncated: false, certificates: [], proxyHosts: [],
  permissions: { admin: true, certificates: "manage", proxyHosts: "manage", visibility: "all", proxyHostIds: [] },
};
const entry: StoreEntry = {
  path: "/certs/example", folderName: "example", domain: "example.test", created: null, csr: null,
  project: null, errors: [], key: { file: "server.key", encrypted: true },
  certificate: {
    file: "leaf.pem", notBefore: 0, notAfter: 4_102_444_800, issuer: "CA", subject: "example.test",
    names: ["example.test"], selfSigned: "no", matchesRequest: true,
  },
};
const action = { kind: "upload", entry } satisfies NpmDialogAction;

beforeEach(() => {
  hooks.slots = [];
  vi.resetAllMocks();
});
afterEach(() => vi.unstubAllGlobals());

type DialogProps = Parameters<typeof NpmWriteDialog>[0];

function uploadForm(onWrite: DialogProps["onWrite"], props: Partial<DialogProps> = {}) {
  class Input {
    constructor(public value: string) {}
    focus = vi.fn();
  }
  const keyPassphrase = new Input("test passphrase");
  const code = new Input("");
  const fields = { keyPassphrase, code, niceName: new Input("example") };
  vi.stubGlobal("HTMLInputElement", Input);
  vi.stubGlobal("FormData", class {
    private values = new Map(Object.entries(fields).map(([name, input]) => [name, input.value] as const));
    get(name: string) { return this.values.get(name); }
    delete(name: string) { this.values.delete(name); }
  });
  const onClose = vi.fn();
  const onConnectionError = vi.fn();
  const dialogSlots: unknown[] = [];
  const view = () => {
    const overviewSlots = hooks.slots;
    hooks.slots = dialogSlots;
    try {
      return render(() => NpmWriteDialog({
        action, targets: [{ connection, snapshot }], onWrite, onClose, onConnectionError,
        onUncertain: noop, onDetachedError: noop, ...props,
      }));
    } finally { hooks.slots = overviewSlots; }
  };
  const submit = () => {
    const form = find(view(), element => element.type === "form")!;
    (form.props.onSubmit as (event: unknown) => void)({
      preventDefault: noop, currentTarget: { elements: { namedItem: (name: keyof typeof fields) => fields[name] } },
    });
  };
  return { submit, keyPassphrase, code, onClose, onConnectionError };
}

describe("NPM upload form", () => {
  it("submits only once while a write is pending and clears the passphrase", async () => {
    let finish!: () => void;
    const pending = new Promise<void>(resolve => { finish = resolve; });
    const onWrite = vi.fn(() => pending);
    const form = uploadForm(onWrite);
    form.submit();
    form.submit();
    expect(onWrite).toHaveBeenCalledExactlyOnceWith(connection, {
      kind: "upload", input: {
        folder: entry.path, certFile: "leaf.pem", keyPassphrase: "test passphrase", target: { kind: "new", niceName: "example" },
      },
    }, undefined);
    expect(form.keyPassphrase.value).toBe("");
    finish();
    await pending;
    expect(form.onClose).toHaveBeenCalledOnce();
  });

  it("retains a reentered passphrase when the 2FA code is missing", async () => {
    const onWrite = vi.fn().mockRejectedValueOnce("NPM_2FA_REQUIRED");
    const form = uploadForm(onWrite);
    form.submit();
    await Promise.resolve();
    form.keyPassphrase.value = "reentered passphrase";
    form.submit();
    expect(onWrite).toHaveBeenCalledOnce();
    expect(form.code.focus).toHaveBeenCalledOnce();
    expect(form.keyPassphrase.value).toBe("reentered passphrase");
    expect(form.onClose).not.toHaveBeenCalled();
  });

  it.each([
    "NPM_PASSWORD_MISSING", "NPM_AUTH_FAILED",
    `NPM_TLS_UNTRUSTED: {"args":{"sha256":"${"ab".repeat(32)}","reason":"unknownIssuer"}}`,
    `NPM_TLS_CHANGED: {"args":{"sha256":"${"ab".repeat(32)}"}}`,
  ])("closes and requests a section reload for %s", async error => {
    const form = uploadForm(vi.fn().mockRejectedValue(error));
    form.submit();
    await Promise.resolve();
    expect(form.onClose).toHaveBeenCalledOnce();
    expect(form.onConnectionError).toHaveBeenCalledExactlyOnceWith(connection.id);
  });
});

const other = { ...connection, id: "two", name: "Two" };
const overview = (npmConnections = [connection, other]) => render(() => CertificateOverview({
  folder: "/certs", active: true, view: defaultOverviewView, npmConnections, serverConnections: [], onServerChange: noop, sessions: [],
  npmPromptChannel: vi.fn(), onChooseFolder: noop, onView: noop, onViewChange: noop, onCopy: async () => true, onNpmChange: noop,
  profiles: [], onProfilesChange: noop, assignments: {}, onAssign: noop, onAssignmentMove: noop, onAssignmentsDrop: noop,
}));
const section = (tree: ReactNode, expected: NpmConnection) =>
  find(tree, element => element.type === NpmSection && (element.props.connection as NpmConnection).id === expected.id)!;
const setSnapshot = (target: NpmConnection, value: NpmSnapshot) =>
  (section(overview(), target).props.onSnapshot as (snapshot: NpmSnapshot) => void)(value);

it("omits upload from the local card when the only loaded connection is read-only", async () => {
  vi.mocked(listStore).mockResolvedValue({ entries: [entry], projects: [], truncated: false });
  const refresh = find(overview(), element => element.type === "button" && element.props.children === "Aktualisieren")!;
  (refresh.props.onClick as () => void)();
  await vi.waitFor(() => {
    expect(find(overview(), element => element.type === OverviewResults)?.props.total).toBe(1);
  });
  setSnapshot(connection, { ...snapshot, permissions: { ...snapshot.permissions, admin: false, certificates: "view" } });
  const results = find(overview(), element => element.type === OverviewResults)!;
  const card = (results.props.renderEntry as (entry: StoreEntry) => Element)(entry);
  expect(card.type).toBe(EntryCard);
  expect(card.props.onUpload).toBeUndefined();
});

it.each(["unchanged", "changed", "removed"])("preserves the other snapshot when the written connection is %s", async state => {
  const otherSnapshot = { ...snapshot, fetchedAt: 2 };
  const updated = { ...snapshot, fetchedAt: 3 };
  let finish!: (value: NpmWriteResult) => void;
  const pending = new Promise<NpmWriteResult>(resolve => { finish = resolve; });
  vi.mocked(writeNpmCertificate).mockReturnValue(pending);
  setSnapshot(connection, snapshot);
  setSnapshot(other, otherSnapshot);
  (section(overview(), connection).props.onAction as (action: NpmDialogAction) => void)({ kind: "create" });
  const dialog = find(overview(), element => element.type === NpmWriteDialog)!;
  const write = dialog.props.onWrite as Parameters<typeof NpmWriteDialog>[0]["onWrite"];
  const writing = write(connection, { kind: "delete", input: { certificateId: 1 } });
  const button = find(overview(), element => element.type === "button" && element.props.children === "NPM-Verbindungen…")!;
  expect(button.props.disabled).toBe(true);
  (button.props.onClick as () => void)();
  (section(overview(), other).props.onEdit as () => void)();
  expect(find(overview(), element => element.type === NpmConnections)).toBeUndefined();
  const current = state === "removed" ? [other]
    : [{ ...connection, host: state === "changed" ? "changed.test" : connection.host }, other];
  overview(current);
  finish({ snapshot: updated, refreshError: null });
  await writing;
  expect(section(overview(current), other).props.snapshot).toBe(otherSnapshot);
  expect(section(overview(), connection).props.snapshot).toBe(state === "unchanged" ? updated : undefined);
});

it.each(["refresh failed", "write uncertain"])("closes and reloads the section when the %s", async outcome => {
  const write = vi.mocked(writeNpmCertificate);
  if (outcome === "refresh failed") write.mockResolvedValue({ snapshot: null, refreshError: "NPM_UNREACHABLE" });
  else write.mockRejectedValue("NPM_WRITE_UNCERTAIN");

  setSnapshot(connection, snapshot);
  setSnapshot(other, snapshot);
  const initial = section(overview(), connection);
  (initial.props.onAction as (action: NpmDialogAction) => void)(action);
  const dialog = find(overview(), element => element.type === NpmWriteDialog)!;
  const props = dialog.props as unknown as DialogProps;
  const form = uploadForm(props.onWrite, props);
  form.submit();

  await vi.waitFor(() => expect(find(overview(), element => element.type === NpmWriteDialog)).toBeUndefined());
  const tree = overview();
  const reloading = section(tree, connection);
  expect(reloading.key).not.toBe(initial.key);
  expect(reloading.props.snapshot).toBeUndefined();
  expect(section(tree, other).props.snapshot).toBe(snapshot);
  const success = find(tree, element => element.props.className === "cert-notice cert-notice-good");
  if (outcome === "refresh failed") {
    expect(success?.props.children).toBeTruthy();
    expect(reloading.props.notice).toBeUndefined();
  } else {
    expect(success).toBeUndefined();
    expect(reloading.props.notice).toBe("Unklar, ob NPM den Eintrag angelegt hat. Liste neu laden und prüfen.");
    form.submit();
  }
  expect(write).toHaveBeenCalledOnce();
});
