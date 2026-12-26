import { Children, isValidElement, type ReactElement, type ReactNode } from "react";
import { expect, it, vi } from "vitest";
import de from "../i18n/de.json";
import en from "../i18n/en.json";
import { SecretDialog } from "./SecretDialog";

vi.mock("./useModal", () => ({ useModal: () => ({ current: null }) }));
vi.mock("../lib/passwordInput", () => ({ usePasswordInput: () => ({ value: "", visible: false, reset: vi.fn(), change: vi.fn(), toggle: vi.fn() }) }));
vi.mock("../i18n", () => ({ useT: () => (key: string, args?: object) => key + JSON.stringify(args ?? {}) }));

type Element = ReactElement<Record<string, unknown>>;
function elements(node: ReactNode): Element[] {
  return Children.toArray(node).flatMap(child =>
    isValidElement<Record<string, unknown>>(child) ? [child, ...elements(child.props.children as ReactNode)] : []);
}
const base = { type: "secret" as const, requestId: 1, kind: "password" as const, label: "user@host:22" };
const reasons = ["empty", "missing", "unreadable", "format", "locked", "excluded", "rejected"] as const;

it.each(reasons)("names the unused key file and the reason: %s", reason => {
  const dialog = SecretDialog({ prompt: { ...base, notice: { path: "/keys/id_test", reason } }, onAnswer: vi.fn() });
  const notice = elements(dialog).find(node => node.props.id === "secret-notice")!;
  expect(notice.props.children).toBe(`secret.keyFile.${reason}{"path":"/keys/id_test"}`);
  expect(dialog.props["aria-describedby"]).toBe("secret-notice");
  for (const texts of [de, en] as Record<string, string>[]) expect(texts[`secret.keyFile.${reason}`]).toContain("{path}");
});

it("shows no notice without a key file problem", () => {
  const dialog = SecretDialog({ prompt: base, onAnswer: vi.fn() });
  expect(elements(dialog).some(node => node.props.id === "secret-notice")).toBe(false);
  expect(dialog.props["aria-describedby"]).toBeUndefined();
});
