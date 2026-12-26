import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Terminal } from "@xterm/xterm";

// No DOM: the effect runs directly, the browser APIs it touches are minimal fakes.
const host = vi.hoisted(() => ({ cleanups: [] as Array<() => void>, canvas: { current: null as unknown } }));
vi.mock("react", async original => ({
  ...await original<typeof import("react")>(),
  useRef: () => host.canvas,
  useEffect: (effect: () => void | (() => void)) => { const cleanup = effect(); if (cleanup) host.cleanups.push(cleanup); },
}));
import * as simulation from "../lib/tux/simulation";
import { LemmingeSim } from "../lib/tux/lemminge";
import { sceneColumns, TUX_PERFORMANCE, TuxOverlay, tuxTestEvent } from "./TuxOverlay";

// Any other drawing call of the scene is a no-op mock.
const contextBase: Record<string | symbol, unknown> = { clearRect: vi.fn(), setTransform: vi.fn(), save: vi.fn(), restore: vi.fn(), imageSmoothingEnabled: true, getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }) };
const context = new Proxy(contextBase, { get: (target, key) => key in target ? target[key] : (target[key] = vi.fn()) }) as unknown as { clearRect: ReturnType<typeof vi.fn> };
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

it("draws five frames per second in low performance mode (#90)", () => {
  expect(TUX_PERFORMANCE.low).toEqual({ fps: 5, maxTuxes: 2 });
  expect(TUX_PERFORMANCE.normal.fps).toBe(30);
  const disposable = { dispose: vi.fn() };
  const screen = { clientWidth: 800, clientHeight: 480, offsetLeft: 0, offsetTop: 0 };
  const element = { addEventListener: vi.fn(), removeEventListener: vi.fn(), getClientRects: () => [{}], clientWidth: 800, clientHeight: 480, querySelector: () => screen };
  const terminal = {
    element, cols: 80, rows: 24, options: {},
    buffer: { active: { viewportY: 0, getLine: () => ({ translateToString: () => "" }) } },
    onData: () => disposable, onWriteParsed: () => disposable, onScroll: () => disposable, onResize: () => disposable,
  } as unknown as Terminal;
  const frames: Array<(now: number) => void> = [];
  vi.stubGlobal("requestAnimationFrame", vi.fn((callback: (now: number) => void) => { frames.push(callback); return frames.length; }));
  const run = (performanceMode: "normal" | "low", hz: number) => {
    frames.length = 0; context.clearRect.mockClear(); host.cleanups.forEach(cleanup => cleanup()); host.cleanups = [];
    TuxOverlay({ terminal, enabled: true, minutes: 1, count: 4, visible: true, active: true, design: "Werklade Dunkel", performanceMode });
    vi.advanceTimersByTime(60_000);
    const start = performance.now();
    let drawn = 0;
    // Ten seconds of display frames; every drawn frame clears the canvas once.
    for (let i = 1; i <= hz * 10; i++) { const next = frames.pop(); context.clearRect.mockClear(); next?.(start + i * 1000 / hz); if (context.clearRect.mock.calls.length) drawn++; }
    return drawn / 10;
  };
  for (const hz of [60, 120, 144, 165, 360]) {
    const normal = run("normal", hz), low = run("low", hz);
    expect(normal, `${hz} Hz normal`).toBeGreaterThanOrEqual(27); expect(normal, `${hz} Hz normal`).toBeLessThanOrEqual(30.5);
    expect(low, `${hz} Hz low`).toBeGreaterThanOrEqual(4.5); expect(low, `${hz} Hz low`).toBeLessThanOrEqual(5.5);
  }
});

