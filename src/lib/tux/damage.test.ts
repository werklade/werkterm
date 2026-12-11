import { afterEach, describe, expect, it, vi } from "vitest";
import { boundingBox, clearDamage, DamageTracker, deviceRect, imageExtent, MAX_RECTS, mergeOnTiles, TILE, trackedContext, type Matrix, type Rect } from "./damage";
import { createRetroSim } from "./retroSim";
import { drawRetroScene } from "./retroDraw";

const identity: Matrix = { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };

/** Minimal 2D context with a real transform stack; drawing calls are recorded. */
function fakeContext() {
  let m: Matrix = { ...identity };
  const stack: Matrix[] = [];
  const calls: string[] = [];
  const ctx = {
    calls, fillStyle: "", globalAlpha: 1, imageSmoothingEnabled: true,
    getTransform: () => ({ ...m }),
    setTransform: (a: number, b: number, c: number, d: number, e: number, f: number) => { m = { a, b, c, d, e, f }; },
    save: () => { stack.push({ ...m }); },
    restore: () => { m = stack.pop() ?? { ...identity }; },
    scale: (x: number, y: number) => { m = { a: m.a * x, b: m.b * x, c: m.c * y, d: m.d * y, e: m.e, f: m.f }; },
    translate: (x: number, y: number) => { m = { ...m, e: m.a * x + m.c * y + m.e, f: m.b * x + m.d * y + m.f }; },
    fillRect: () => { calls.push("fillRect"); }, clearRect: (...a: number[]) => { calls.push(`clearRect ${a.join(",")}`); }, strokeRect: () => { calls.push("strokeRect"); },
    drawImage: () => { calls.push("drawImage"); }, fill: () => { calls.push("fill"); }, fillText: () => { calls.push("fillText"); },
    beginPath: () => {}, rect: () => {}, clip: () => {}, rotate: () => {},
  };
  return ctx;
}
type Fake = ReturnType<typeof fakeContext>;
const asCtx = (fake: Fake) => fake as unknown as CanvasRenderingContext2D;

afterEach(() => vi.unstubAllGlobals());

