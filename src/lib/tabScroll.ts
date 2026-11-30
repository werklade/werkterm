export interface TabScrollMetrics {
  scrollLeft: number;
  scrollWidth: number;
  clientWidth: number;
}

export interface TabScrollState {
  overflow: boolean;
  canLeft: boolean;
  canRight: boolean;
}

const EDGE_TOLERANCE = 1;

function finiteOrZero(value: number): number {
  return Number.isFinite(value) ? value : 0;
}

function clamp(position: number, max: number): number {
  return Math.min(max, Math.max(0, position));
}

function scrollRange(m: TabScrollMetrics) {
  const viewport = Math.max(0, finiteOrZero(m.clientWidth));
  const max = Math.max(0, finiteOrZero(m.scrollWidth) - viewport);
  const current = clamp(finiteOrZero(m.scrollLeft), max);
  return { viewport, max, current };
}

export function tabScrollState(m: TabScrollMetrics): TabScrollState {
  const { max, current } = scrollRange(m);
  const overflow = max > EDGE_TOLERANCE;
  return {
    overflow,
    canLeft: overflow && current > EDGE_TOLERANCE,
    canRight: overflow && max - current > EDGE_TOLERANCE,
  };
}

export function pageTarget(m: TabScrollMetrics, direction: -1 | 1): number {
  const { viewport, max, current } = scrollRange(m);
  return clamp(current + direction * Math.max(1, viewport * 0.8), max);
}

export function wheelTarget(
  m: TabScrollMetrics,
  event: { deltaX: number; deltaY: number; deltaMode: number; ctrlKey: boolean; shiftKey: boolean },
): number | null {
  const { viewport, max, current } = scrollRange(m);
  if (max <= EDGE_TOLERANCE || event.ctrlKey) return null;

  const x = finiteOrZero(event.deltaX);
  const y = finiteOrZero(event.deltaY);
  // Use the reported axes even when Shift is held.
  const delta = Math.abs(x) >= Math.abs(y) ? x : y;
  const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? viewport : 1;
  const target = clamp(current + delta * unit, max);
  return target === current ? null : target;
}

export function revealTarget(
  m: TabScrollMetrics,
  tab: { start: number; width: number },
): number | null {
  const { viewport, max, current } = scrollRange(m);
  const start = finiteOrZero(tab.start);
  const width = Math.max(0, finiteOrZero(tab.width));
  const leftmost = start + (width - viewport);
  const position = width > viewport ? start : Math.min(start, Math.max(current, leftmost));
  const target = clamp(position, max);
  return target === current ? null : target;
}
