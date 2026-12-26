import { Terminal } from "@xterm/xterm";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createLineMarks, type LineMarkOptions } from "./terminalLineMarks.controller";
import { terminalThemes } from "./terminalThemes";

const base: LineMarkOptions = { highlight: true, timestamps: false, timeFormat: "HH:mm:ss", language: "en", theme: Object.values(terminalThemes)[0] };
const rowHeight = 10;
let disposers: (() => void)[] = [];

const fakeElement = () => {
  const children: { textContent: string; remove(): void }[] = [];
  return {
    style: {} as Record<string, string>, textContent: "", className: "", children,
    appendChild(child: (typeof children)[number]) { child.remove = () => { children.splice(children.indexOf(child), 1); }; children.push(child); },
    replaceChildren() { children.length = 0; },
    getBoundingClientRect: () => ({ top: 0 }),
    remove() {},
  };
};

function setup(options: Partial<LineMarkOptions>) {
  const terminal = new Terminal({ rows: 6, cols: 20, allowProposedApi: true });
  Object.defineProperty(terminal, "element", { value: { querySelector: () => ({ clientHeight: rowHeight * terminal.rows, getBoundingClientRect: () => ({ top: 0 }) }) } });
  const sent = vi.fn();
  terminal.onData(sent);
  const gutter = fakeElement();
  let current = { ...base, ...options };
  const marks = createLineMarks(terminal, gutter as unknown as HTMLElement, current);
  disposers.push(() => { marks.dispose(); terminal.dispose(); });
  vi.advanceTimersByTime(50);
  return {
    sent,
    labels: () => gutter.children.map(child => child.textContent),
    set(next: Partial<LineMarkOptions>) { current = { ...current, ...next }; marks.update(current); vi.advanceTimersByTime(50); },
    write(time: string, data: string) { vi.setSystemTime(new Date(`2026-01-05T${time}`)); terminal.write(data); vi.advanceTimersByTime(50); },
  };
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-01-05T10:00:00"));
  vi.stubGlobal("requestAnimationFrame", (run: () => void) => setTimeout(run, 16));
  vi.stubGlobal("cancelAnimationFrame", (id: ReturnType<typeof setTimeout>) => clearTimeout(id));
  vi.stubGlobal("document", { createElement: fakeElement });
});
afterEach(() => {
  disposers.forEach(dispose => dispose()); disposers = [];
  vi.unstubAllGlobals(); vi.useRealTimers();
});

it("shows the arrival times of earlier lines when the column is switched on later (#109)", () => {
  const t = setup({});
  t.write("10:00:01", "one\r\n");
  t.write("10:00:05", "two\r\n");
  t.write("10:00:09", "$ rm x");
  vi.setSystemTime(new Date("2026-01-05T11:00:00"));
  t.set({ timestamps: true });
  expect(t.labels()).toEqual(["10:00:01", "10:00:05", "10:00:09", "", "", ""]);
  expect(t.sent).not.toHaveBeenCalled();
});

it("keeps the times when the column is switched off and on again", () => {
  const t = setup({ timestamps: true });
  t.write("10:00:01", "one\r\n");
  t.set({ timestamps: false });
  t.write("10:00:05", "two");
  t.set({ timestamps: true });
  expect(t.labels().slice(0, 3)).toEqual(["10:00:01", "10:00:05", ""]);
});

it("without tracked lines gives only the cursor line the current time and sends nothing", () => {
  const t = setup({ highlight: false });
  t.write("10:00:01", "one\r\n$ rm x");
  vi.setSystemTime(new Date("2026-01-05T11:00:00"));
  t.set({ timestamps: true });
  expect(t.labels().slice(0, 3)).toEqual(["", "11:00:00", ""]);
  t.write("11:00:07", "\r\nnext");
  expect(t.labels().slice(0, 4)).toEqual(["", "11:00:00", "11:00:07", ""]);
  expect(t.sent).not.toHaveBeenCalled();
});

it("marks the first row of a wrapped cursor line", () => {
  const t = setup({ highlight: false });
  t.write("10:00:01", `$ ${"x".repeat(30)}`);
  t.set({ timestamps: true });
  expect(t.labels().slice(0, 3)).toEqual(["10:00:01", "", ""]);
});

it("marks the cursor line after a full-screen program ends", () => {
  const t = setup({ highlight: false });
  t.write("10:00:01", "$ vim\x1b[?1049h");
  t.set({ timestamps: true });
  t.write("10:05:00", "\x1b[?1049l");
  expect(t.labels()[0]).toBe("10:05:00");
});
