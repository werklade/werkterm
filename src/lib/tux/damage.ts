// Partial redraw for the Tux overlay (#90): instead of clearing and repainting the whole canvas every frame, only the
// areas drawn in the previous frame are cleared. The browser and the desktop compositor then update small regions.

/** Device-pixel rectangle. */
export interface Rect { x: number; y: number; w: number; h: number }
/** 2D affine transform as returned by CanvasRenderingContext2D.getTransform(). */
export interface Matrix { a: number; b: number; c: number; d: number; e: number; f: number }

/** More rectangles than this are merged on a tile grid, so distant areas do not become one large box. */
export const MAX_RECTS = 48;
/** Tile size of that grid, in device pixels. */
export const TILE = 16;
/** Beyond this many recorded rectangles a frame counts as a full redraw (bounds the bookkeeping). */
const MAX_RECORDED = 4096;
/** Margin against antialiasing and rounding at the edges, in device pixels. */
const PAD = 2;

/** Axis-aligned device rectangle around (x, y, w, h) under the transform m, rounded outwards with a margin. */
export function deviceRect(m: Matrix, x: number, y: number, w: number, h: number): Rect {
  const xs: number[] = [], ys: number[] = [];
  for (const [px, py] of [[x, y], [x + w, y], [x, y + h], [x + w, y + h]]) {
    xs.push(m.a * px + m.c * py + m.e);
    ys.push(m.b * px + m.d * py + m.f);
  }
  const left = Math.floor(Math.min(...xs)) - PAD, top = Math.floor(Math.min(...ys)) - PAD;
  return { x: left, y: top, w: Math.ceil(Math.max(...xs)) + PAD - left, h: Math.ceil(Math.max(...ys)) + PAD - top };
}

export function boundingBox(rects: Rect[]): Rect {
  const left = Math.min(...rects.map(r => r.x)), top = Math.min(...rects.map(r => r.y));
  const right = Math.max(...rects.map(r => r.x + r.w)), bottom = Math.max(...rects.map(r => r.y + r.h));
  return { x: left, y: top, w: right - left, h: bottom - top };
}

/**
 * Many rectangles become the tiles they touch, joined into horizontal runs per tile row. Overlapping
 * sprites and scattered props then cost about their own area instead of the box around all of them.
 */
export function mergeOnTiles(rects: Rect[], tile = TILE): Rect[] {
  const rows = new Map<number, Set<number>>();
  for (const r of rects) {
    for (let ty = Math.floor(r.y / tile); ty * tile < r.y + r.h; ty++) {
      let row = rows.get(ty);
      if (!row) rows.set(ty, row = new Set());
      for (let tx = Math.floor(r.x / tile); tx * tile < r.x + r.w; tx++) row.add(tx);
    }
  }
  const result: Rect[] = [];
  for (const [ty, columns] of [...rows].sort((a, b) => a[0] - b[0])) {
    const sorted = [...columns].sort((a, b) => a - b);
    let start = sorted[0], previous = sorted[0];
    for (const tx of [...sorted.slice(1), Number.NaN]) {
      if (tx === previous + 1) { previous = tx; continue; }
      result.push({ x: start * tile, y: ty * tile, w: (previous - start + 1) * tile, h: tile });
      start = previous = tx;
    }
  }
  return result;
}

/** Collects what one frame drew. `full` means: something without a known extent was drawn (paths, text). */
export class DamageTracker {
  private rects: Rect[] = [];
  private full = false;
  add(rect: Rect): void {
    if (this.full) return;
    // Unknown extent (NaN, infinite): be safe and redraw everything.
    if (![rect.x, rect.y, rect.w, rect.h].every(Number.isFinite)) { this.markFull(); return; }
    if (!(rect.w > 0 && rect.h > 0)) return;
    this.rects.push(rect);
    if (this.rects.length > MAX_RECORDED) this.markFull();
  }
  markFull(): void { this.full = true; this.rects = []; }
  /** The areas of this frame (null: the whole canvas) and a fresh start for the next frame. */
  take(): Rect[] | null {
    const result = this.full ? null : this.rects.length > MAX_RECTS ? mergeOnTiles(this.rects) : this.rects;
    this.rects = []; this.full = false;
    return result;
  }
}

type Ctx = CanvasRenderingContext2D;
type ImageArgs = [CanvasImageSource & { width?: number | SVGAnimatedLength; height?: number | SVGAnimatedLength }, ...number[]];
const RECT_METHODS = new Set(["fillRect", "strokeRect", "clearRect"]);
/** Drawing calls without a cheap extent; they make the frame a full redraw. */
const FULL_METHODS = new Set(["fill", "stroke", "fillText", "strokeText", "putImageData"]);

/** The extent drawImage covers in user space, for its 3-, 5- and 9-argument forms. */
export function imageExtent(args: ImageArgs): [number, number, number, number] | null {
  const [image, ...n] = args;
  const size = (value: unknown) => (typeof value === "number" ? value : NaN);
  if (n.length === 2) return [n[0], n[1], size(image.width), size(image.height)];
  if (n.length === 4) return [n[0], n[1], n[2], n[3]];
  if (n.length === 8) return [n[4], n[5], n[6], n[7]];
  return null;
}

/** A context that records every drawn area in `tracker` and forwards everything to `ctx`. */
export function trackedContext(ctx: Ctx, tracker: DamageTracker): Ctx {
  const record = (x: number, y: number, w: number, h: number) => tracker.add(deviceRect(ctx.getTransform(), x, y, w, h));
  return new Proxy(ctx, {
    get(target, property) {
      const value = Reflect.get(target, property, target);
      if (typeof value !== "function") return value;
      const name = String(property);
      if (RECT_METHODS.has(name)) return (x: number, y: number, w: number, h: number) => { record(x, y, w, h); return value.call(target, x, y, w, h); };
      if (name === "drawImage") return (...args: ImageArgs) => {
        const extent = imageExtent(args);
        if (extent) record(...extent); else tracker.markFull();
        return (value as (...a: unknown[]) => void).apply(target, args);
      };
      if (FULL_METHODS.has(name)) return (...args: unknown[]) => { tracker.markFull(); return (value as (...a: unknown[]) => unknown).apply(target, args); };
      return value.bind(target);
    },
    set(target, property, value) { return Reflect.set(target, property, value, target); },
  });
}

/** Clears what the previous frame drew (null: everything), in device pixels independent of the current transform. */
export function clearDamage(ctx: Ctx, previous: Rect[] | null, width: number, height: number): void {
  ctx.save();
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  if (previous === null) ctx.clearRect(0, 0, width, height);
  else for (const r of previous) ctx.clearRect(r.x, r.y, r.w, r.h);
  ctx.restore();
}
