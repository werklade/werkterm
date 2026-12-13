import type { Language } from "../i18n/core";

export const defaultLineTimePattern = "HH:mm:ss";
export const maxLineTimePatternLength = 40;

export function normalizeLineTimePattern(value: unknown): string {
  if (typeof value !== "string" || /\p{Cc}/u.test(value)) return defaultLineTimePattern;
  const pattern = value.trim();
  return pattern && pattern.length <= maxLineTimePatternLength ? pattern : defaultLineTimePattern;
}

type NameToken = "MMMM" | "MMM" | "dddd" | "ddd";
const localizedNames: Record<Language, Partial<Record<NameToken, string[]>>> = { de: {}, en: {} };

function lineTimeName(date: Date, token: NameToken, language: Language): string {
  const month = token === "MMMM" || token === "MMM";
  const short = token === "MMM" || token === "ddd";
  const names = localizedNames[language][token] ??= (() => {
    const formatter = new Intl.DateTimeFormat(language === "de" ? "de-DE" : "en-US", {
      [month ? "month" : "weekday"]: short ? "short" : "long",
      timeZone: "UTC",
    });
    return Array.from({ length: month ? 12 : 7 }, (_, index) => {
      // January 2, 2000 was a Sunday.
      const name = formatter.format(Date.UTC(2000, month ? index : 0, month ? 15 : 2 + index));
      return language === "de" && short ? name.replace(/\.$/, "") : name;
    });
  })();
  return names[month ? date.getMonth() : date.getDay()];
}

export function formatLineTime(date: Date, pattern = defaultLineTimePattern, language: Language = "de"): string {
  const pad = (part: number, length = 2) => String(part).padStart(length, "0");
  const hour = date.getHours();
  const hour12 = hour % 12 || 12;
  const parts = {
    yyyy: pad(date.getFullYear(), 4), yy: pad(date.getFullYear() % 100),
    MM: pad(date.getMonth() + 1), M: date.getMonth() + 1,
    dd: pad(date.getDate()), d: date.getDate(),
    HH: pad(hour), H: hour, hh: pad(hour12), h: hour12,
    mm: pad(date.getMinutes()), m: date.getMinutes(),
    ss: pad(date.getSeconds()), s: date.getSeconds(), tt: hour < 12 ? "AM" : "PM",
  };
  // Match doubled quotes, quoted spans, and then tokens in longest-first order.
  return pattern.replace(/''|'(?:''|[^'])*(?:'|$)|yyyy|yy|MMMM|MMM|MM|M|dddd|ddd|dd|d|HH|H|hh|h|mm|m|ss|s|tt/g, token => {
    if (token === "''") return "'";
    if (token.startsWith("'")) return token.slice(1).replace(/''|'$/g, quote => quote === "''" ? "'" : "");
    if (token === "MMMM" || token === "MMM" || token === "dddd" || token === "ddd") return lineTimeName(date, token, language);
    return String(parts[token as keyof typeof parts]);
  });
}

// East Asian wide/fullwidth characters and pictographs take two terminal cells (wcwidth 2).
const wideChar = /[\u1100-\u115F\u2E80-\u303E\u3041-\u33FF\u3400-\u4DBF\u4E00-\u9FFF\uA000-\uA4CF\uAC00-\uD7A3\uF900-\uFAFF\uFE30-\uFE4F\uFF00-\uFF60\uFFE0-\uFFE6\u{1F300}-\u{1F64F}\u{1F900}-\u{1F9FF}\u{20000}-\u{3FFFD}]/u;

/** Width of `text` in terminal cells (the gutter uses the terminal font, so `ch` is one cell). */
export function cellWidth(text: string): number {
  let width = 0;
  for (const char of text) width += wideChar.test(char) ? 2 : 1;
  return width;
}

export function lineTimeWidth(pattern: string, language: Language): number {
  if (pattern === defaultLineTimePattern) return 8;
  let width = 0;
  for (let month = 0; month < 12; month++) {
    const weekdays = new Set<number>();
    for (let year = 2000; weekdays.size < 7; year++) {
      const date = new Date(year, month, 28, 12, 59, 59);
      if (weekdays.has(date.getDay())) continue;
      weekdays.add(date.getDay());
      for (let hour = 0; hour < 24; hour++) {
        date.setHours(hour, 59, 59);
        width = Math.max(width, cellWidth(formatLineTime(date, pattern, language)));
      }
    }
  }
  return width;
}

export class LineTimes<H> {
  private readonly times = new Map<H, number>();
  private readonly maxSize: number;

  constructor(maxSize = 20000) {
    this.maxSize = maxSize >= 0 ? Math.floor(maxSize) : 0;
  }

  record(handle: H, time: number): void {
    if (this.times.has(handle)) return;

    this.times.set(handle, time);
    if (this.times.size > this.maxSize) {
      const oldest = this.times.keys().next();
      if (!oldest.done) this.times.delete(oldest.value);
    }
  }

  get(handle: H): number | undefined {
    return this.times.get(handle);
  }

  forget(handle: H): void {
    this.times.delete(handle);
  }

  get size(): number {
    return this.times.size;
  }
}
