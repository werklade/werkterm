import { Children, isValidElement, type ReactElement, type ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { QuickConnectSlot } from "./QuickConnectSlot";
import { ResizeGrip } from "./ResizeGrip";

const hooks = vi.hoisted(() => ({ slots: [] as unknown[], index: 0 }));
vi.mock("react", async importOriginal => ({
  ...await importOriginal<typeof import("react")>(),
  useState: (initial: unknown) => {
    const index = hooks.index++;
    if (!(index in hooks.slots)) hooks.slots[index] = initial;
    return [hooks.slots[index], (next: unknown) => { hooks.slots[index] = next; }];
  },
  useRef: (initial: unknown) => hooks.slots[hooks.index++] ??= { current: initial },
  useLayoutEffect: () => undefined,
  useEffect: () => undefined,
  useSyncExternalStore: (_subscribe: unknown, snapshot: () => unknown) => snapshot(),
}));

function elements(node: ReactNode): ReactElement<Record<string, unknown>>[] {
  return Children.toArray(node).flatMap(child =>
    isValidElement<Record<string, unknown>>(child) ? [child, ...elements(child.props.children as ReactNode)] : []);
}

function render(width: number | null, reverse: boolean, onWidthChange: (width: number | null) => void) {
  vi.stubGlobal("window", { innerWidth: 1000 });
  hooks.index = 0;
  const slot = QuickConnectSlot({ sidebarWidth: 280, width, reverse, onWidthChange, children: <input /> });
  const tree = elements(slot);
  const grip = tree.find(element => element.type === ResizeGrip);
  if (!isValidElement<Parameters<typeof ResizeGrip>[0]>(grip)) throw new Error("Missing Quick Connect resize grip");
  const reset = tree.find(element => element.props.role === "menuitem");
  return { slot, grip, reset };
}

afterEach(() => {
  hooks.slots = [];
  vi.unstubAllGlobals();
});

it("follows the sidebar until an independent width is set", () => {
  const onWidthChange = vi.fn();
  expect(render(null, false, onWidthChange).slot.props.style.width).toBe("calc(var(--sidebar-icon-width) + 280px)");
  const { slot, grip } = render(220, true, onWidthChange);
  expect(slot.props.style.width).toBe("220px");
  expect(grip.props.value).toBe(220);
  expect(grip.props.reverse).toBe(true);
  grip.props.onAuto();
  expect(onWidthChange).toHaveBeenLastCalledWith(null);
  grip.props.onResize(100);
  expect(onWidthChange).toHaveBeenLastCalledWith(160);
});

it.each([null, 220])("offers a reset for width %s only when independent", width => {
  const onWidthChange = vi.fn();
  const gripElement = { focus: vi.fn() } as unknown as HTMLDivElement;
  const view = () => render(width, false, onWidthChange);
  view().grip.props.onContextMenu?.(10, 20, gripElement);
  const { reset } = view();
  expect(reset?.props.disabled).toBe(width === null);
  if (width !== null) {
    (reset?.props.onClick as () => void)();
    expect(onWidthChange).toHaveBeenCalledWith(null);
    expect(view().reset).toBeUndefined();
  }
});
