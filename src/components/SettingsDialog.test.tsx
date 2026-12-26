import { Children, isValidElement, type ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { setLanguage } from "../i18n/core";
import { defaultSettings, type Settings } from "../lib/settings";
import { SettingsDialog } from "./SettingsDialog";

const machine = vi.hoisted(() => ({ virtual: false }));
vi.mock("../lib/virtualMachine", () => ({ useVirtualMachine: () => machine.virtual }));
const hooks = vi.hoisted(() => ({ index: 0, states: [] as unknown[] }));
vi.mock("./useModal", () => ({ useModal: () => ({ current: null }) }));
vi.mock("react", async original => ({
  ...await original<typeof import("react")>(),
  useEffect: vi.fn(),
  useRef: (current: unknown) => ({ current }),
  useSyncExternalStore: (_subscribe: unknown, snapshot: () => unknown) => snapshot(),
  useState: (initial: unknown) => {
    const index = hooks.index++;
    if (!(index in hooks.states)) hooks.states[index] = typeof initial === "function" ? initial() : initial;
    return [hooks.states[index], (value: unknown) => { hooks.states[index] = value; }];
  },
}));

function elements(node: ReactNode): ReturnType<typeof Children.toArray> {
  return Children.toArray(node).flatMap(child => isValidElement<{ children?: ReactNode }>(child) ? [child, ...elements(child.props.children)] : []);
}
const nodes = (tree: ReactNode) => elements(tree).filter(isValidElement<Record<string, unknown>>);
const enter = (handler: unknown, value: string) => (handler as (event: { target: { value: string } }) => void)({ target: { value } });

afterEach(() => {
  hooks.states = []; machine.virtual = false;
  vi.useRealTimers();
  setLanguage("de");
});

it("previews presets and allows editing and resetting a custom timestamp pattern", () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(2026, 0, 4, 13, 5, 9));
  setLanguage("en");
  let settings = { ...defaultSettings };
  const render = () => {
    hooks.index = 0;
    return nodes(SettingsDialog({ settings, onChange: next => { settings = next; }, onClose: vi.fn(), onClearRecents: vi.fn() }));
  };
  const terminalTab = render().find(node => node.type === "button" && node.props.children === "Terminal")!;
  (terminalTab.props.onClick as () => void)();
  const select = () => {
    const label = render().find(node => node.type === "label" && Array.isArray(node.props.children) && node.props.children[0] === "Time format")!;
    return nodes(label.props.children as ReactNode).find(node => node.type === "select")!;
  };
  const input = () => render().find(node => node.type === "input" && node.props["aria-label"] === "Custom time format");

  expect(select().props).toMatchObject({ disabled: true, value: "HH:mm:ss" });
  settings = { ...settings, lineTimestamps: true };
  expect(select().props.disabled).toBe(false);
  expect(nodes(select().props.children as ReactNode).map(node => node.props.children)).toEqual([
    "13:05:09", "13:05", "1:05:09 PM", "04.01. 13:05:09", "04.01.2026 13:05", "Sun 13:05:09", "Custom format…",
  ]);
  enter(select().props.onChange, "HH:mm");
  expect(settings.lineTimeFormat).toBe("HH:mm");
  expect(input()).toBeUndefined();

  enter(select().props.onChange, "");
  expect(input()?.props).toMatchObject({ value: "HH:mm", maxLength: 40 });
  enter(input()?.props.onChange, "dddd HH:mm");
  expect(settings.lineTimeFormat).toBe("dddd HH:mm");
  expect(render().some(node => node.type === "p" && node.props.children === "Preview: Sunday 13:05")).toBe(true);
  expect(select().props.value).toBe("");

  enter(input()?.props.onChange, "HH:mm");
  (input()?.props.onBlur as () => void)();
  expect(select().props.value).toBe("HH:mm");
  expect(input()).toBeUndefined();

  enter(select().props.onChange, "");
  enter(input()?.props.onChange, "dddd HH:mm");
  const reset = render().find(node => node.type === "button" && node.props.children === "Reset")!;
  (reset.props.onClick as () => void)();
  expect(select().props).toMatchObject({ disabled: true, value: "HH:mm:ss" });
  expect(input()).toBeUndefined();
});

type NumberProps = { label: string; value: number; max: number; min: number; step: number; onValue(value: number): void };
it("shows at most two Tuxes in low mode and keeps the stored number (#90)", () => {
  setLanguage("en");
  let settings: Settings = { ...defaultSettings, tuxCount: 4 };
  const render = () => { hooks.index = 0; return nodes(SettingsDialog({ settings, onChange: next => { settings = next; }, onClose: vi.fn(), onClearRecents: vi.fn() })); };
  (render().find(node => node.type === "button" && node.props.children === "Terminal")!.props.onClick as () => void)();
  const field = () => render().find(node => node.props.label === "Number of Tuxes")!;
  expect(field().props).toMatchObject({ value: 4, max: 8 });
  settings = { ...settings, tuxPerformance: "low" };
  expect(field().props).toMatchObject({ value: 2, max: 2 });

  // Leaving the field without a change does not store the shown limit.
  const blur = (draft?: string) => {
    const { type, props } = field();
    const saved = hooks.states; hooks.states = draft === undefined ? [] : [draft]; hooks.index = 0;
    const input = nodes((type as unknown as (props: NumberProps) => ReactNode)(props as unknown as NumberProps)).find(node => node.type === "input")!;
    (input.props.onBlur as () => void)();
    hooks.states = saved;
  };
  blur();
  expect(settings.tuxCount).toBe(4);
  blur("1");
  expect(settings.tuxCount).toBe(1);
});

it("offers the start in a virtual machine only there (#90)", () => {
  setLanguage("en");
  let settings: Settings = { ...defaultSettings };
  const render = () => { hooks.index = 0; return nodes(SettingsDialog({ settings, onChange: next => { settings = next; }, onClose: vi.fn(), onClearRecents: vi.fn() })); };
  (render().find(node => node.type === "button" && node.props.children === "Terminal")!.props.onClick as () => void)();
  const label = () => render().find(node => node.type === "label" && Array.isArray(node.props.children) && node.props.children[1] === "Start by itself in this virtual machine anyway");
  expect(label()).toBeUndefined();
  machine.virtual = true;
  const input = nodes(label()!.props.children as ReactNode)[0];
  expect(input.props.checked).toBe(false);
  (input.props.onChange as (event: { target: { checked: boolean } }) => void)({ target: { checked: true } });
  expect(settings.tuxInVm).toBe(true);
  expect(input.props.disabled).toBe(false);
  settings = { ...settings, tuxEnabled: false };
  expect(nodes(label()!.props.children as ReactNode)[0].props.disabled).toBe(true);
});
