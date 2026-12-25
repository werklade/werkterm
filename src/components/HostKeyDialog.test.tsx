import { Children, isValidElement, type ReactElement, type ReactNode } from "react";
import { expect, it, vi } from "vitest";
import { HostKeyDialog } from "./HostKeyDialog";

vi.mock("./useModal", () => ({ useModal: () => ({ current: null }) }));
vi.mock("../i18n", () => ({ useT: () => (key: string, args?: object) => key + JSON.stringify(args ?? {}) }));

type Element = ReactElement<Record<string, unknown>>;
function elements(node: ReactNode): Element[] {
  return Children.toArray(node).flatMap(child =>
    isValidElement<Record<string, unknown>>(child) ? [child, ...elements(child.props.children as ReactNode)] : []);
}
const base = { type: "hostKey" as const, requestId: 7, host: "user@host", port: 22, keyType: "ssh-ed25519", fingerprint: "SHA256:new" };
const event = { preventDefault: vi.fn() };

it("offers trust and cancel for unknown hosts", () => {
  const onAnswer = vi.fn();
  const dialog = HostKeyDialog({ prompt: { ...base, stored: [] }, onAnswer });
  const nodes = elements(dialog);
  const buttons = nodes.filter(node => node.type === "button");
  expect(buttons.map(b => b.props.type)).toEqual(["submit", "button"]);
  (nodes.find(node => node.type === "form")!.props.onSubmit as (e: typeof event) => void)(event);
  (buttons[1].props.onClick as () => void)();
  dialog.props.onCancel(event);
  expect(onAnswer.mock.calls).toEqual([["accept"], ["reject"], ["reject"]]);
});

it("shows each stored key and defaults to Cancel with no implicit submit", () => {
  const onAnswer = vi.fn();
  const stored = [3, 8].map(line => ({ line, keyType: "ssh-ed25519", fingerprint: "old" + line }));
  const dialog = HostKeyDialog({ prompt: { ...base, stored }, onAnswer });
  const nodes = elements(dialog);
  expect(nodes.filter(n => n.type === "code").map(n => n.props.children)).toEqual(["old3", "old8", base.fingerprint]);
  for (const key of stored) expect(nodes.some(n => String(n.props.children).includes('"line":' + key.line))).toBe(true);
  const buttons = nodes.filter(node => node.type === "button");
  expect(nodes.filter(n => n.props["data-autofocus"])).toEqual([buttons[0]]);
  expect(buttons.map(b => b.props.type)).toEqual(["button", "button", "button"]);
  dialog.props.onCancel(event);
  for (const button of buttons) (button.props.onClick as () => void)();
  expect(onAnswer.mock.calls).toEqual([["reject"], ["reject"], ["replace"], ["add"]]);
});
