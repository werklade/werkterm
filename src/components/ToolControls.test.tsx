import { Children, isValidElement, type ReactElement, type ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { setLanguage } from "../i18n";
import { defaultSettings } from "../lib/settings";
import { CertificateTool } from "./CertificateTool";
import { SettingsDialog } from "./SettingsDialog";
import { useModal } from "./useModal";

// Preserve hook state across component renders, as in the other JSX interaction tests.
const hooks = vi.hoisted(() => ({
  slots: [] as unknown[],
  index: 0,
  modalActive: true,
  effects: [] as (() => unknown)[],
}));
vi.mock("react", async importOriginal => ({
  ...await importOriginal<typeof import("react")>(),
  useContext: () => hooks.modalActive,
  useState: (initial: unknown) => {
    const index = hooks.index++;
    if (!(index in hooks.slots)) hooks.slots[index] = typeof initial === "function" ? initial() : initial;
    return [hooks.slots[index], (next: unknown) => {
      hooks.slots[index] = typeof next === "function" ? next(hooks.slots[index]) : next;
    }];
  },
  useRef: (initial: unknown) => hooks.slots[hooks.index++] ??= { current: initial },
  useLayoutEffect: () => undefined,
  useCallback: (callback: unknown) => callback,
  useEffect: (effect: () => unknown) => { hooks.effects.push(effect); },
  useSyncExternalStore: (_subscribe: unknown, snapshot: () => unknown) => snapshot(),
}));

type Element = ReactElement<Record<string, unknown>>;
function elements(node: ReactNode): Element[] {
  return Children.toArray(node).flatMap(child =>
    isValidElement<Record<string, unknown>>(child) ? [child, ...elements(child.props.children as ReactNode)] : []);
}
function render(component: () => ReactNode) {
  hooks.index = 0;
  hooks.effects = [];
  return elements(component());
}

const noop = () => undefined;
afterEach(() => {
  hooks.slots = [];
  hooks.modalActive = true;
  vi.unstubAllGlobals();
  setLanguage("de");
});

it.each([
  ["de", "Werkzeuge öffnen als", "Eigenes Fenster", "Gilt für ASCII-Tabelle, SSH-Schlüssel, Zertifikate, offene Ports und SSH-Tunnel."],
  ["en", "Open tools as", "Separate window", "Applies to the ASCII table, SSH keys, certificates, open ports, and SSH tunnels."],
] as const)("shows and updates the tool opening preference in %s", (language, label, windowOption, hint) => {
  setLanguage(language);
  const onChange = vi.fn();
  const view = (settings = defaultSettings) => render(() => SettingsDialog({ settings, onChange, onClose: noop, onClearRecents: noop }));
  const tree = view();
  const field = tree.find(element => element.type === "label" && Children.toArray(element.props.children as ReactNode)[0] === label);
  const select = elements(field?.props.children as ReactNode).find(element => element.type === "select");
  expect(select?.props.value).toBe("tab");
  expect(elements(select?.props.children as ReactNode).map(element => [element.props.value, element.props.children])).toEqual([
    ["tab", "Tab"], ["window", windowOption],
  ]);
  expect(tree.find(element => element.props.id === select?.props["aria-describedby"])?.props.children).toBe(hint);

  (select?.props.onChange as (event: { target: { value: string } }) => void)({ target: { value: "window" } });
  expect(onChange).toHaveBeenLastCalledWith({ ...defaultSettings, toolOpening: "window" });
  const updated = view(onChange.mock.lastCall?.[0]).find(element => element.type === "select" && element.props["aria-describedby"] === "settings-tool-opening-hint");
  expect(updated?.props.value).toBe("window");
  (updated?.props.onChange as (event: { target: { value: string } }) => void)({ target: { value: "tab" } });
  expect(onChange).toHaveBeenLastCalledWith(defaultSettings);
});

it("switches the mounted CertificateTool to View and replaces the source on new request keys", () => {
  const first = { kind: "file", path: "/first.pem" } as const;
  const second = { kind: "file", path: "/second.pem" } as const;
  let props: Parameters<typeof CertificateTool>[0] = { settings: defaultSettings, onSettingsChange: noop };
  const view = () => render(() => CertificateTool(props));
  const selectedTab = (tree: Element[]) => tree.find(element => element.props.role === "tab" && element.props["aria-selected"])?.props.id;

  expect(selectedTab(view())).toBe("cert-tab-overview");
  props = { ...props, requestKey: 1, source: first };
  view();
  hooks.effects.forEach(effect => effect());
  let tree = view();
  expect(selectedTab(tree)).toBe("cert-tab-view");
  expect(tree.find(element => element.props.request)?.props.request).toEqual({ source: first, nonce: 1 });

  const server = tree.find(element => element.props.id === "cert-tab-server");
  (server?.props.onClick as () => void)();
  expect(selectedTab(view())).toBe("cert-tab-server");
  props = { ...props, requestKey: 2, source: second };
  view();
  hooks.effects.forEach(effect => effect());
  tree = view();
  expect(selectedTab(tree)).toBe("cert-tab-view");
  expect(tree.find(element => element.props.request)?.props.request).toEqual({ source: second, nonce: 2 });
});


it("defers a tool modal until its tab becomes visible", () => {
  const dialog = { showModal: vi.fn(), close: vi.fn(), querySelector: vi.fn() };
  vi.stubGlobal("document", { activeElement: null });
  vi.stubGlobal("HTMLElement", class {});
  const renderModal = () => {
    hooks.index = 0;
    hooks.effects = [];
    useModal().current = dialog as unknown as HTMLDialogElement;
    return hooks.effects[0]();
  };

  hooks.modalActive = false;
  renderModal();
  expect(dialog.showModal).not.toHaveBeenCalled();

  hooks.modalActive = true;
  const close = renderModal() as () => void;
  expect(dialog.showModal).toHaveBeenCalledOnce();
  close();
  expect(dialog.close).toHaveBeenCalledOnce();
});
