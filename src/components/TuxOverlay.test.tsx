import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Terminal } from "@xterm/xterm";

// No DOM: the effect runs directly, the browser APIs it touches are minimal fakes.
const host = vi.hoisted(() => ({ cleanups: [] as Array<() => void>, canvas: { current: null as unknown } }));
vi.mock("react", async original => ({
  ...await original<typeof import("react")>(),
  useRef: () => host.canvas,
  useEffect: (effect: () => void | (() => void)) => { const cleanup = effect(); if (cleanup) host.cleanups.push(cleanup); },
}));
import { TuxOverlay } from "./TuxOverlay";

const context = { clearRect: vi.fn(), setTransform: vi.fn(), save: vi.fn(), restore: vi.fn(), imageSmoothingEnabled: true };
const observed: unknown[] = [];
let surface: { getContext(): typeof context; style: Record<string, string>; width: number; height: number };
beforeEach(() => {
  vi.useFakeTimers();
  host.cleanups = []; observed.length = 0;
  context.clearRect.mockClear();
  surface = { getContext: () => context, style: {}, width: 0, height: 0 };
  host.canvas.current = surface;
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener: vi.fn(), removeEventListener: vi.fn() }));
  vi.stubGlobal("ResizeObserver", class { observe(element: unknown) { observed.push(element); } disconnect() {} });
  vi.stubGlobal("document", { visibilityState: "visible", addEventListener: vi.fn(), removeEventListener: vi.fn() });
  vi.stubGlobal("window", { devicePixelRatio: 1, addEventListener: vi.fn(), removeEventListener: vi.fn() });
  vi.stubGlobal("requestAnimationFrame", vi.fn(() => 1));
  vi.stubGlobal("cancelAnimationFrame", vi.fn());
});
afterEach(() => { host.cleanups.forEach(cleanup => cleanup()); vi.unstubAllGlobals(); vi.useRealTimers(); });

it("ends a running scene when the terminal changes its columns or rows and measures again at the next start (#91)", () => {
  let onGridResize: (() => void) | undefined;
  const dispose = vi.fn();
  const disposable = { dispose: vi.fn() };
  const screen = { clientWidth: 800, clientHeight: 480, offsetLeft: 0, offsetTop: 0 };
  const element = { addEventListener: vi.fn(), removeEventListener: vi.fn(), getClientRects: () => [{}], clientWidth: 800, clientHeight: 480, querySelector: () => screen };
  const terminal = {
    element, cols: 80, rows: 24,
    buffer: { active: { viewportY: 0, getLine: () => ({ translateToString: () => "" }) } },
    onData: () => disposable, onWriteParsed: () => disposable, onScroll: () => disposable,
    onResize: (listener: () => void) => { onGridResize = listener; return { dispose }; },
  } as unknown as Terminal & { cols: number };
  TuxOverlay({ terminal, enabled: true, minutes: 1, count: 2, visible: true, active: true, design: "Werklade Dunkel" });
  expect(observed).toContain(screen);

  vi.advanceTimersByTime(60_000);
  expect(surface.style.width).toBe("800px");
  expect(requestAnimationFrame).toHaveBeenCalled();

  // Smaller font: more columns in the same element; the running scene ends at once.
  terminal.cols = 100; screen.clientWidth = 1000;
  context.clearRect.mockClear();
  onGridResize!();
  expect(cancelAnimationFrame).toHaveBeenCalled();
  expect(context.clearRect).toHaveBeenCalled();

  // The idle time starts over; the next scene uses the new size.
  vi.advanceTimersByTime(59_000);
  expect(surface.style.width).toBe("800px");
  vi.advanceTimersByTime(1_000);
  expect(surface.style.width).toBe("1000px");

  host.cleanups.forEach(cleanup => cleanup()); host.cleanups = [];
  expect(dispose).toHaveBeenCalledTimes(1);
});
