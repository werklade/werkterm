import { describe, expect, it } from "vitest";
import { formatLineTime, LineTimes } from "./lineTimes";

describe("formatLineTime", () => {
  it.each([
    [0, 0, 0, "00:00:00"],
    [1, 2, 3, "01:02:03"],
    [13, 5, 9, "13:05:09"],
    [23, 59, 59, "23:59:59"],
  ])("formats local time %i:%i:%i as %s", (hours, minutes, seconds, expected) => {
    expect(formatLineTime(new Date(2026, 0, 1, hours, minutes, seconds))).toBe(expected);
  });
});

describe("LineTimes", () => {
  it("keeps the first timestamp for each opaque handle by identity", () => {
    const times = new LineTimes<object>();
    const first = {};
    const second = {};

    expect(times.size).toBe(0);
    expect(times.get(first)).toBeUndefined();
    times.record(first, 0);
    times.record(second, 200);
    times.record(first, 300);

    expect(times.get(first)).toBe(0);
    expect(times.get(second)).toBe(200);
    expect(times.get({})).toBeUndefined();
    expect(times.size).toBe(2);
  });

  it("forgets a handle and lets it be recorded again", () => {
    const times = new LineTimes<string>();
    times.record("line", 100);
    times.forget("missing");
    expect(times.size).toBe(1);

    times.forget("line");
    expect(times.get("line")).toBeUndefined();
    expect(times.size).toBe(0);
    times.record("line", 200);
    expect(times.get("line")).toBe(200);
  });

  it("evicts in insertion order even when timestamps are out of order or a handle is recorded twice", () => {
    const times = new LineTimes<string>(2);
    times.record("first", 300);
    times.record("second", 100);
    times.record("first", 50);
    times.record("third", 200);

    expect(times.get("first")).toBeUndefined();
    expect(times.get("second")).toBe(100);
    expect(times.get("third")).toBe(200);
    expect(times.size).toBe(2);

    times.record("first", 400);
    expect(times.get("second")).toBeUndefined();
    expect(times.get("first")).toBe(400);
  });

  it("retains no entries at zero capacity", () => {
    const times = new LineTimes<number>(0);
    times.record(1, 100);
    expect(times.size).toBe(0);
    expect(times.get(1)).toBeUndefined();
  });

  it("defaults to a capacity of 20,000 entries", () => {
    const times = new LineTimes<number>();
    for (let handle = 0; handle <= 20000; handle++) {
      times.record(handle, handle * 10);
    }

    expect(times.size).toBe(20000);
    expect(times.get(0)).toBeUndefined();
    expect(times.get(1)).toBe(10);
    expect(times.get(20000)).toBe(200000);
  });
});
