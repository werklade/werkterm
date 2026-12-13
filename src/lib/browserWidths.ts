export const DEFAULT_PANEL_WIDTH = 260;
export interface ColumnWidths { name: number; size: number; modified: number }
export const DEFAULT_COLUMNS: ColumnWidths = { name: 100, size: 65, modified: 110 };
export function loadWidth(key: string, fallback: number): number {
  try { const value = Number(localStorage.getItem(key)); return Number.isFinite(value) && value > 0 ? value : fallback; }
  catch { return fallback; }
}
export function storeWidth(key: string, value: number) {
  try { localStorage.setItem(key, String(value)); } catch { /* Storage can be disabled. */ }
}
export function clampPanel(width: number, windowWidth: number) {
  return Math.max(260, Math.min(windowWidth * .6, width));
}

export const QUICK_CONNECT_MIN_WIDTH = 160;
export const QUICK_CONNECT_WIDTH_KEY = "werkterm.quickConnect.width";

export function clampQuickConnect(width: number, windowWidth: number): number {
  return Math.max(QUICK_CONNECT_MIN_WIDTH, Math.min(windowWidth * .6, width));
}

export function loadQuickConnectWidth(): number | null {
  return loadWidth(QUICK_CONNECT_WIDTH_KEY, 0) || null;
}

export function storeQuickConnectWidth(width: number | null) {
  if (width !== null) storeWidth(QUICK_CONNECT_WIDTH_KEY, width);
  else {
    try { localStorage.removeItem(QUICK_CONNECT_WIDTH_KEY); } catch { /* Storage can be disabled. */ }
  }
}
