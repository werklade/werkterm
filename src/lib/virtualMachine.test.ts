import { expect, it, vi } from "vitest";
import { tuxStartsByItself } from "./virtualMachine";
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

it("holds the automatic start back in a virtual machine unless the user allows it (#90)", () => {
  expect(tuxStartsByItself({ tuxEnabled: true, tuxInVm: false }, false)).toBe(true);
  expect(tuxStartsByItself({ tuxEnabled: true, tuxInVm: false }, true)).toBe(false);
  expect(tuxStartsByItself({ tuxEnabled: true, tuxInVm: true }, true)).toBe(true);
  expect(tuxStartsByItself({ tuxEnabled: false, tuxInVm: true }, true)).toBe(false);
});
