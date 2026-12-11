import { describe, expect, it, vi } from "vitest";
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
import { Num } from "./MonitorBar";

describe("monitor bar numbers (#99)", () => {
  it("reserves a fixed width in digits and aligns the value to the right", () => {
    const element = Num({ chars: 3, children: "9" });
    expect(element.props.className).toBe("monitor-num");
    expect(element.props.style).toEqual({ minWidth: "3ch" });
    expect(element.props.children).toBe("9");
  });
});
