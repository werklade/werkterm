import { describe, expect, it } from "vitest";
import { pageTarget, revealTarget, tabScrollState, wheelTarget } from "./tabScroll";

const metrics = { scrollLeft: 50, scrollWidth: 300, clientWidth: 100 };
const wheel = { deltaX: 0, deltaY: 0, deltaMode: 0, ctrlKey: false, shiftKey: false };

describe("tabScrollState", () => {
  it("requires strictly more than one pixel of overflow", () => {
    expect(tabScrollState({ ...metrics, scrollWidth: 101 })).toEqual({
      overflow: false, canLeft: false, canRight: false,
    });
    expect(tabScrollState({ ...metrics, scrollLeft: 0, scrollWidth: 101.25 })).toEqual({
      overflow: true, canLeft: false, canRight: true,
    });
  });

  it("uses a one-pixel tolerance at both edges", () => {
    for (const scrollLeft of [-10, 0.75, 1]) {
      expect(tabScrollState({ ...metrics, scrollLeft })).toEqual({
        overflow: true, canLeft: false, canRight: true,
      });
    }
    for (const scrollLeft of [1.25, 198.75]) {
      expect(tabScrollState({ ...metrics, scrollLeft })).toEqual({
        overflow: true, canLeft: true, canRight: true,
      });
    }
    for (const scrollLeft of [199, 199.25, 210]) {
      expect(tabScrollState({ ...metrics, scrollLeft })).toEqual({
        overflow: true, canLeft: true, canRight: false,
      });
    }
  });
});

describe("pageTarget", () => {
  it("moves by 80 percent in either direction and preserves fractions", () => {
    const m = { ...metrics, scrollLeft: 90.25 };
    expect(pageTarget(m, -1)).toBe(10.25);
    expect(pageTarget(m, 1)).toBe(170.25);
  });

  it("moves by at least one pixel and clamps at both ends", () => {
    expect(pageTarget({ ...metrics, clientWidth: 0.5 }, 1)).toBe(51);
    expect(pageTarget(metrics, -1)).toBe(0);
    expect(pageTarget({ ...metrics, scrollLeft: 180 }, 1)).toBe(200);
    expect(pageTarget({ ...metrics, scrollWidth: 80 }, 1)).toBe(0);
    expect(pageTarget({ ...metrics, scrollLeft: 250 }, -1)).toBe(120);
  });
});

describe("wheelTarget", () => {
  it("uses the signed dominant axis in pixels, including with Shift held", () => {
    expect(wheelTarget(metrics, { ...wheel, deltaX: -10.5, deltaY: 4 })).toBe(39.5);
    expect(wheelTarget(metrics, { ...wheel, deltaX: -2, deltaY: 10.25, shiftKey: true })).toBe(60.25);
    expect(wheelTarget(metrics, { ...wheel, deltaX: -4, deltaY: 4 })).toBe(46);
  });

  it("converts lines and pages and clamps movement", () => {
    expect(wheelTarget(metrics, { ...wheel, deltaY: 2, deltaMode: 1 })).toBe(82);
    expect(wheelTarget(metrics, { ...wheel, deltaX: 0.5, deltaMode: 2 })).toBe(100);
    expect(wheelTarget(metrics, { ...wheel, deltaY: 200 })).toBe(200);
    expect(wheelTarget(metrics, { ...wheel, deltaY: -200 })).toBe(0);
    expect(wheelTarget({ ...metrics, scrollLeft: 199.75 }, { ...wheel, deltaX: 1 })).toBe(200);
  });

  it("returns null without overflow, for zoom, or when the clamped position is unchanged", () => {
    expect(wheelTarget({ ...metrics, scrollWidth: 101 }, { ...wheel, deltaY: 10 })).toBeNull();
    expect(wheelTarget(metrics, { ...wheel, deltaY: 10, ctrlKey: true })).toBeNull();
    expect(wheelTarget(metrics, wheel)).toBeNull();
    expect(wheelTarget({ ...metrics, scrollLeft: -5 }, { ...wheel, deltaY: -10 })).toBeNull();
    expect(wheelTarget({ ...metrics, scrollLeft: 205 }, { ...wheel, deltaY: 10 })).toBeNull();
  });
});

describe("revealTarget", () => {
  it("moves only enough to reveal either clipped edge", () => {
    expect(revealTarget(metrics, { start: 49.5, width: 20 })).toBe(49.5);
    expect(revealTarget(metrics, { start: 130.25, width: 20 })).toBe(50.25);
  });

  it("aligns wide tabs to their start and clamps to the scroll range", () => {
    expect(revealTarget(metrics, { start: 80, width: 125 })).toBe(80);
    expect(revealTarget(metrics, { start: 45, width: 125 })).toBe(45);
    expect(revealTarget(metrics, { start: -15, width: 20 })).toBe(0);
    expect(revealTarget(metrics, { start: 240, width: 120 })).toBe(200);
  });

  it("returns null for a visible tab or when already at the reachable target", () => {
    expect(revealTarget(metrics, { start: 50, width: 100 })).toBeNull();
    expect(revealTarget(metrics, { start: 90, width: 20 })).toBeNull();
    expect(revealTarget(metrics, { start: 50, width: 125 })).toBeNull();
    expect(revealTarget({ ...metrics, scrollLeft: 200 }, { start: 295, width: 10 })).toBeNull();
  });
});

it.each([NaN, Infinity, -Infinity, -10])("treats invalid sizes (%s) as zero", (size) => {
  const invalid = { scrollLeft: NaN, scrollWidth: size, clientWidth: size };
  expect(tabScrollState(invalid)).toEqual({ overflow: false, canLeft: false, canRight: false });
  expect(pageTarget(invalid, 1)).toBe(0);
  expect(pageTarget({ ...metrics, clientWidth: size }, 1)).toBe(51);
  expect(wheelTarget({ ...metrics, clientWidth: size }, { ...wheel, deltaY: 1, deltaMode: 2 })).toBeNull();
  expect(revealTarget(metrics, { start: 155, width: size })).toBe(55);
});
