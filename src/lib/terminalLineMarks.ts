import type { Language } from "../i18n/core";
import type { PromptMatch } from "./promptHighlight";
import { formatLineTime } from "./lineTimes";
import type { TerminalTheme } from "./terminalThemes";

export type PromptPart = "user" | "host" | "path";
export interface PromptRange { part: PromptPart; x: number; width: number }
export type PromptColors = Record<PromptPart, string>;

/** Decoration columns for the coloured parts of a prompt; the "@" and the prompt character stay uncoloured. */
export function promptDecorationRanges(match: PromptMatch): PromptRange[] {
  const result: PromptRange[] = [];
  const add = (part: PromptPart, span: { start: number; end: number } | null) => {
    if (span && span.end > span.start) result.push({ part, x: span.start, width: span.end - span.start });
  };
  add("user", match.user); add("host", match.host); add("path", match.path);
  return result;
}

/** Minimal view of an xterm buffer line (IBufferLine) needed for the string-offset to cell-column mapping. */
export interface CellLine {
  length: number;
  getCell(x: number): { getWidth(): number; getChars(): string } | undefined;
}
/** Cell column where each character of translateToString() starts and ends (exclusive), indexed by string offset. */
export interface CellMap { starts: number[]; ends: number[] }
/** Mirrors translateToString: zero-width cells (second half of wide characters) add no text, empty cells count as one space. */
export function buildCellMap(line: CellLine): CellMap {
  const starts: number[] = [], ends: number[] = [];
  for (let x = 0; x < line.length; x++) {
    const cell = line.getCell(x);
    if (!cell) break;
    const width = cell.getWidth();
    if (width === 0) continue;
    const length = (cell.getChars() || " ").length;
    for (let i = 0; i < length; i++) { starts.push(x); ends.push(x + width); }
  }
  return { starts, ends };
}
/** Converts string-offset ranges (from matchPrompt) to cell columns; ranges outside the line are dropped. */
export function toCellRanges(ranges: PromptRange[], map: CellMap): PromptRange[] {
  const result: PromptRange[] = [];
  for (const range of ranges) {
    const first = range.x, last = range.x + range.width - 1;
    if (first >= map.starts.length || last >= map.ends.length) continue;
    result.push({ part: range.part, x: map.starts[first], width: map.ends[last] - map.starts[first] });
  }
  return result;
}

function parseHex(color: string): [number, number, number] | null {
  const short = /^#([0-9a-f])([0-9a-f])([0-9a-f])$/i.exec(color);
  if (short) return [short[1], short[2], short[3]].map(c => parseInt(c + c, 16)) as [number, number, number];
  const long = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(color);
  return long ? [long[1], long[2], long[3]].map(c => parseInt(c, 16)) as [number, number, number] : null;
}
/** #rgb / #rrggbb as lowercase #rrggbb (the form xterm decorations accept); null for anything else. */
export function toHex6(color: string): string | null {
  const rgb = parseHex(color);
  return rgb ? `#${rgb.map(c => c.toString(16).padStart(2, "0")).join("")}` : null;
}
function luminance([r, g, b]: [number, number, number]): number {
  const linear = (c: number) => { const s = c / 255; return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4; };
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}
/** WCAG contrast ratio of two #rgb / #rrggbb colours; null when one of them cannot be parsed. */
export function contrastRatio(a: string, b: string): number | null {
  const first = parseHex(a), second = parseHex(b);
  if (!first || !second) return null;
  const [high, low] = [luminance(first), luminance(second)].sort((x, y) => y - x);
  return (high + 0.05) / (low + 0.05);
}

/**
 * First candidate with contrast >= 4.5 against the background. If none reaches it, the best candidate is mixed
 * step by step towards `towards` (the theme foreground) until it does.
 */
export function readableColor(background: string, candidates: string[], towards?: string): string {
  let best = candidates[0], bestRatio = -1;
  for (const candidate of candidates) {
    const ratio = contrastRatio(candidate, background);
    if (ratio === null) continue;
    if (ratio >= 4.5) return candidate;
    if (ratio > bestRatio) { best = candidate; bestRatio = ratio; }
  }
  const from = parseHex(best), to = towards ? parseHex(towards) : null;
  if (!from || !to || bestRatio < 0) return best;
  for (let step = 1; step <= 10; step++) {
    const mixed = `#${from.map((c, i) => Math.round(c + (to[i] - c) * step / 10).toString(16).padStart(2, "0")).join("")}`;
    if ((contrastRatio(mixed, background) ?? 0) >= 4.5) return mixed;
  }
  return towards as string;
}

/** Prompt colours from the ANSI palette of the active theme (red/green/yellow, bright variant or a shade towards the foreground when too weak). */
export function promptColors(theme: TerminalTheme): PromptColors {
  return {
    user: readableColor(theme.background, [theme.red, theme.brightRed], theme.foreground),
    host: readableColor(theme.background, [theme.green, theme.brightGreen], theme.foreground),
    path: readableColor(theme.background, [theme.yellow, theme.brightYellow], theme.foreground),
  };
}

export interface RowInfo { time?: number; wrapped?: boolean }
/** Gutter text per visible row: empty for rows without a recorded time and for wrapped continuation lines. */
export function gutterLabels(rows: RowInfo[], timeFormat?: string, language?: Language): string[] {
  return rows.map(row => row.wrapped || row.time === undefined ? "" : formatLineTime(new Date(row.time), timeFormat, language));
}
