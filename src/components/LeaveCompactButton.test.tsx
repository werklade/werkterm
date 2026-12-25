import { expect, it, vi } from "vitest";
import type { ReactElement } from "react";
import { LeaveCompactButton } from "./LeaveCompactButton";

vi.mock("../i18n", () => ({ useT: () => (key: string) => key }));

it("is only shown in compact mode", () => {
  expect(LeaveCompactButton({ compact: false, onAction: vi.fn() })).toBeNull();
  expect(LeaveCompactButton({ compact: true, onAction: vi.fn() })).not.toBeNull();
});

it("leaves compact mode on click and names F10 as the way to the menu", () => {
  const onAction = vi.fn();
  const button = LeaveCompactButton({ compact: true, onAction }) as ReactElement<{ title: string; onClick(): void }>;
  expect(button.props.title).toBe("app.footer.leaveCompactHint");
  button.props.onClick();
  expect(onAction).toHaveBeenCalledExactlyOnceWith("compact");
});