describe("damage rectangles (#90)", () => {
  it("maps user rectangles to padded device rectangles under scale, translation and mirroring", () => {
    expect(deviceRect(identity, 10, 20, 5, 5)).toEqual({ x: 8, y: 18, w: 9, h: 9 });
    expect(deviceRect({ a: 2, b: 0, c: 0, d: 2, e: 100, f: 0 }, 10, 10, 4, 4)).toEqual({ x: 118, y: 18, w: 12, h: 12 });
    // Mirrored sprite: scale(-1, 1) after translate(x + w).
    expect(deviceRect({ a: -2, b: 0, c: 0, d: 2, e: 50, f: 0 }, 0, 0, 10, 10)).toEqual({ x: 28, y: -2, w: 24, h: 24 });
  });
  it("merges into a bounding box beyond the limit and falls back to a full redraw for unknown extents", () => {
    const tracker = new DamageTracker();
    // Many small rectangles in two distant corners: tiles near each corner, not one box over the whole screen.
    for (let i = 0; i <= MAX_RECTS; i++) tracker.add(i % 2 ? { x: 1000 + i, y: 600, w: 4, h: 4 } : { x: i, y: 0, w: 4, h: 4 });
    const merged = tracker.take()!;
    expect(merged).toEqual([{ x: 0, y: 0, w: 64, h: TILE }, { x: 992, y: 592, w: 64, h: TILE }]);
    expect(mergeOnTiles([{ x: 0, y: 0, w: 10, h: 10 }, { x: 64, y: 0, w: 10, h: 10 }])).toEqual([{ x: 0, y: 0, w: TILE, h: TILE }, { x: 64, y: 0, w: TILE, h: TILE }]);
    tracker.add({ x: 0, y: 0, w: 0, h: 5 });
    expect(tracker.take()).toEqual([]);
    tracker.add({ x: NaN, y: 0, w: 1, h: 1 });
    expect(tracker.take()).toBeNull();
    expect(tracker.take()).toEqual([]);
    expect(boundingBox([{ x: 5, y: 5, w: 1, h: 1 }, { x: 1, y: 2, w: 2, h: 2 }])).toEqual({ x: 1, y: 2, w: 5, h: 4 });
  });
  it("reads the target area of all three drawImage forms", () => {
    const image = { width: 16, height: 32 } as unknown as CanvasImageSource;
    expect(imageExtent([image, 1, 2])).toEqual([1, 2, 16, 32]);
    expect(imageExtent([image, 1, 2, 3, 4])).toEqual([1, 2, 3, 4]);
    expect(imageExtent([image, 0, 0, 8, 8, 5, 6, 7, 8])).toEqual([5, 6, 7, 8]);
    expect(imageExtent([image, 1])).toBeNull();
  });
  it("records drawn areas, forwards calls and properties, and marks paths and text as full redraws", () => {
    const fake = fakeContext(), tracker = new DamageTracker(), ctx = trackedContext(asCtx(fake), tracker);
    ctx.save(); ctx.scale(2, 2); ctx.fillStyle = "#123456"; ctx.fillRect(1, 1, 2, 2);
    ctx.drawImage({ width: 3, height: 3 } as unknown as CanvasImageSource, 10, 10); ctx.restore();
    expect(fake.fillStyle).toBe("#123456");
    expect(fake.calls).toEqual(["fillRect", "drawImage"]);
    expect(tracker.take()).toEqual([{ x: 0, y: 0, w: 8, h: 8 }, { x: 18, y: 18, w: 10, h: 10 }]);
    ctx.fillText("x", 0, 0);
    expect(tracker.take()).toBeNull();
  });
  it("clears the previous areas in device pixels, or everything without a list", () => {
    const fake = fakeContext();
    fake.scale(2, 2);
    clearDamage(asCtx(fake), [{ x: 3, y: 4, w: 5, h: 6 }], 100, 50);
    clearDamage(asCtx(fake), null, 100, 50);
    expect(fake.calls).toEqual(["clearRect 3,4,5,6", "clearRect 0,0,100,50"]);
    expect(fake.getTransform().a).toBe(2);
  });
});

describe("partial redraw of a Retro Lemminge scene (#90)", () => {
  it("touches only a small part of the terminal per frame", () => {
    vi.stubGlobal("document", { createElement: () => ({ width: 0, height: 0, getContext: () => ({ fillStyle: "", fillRect() {}, clearRect() {}, setTransform() {}, scale() {}, putImageData() {}, createImageData: (w: number, h: number) => ({ data: new Uint8ClampedArray(w * h * 4) }) }) }) });
    const cols = 120, rows = 40, cellWidth = 9, cellHeight = 18;
    const lines = Array.from({ length: rows }, (_, row) => row < 30 ? `drwxr-xr-x 2 user user 4096 Dec 11 09:12 folder-${row}`.padEnd(cols).slice(0, cols) : "");
    let seed = 7;
    const rng = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
    const made = createRetroSim("lemminge", { lines, rows, cols, cellWidth, cellHeight, pixel: 2 }, rng)!;
    expect(made).not.toBeNull();
    const fake = fakeContext(), tracker = new DamageTracker(), ctx = trackedContext(asCtx(fake), tracker);
    const total = cols * cellWidth * rows * cellHeight;
    const shares: number[] = [];
    for (let frame = 0; frame < 600; frame++) {
      made.sim.update(1 / 30);
      ctx.save(); ctx.scale(made.stage.scale, made.stage.scale); drawRetroScene(ctx, made.sim); ctx.restore();
      const rects: Rect[] | null = tracker.take();
      shares.push(rects === null ? 1 : rects.reduce((sum, r) => sum + r.w * r.h, 0) / total);
    }
    const mean = shares.reduce((a, b) => a + b, 0) / shares.length;
    // Before #90 every frame repainted 100 % of the canvas.
    // Measured with 16-px tiles: about 6 % on average, at most about 7 %.
    expect(mean).toBeLessThan(.12);
    expect(Math.max(...shares)).toBeLessThan(.25);
    expect(shares.filter(share => share >= 1).length).toBeLessThan(shares.length / 10);
  });
});