it.each(["Werklade Dunkel", "Retro Lemminge"])("moves the scene equally fast in both performance modes (%s, #90)", design => {
  const disposable = { dispose: vi.fn() };
  const screen = { clientWidth: 800, clientHeight: 480, offsetLeft: 0, offsetTop: 0 };
  const element = { addEventListener: vi.fn(), removeEventListener: vi.fn(), getClientRects: () => [{}], clientWidth: 800, clientHeight: 480, querySelector: () => screen };
  const terminal = {
    element, cols: 80, rows: 24, options: {},
    buffer: { active: { viewportY: 0, getLine: () => ({ translateToString: () => "" }) } },
    onData: () => disposable, onWriteParsed: () => disposable, onScroll: () => disposable, onResize: () => disposable,
  } as unknown as Terminal;
  const frames: Array<(now: number) => void> = [];
  vi.stubGlobal("requestAnimationFrame", vi.fn((callback: (now: number) => void) => { frames.push(callback); return frames.length; }));
  vi.stubGlobal("document", { ...document, createElement: () => ({ getContext: () => context }) });
  const step = vi.spyOn(simulation, "stepTux"), update = vi.spyOn(LemmingeSim.prototype, "update");
  const simulated = (performanceMode: "normal" | "low") => {
    frames.length = 0; step.mockClear(); update.mockClear(); host.cleanups.forEach(cleanup => cleanup()); host.cleanups = [];
    TuxOverlay({ terminal, enabled: true, minutes: 1, count: 1, visible: true, active: true, design, performanceMode });
    vi.advanceTimersByTime(60_000);
    const start = performance.now();
    for (let i = 1; i <= 600; i++) frames.pop()?.(start + i * 1000 / 60);
    const steps = [...step.mock.calls.map(call => call[1]), ...update.mock.calls.map(call => call[0])];
    expect(Math.max(...steps)).toBeLessThanOrEqual(.1);
    return steps.reduce((sum, dt) => sum + dt, 0);
  };
  try {
    for (const mode of ["normal", "low"] as const) { const seconds = simulated(mode); expect(seconds, mode).toBeGreaterThan(9.7); expect(seconds, mode).toBeLessThanOrEqual(10.01); }
  } finally { step.mockRestore(); update.mockRestore(); }
});

it("starts by itself only when enabled, but always on request (#90)", () => {
  const disposable = { dispose: vi.fn() };
  const screen = { clientWidth: 800, clientHeight: 480, offsetLeft: 0, offsetTop: 0 };
  const element = { addEventListener: vi.fn(), removeEventListener: vi.fn(), getClientRects: () => [{}], clientWidth: 800, clientHeight: 480, querySelector: () => screen };
  const terminal = {
    element, cols: 80, rows: 24, options: {},
    buffer: { active: { viewportY: 0, getLine: () => ({ translateToString: () => "" }) } },
    onData: () => disposable, onWriteParsed: () => disposable, onScroll: () => disposable, onResize: () => disposable,
  } as unknown as Terminal;
  const listen = vi.mocked(window.addEventListener);
  TuxOverlay({ terminal, enabled: false, minutes: 1, count: 1, visible: true, active: true, design: "Werklade Dunkel" });
  vi.advanceTimersByTime(300_000);
  expect(requestAnimationFrame).not.toHaveBeenCalled();
  (listen.mock.calls.find(call => call[0] === tuxTestEvent)![1] as () => void)();
  expect(requestAnimationFrame).toHaveBeenCalled();
});

it("places the layers over the terminal text, right of the line-timestamp column (#90)", () => {
  const disposable = { dispose: vi.fn() };
  // The terminal text starts 84 px right of the layers' container (timestamp column); offsetLeft is relative to .xterm.
  const screen = { clientWidth: 800, clientHeight: 480, offsetLeft: 0, offsetTop: 0, getBoundingClientRect: () => ({ left: 184, top: 50 }) };
  (surface as unknown as { parentElement: unknown }).parentElement = { clientLeft: 0, clientTop: 0, getBoundingClientRect: () => ({ left: 100, top: 50 }) };
  const element = { addEventListener: vi.fn(), removeEventListener: vi.fn(), getClientRects: () => [{}], getBoundingClientRect: () => ({ right: 1009 }), clientWidth: 825, clientHeight: 480, querySelector: () => screen };
  const terminal = {
    element, cols: 80, rows: 24, options: {},
    buffer: { active: { viewportY: 0, getLine: () => ({ translateToString: () => "" }) } },
    onData: () => disposable, onWriteParsed: () => disposable, onScroll: () => disposable, onResize: () => disposable,
  } as unknown as Terminal;
  TuxOverlay({ terminal, enabled: true, minutes: 1, count: 1, visible: true, active: true, design: "Werklade Dunkel" });
  vi.advanceTimersByTime(60_000);
  expect(surface.style.width).toBe("825px");
  expect(surface.width).toBe(825);
  expect(surface.style.left).toBe("84px");
  expect(surface.style.top).toBe("0px");
});

it.each([
  [800, 80, 800, 80, 800],
  [800, 80, 825, 82, 825],
  [800, 80, 805, 80, 805],
  [800, 80, -5, 80, 800],
  [800, 80, 0, 80, 800],
  [0, 80, 825, 0, 0],
  [-1, 80, 825, 0, 0],
  [800, 0, 825, 0, 0],
  [800, -1, 825, 0, 0],
])("sizes a %i px grid with %i columns and %i px available (#105)", (grid, cols, available, expectedCols, width) => {
  expect(sceneColumns(grid, cols, available)).toEqual({ cols: expectedCols, width });
});
