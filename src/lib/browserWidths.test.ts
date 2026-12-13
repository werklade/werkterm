import { afterEach, expect, it, vi } from "vitest";
import { clampQuickConnect, loadQuickConnectWidth, QUICK_CONNECT_WIDTH_KEY, storeQuickConnectWidth } from "./browserWidths";

afterEach(() => vi.unstubAllGlobals());

it.each([
  [100, 1000, 160],
  [350, 1000, 350],
  [800, 1000, 600],
  [800, 200, 160],
])("clamps Quick Connect width %s in a %s pixel window to %s", (width, windowWidth, expected) => {
  expect(clampQuickConnect(width, windowWidth)).toBe(expected);
});

it.each([null, "", " ", "invalid", "Infinity", "0", "-1"])("follows the sidebar for a stored width of %s", stored => {
  const getItem = vi.fn(() => stored);
  vi.stubGlobal("localStorage", { getItem });
  expect(loadQuickConnectWidth()).toBeNull();
  expect(getItem).toHaveBeenCalledWith(QUICK_CONNECT_WIDTH_KEY);
});

it("persists an independent width and removes it when reset", () => {
  const values = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, value),
    removeItem: (key: string) => values.delete(key),
  });
  storeQuickConnectWidth(240.5);
  expect(values.get(QUICK_CONNECT_WIDTH_KEY)).toBe("240.5");
  expect(loadQuickConnectWidth()).toBe(240.5);
  storeQuickConnectWidth(null);
  expect(values.has(QUICK_CONNECT_WIDTH_KEY)).toBe(false);
  expect(loadQuickConnectWidth()).toBeNull();
});

it("handles unavailable storage", () => {
  const fail = () => { throw new Error("Storage is disabled"); };
  vi.stubGlobal("localStorage", { getItem: fail, setItem: fail, removeItem: fail });
  expect(loadQuickConnectWidth()).toBeNull();
  expect(() => storeQuickConnectWidth(240)).not.toThrow();
  expect(() => storeQuickConnectWidth(null)).not.toThrow();
});
