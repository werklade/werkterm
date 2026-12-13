import { describe, expect, it } from "vitest";
import { builtInDesigns } from "./designs";
import { matchPrompt } from "./promptHighlight";
import { defaultSettings, interpretLoaded, normalizeSettings } from "./settings";
import { terminalThemes } from "./terminalThemes";
import { buildCellMap, toCellRanges, type CellLine, contrastRatio, gutterLabels, promptColors, promptDecorationRanges, readableColor, toHex6 } from "./terminalLineMarks";

describe("prompt and timestamp settings", () => {
  it("defaults: highlight on, timestamps off, also for files without the keys", () => {
    expect(defaultSettings).toMatchObject({ promptHighlight: true, lineTimestamps: false });
    expect(normalizeSettings({ cursorBlink: false })).toMatchObject({ promptHighlight: true, lineTimestamps: false });
    const loaded = interpretLoaded('{"scrollback":2000}', null);
    expect(loaded.ok && loaded.settings).toMatchObject({ promptHighlight: true, lineTimestamps: false, scrollback: 2000 });
  });
  it("keeps stored booleans and ignores other types", () => {
    expect(normalizeSettings({ promptHighlight: false, lineTimestamps: true })).toMatchObject({ promptHighlight: false, lineTimestamps: true });
    expect(normalizeSettings({ promptHighlight: "no", lineTimestamps: 1 })).toMatchObject({ promptHighlight: true, lineTimestamps: false });
  });
});

describe("promptDecorationRanges", () => {
  it("colours user, host and path but not the at sign", () => {
    const match = matchPrompt("root@srv:/var/www# ls");
    expect(match).not.toBeNull();
    expect(promptDecorationRanges(match!)).toEqual([
      { part: "user", x: 0, width: 4 },
      { part: "host", x: 5, width: 3 },
      { part: "path", x: 9, width: 8 },
    ]);
  });
  it("omits an empty path", () => {
    const match = matchPrompt("[root@srv ~]# ");
    expect(promptDecorationRanges(match!).map(r => r.part)).toEqual(["user", "host", "path"]);
    const noPath = { user: { start: 0, end: 1 }, at: { start: 1, end: 2 }, host: { start: 2, end: 3 }, path: null };
    expect(promptDecorationRanges(noPath).map(r => r.part)).toEqual(["user", "host"]);
  });
});

describe("cell mapping with wide characters", () => {
  const fakeLine = (text: string): CellLine => {
    const cells: { w: number; c: string }[] = [];
    for (const ch of text) {
      const wide = ch.charCodeAt(0) > 0x2e80;
      cells.push({ w: wide ? 2 : 1, c: ch });
      if (wide) cells.push({ w: 0, c: "" });
    }
    const length = cells.length + 3;
    return { length, getCell: x => cells[x] ? { getWidth: () => cells[x].w, getChars: () => cells[x].c } : x < length ? { getWidth: () => 1, getChars: () => "" } : undefined };
  };
  it("colours the whole path in cells, not string characters", () => {
    const text = "root@srv:/目录# ";
    const match = matchPrompt(text)!;
    const mapped = toCellRanges(promptDecorationRanges(match), buildCellMap(fakeLine(text)));
    expect(mapped).toEqual([
      { part: "user", x: 0, width: 4 },
      { part: "host", x: 5, width: 3 },
      { part: "path", x: 9, width: 5 },
    ]);
  });
  it("is the identity for narrow text and drops ranges beyond the line", () => {
    const ranges = [{ part: "user" as const, x: 0, width: 4 }, { part: "path" as const, x: 50, width: 3 }];
    expect(toCellRanges(ranges, buildCellMap(fakeLine("root@srv:~# ")))).toEqual([{ part: "user", x: 0, width: 4 }]);
  });
});

describe("colours", () => {
  it("computes WCAG contrast", () => {
    expect(contrastRatio("#000000", "#ffffff")).toBeCloseTo(21, 0);
    expect(contrastRatio("nope", "#ffffff")).toBeNull();
  });
  it("normalizes hex colours", () => {
    expect(toHex6("#ABC")).toBe("#aabbcc");
    expect(toHex6("#112233")).toBe("#112233");
    expect(toHex6("red")).toBeNull();
  });
  it("prefers the bright variant when the normal one is too weak", () => {
    expect(readableColor("#000000", ["#cd3131", "#f44747"])).toBe("#f44747");
    expect(readableColor("#000000", ["#1e9d38", "#6a9955"])).toBe("#1e9d38");
  });
  it("shades towards the foreground when no candidate is readable", () => {
    const mixed = readableColor("#ffffff", ["#2f8a3a", "#3fa34d"], "#202020");
    expect(contrastRatio(mixed, "#ffffff")!).toBeGreaterThanOrEqual(4.5);
  });
  it("reaches 4.5:1 on the Werkterm and Werklade themes (dark and light)", () => {
    const themes = [terminalThemes["Werkterm Dunkel"], terminalThemes["Hell"], builtInDesigns["Werklade Dunkel"].terminal, builtInDesigns["Werklade Hell"].terminal];
    for (const theme of themes) {
      for (const color of Object.values(promptColors(theme))) expect(contrastRatio(color, theme.background)!).toBeGreaterThanOrEqual(4.5);
    }
  });
});

describe("gutterLabels", () => {
  it("shows times, leaves unknown and wrapped rows blank", () => {
    const time = new Date(2026, 0, 2, 3, 4, 5).getTime();
    expect(gutterLabels([{ time }, {}, { time, wrapped: true }])).toEqual(["03:04:05", "", ""]);
  });
});

it("formats recorded gutter rows with the selected pattern and language", () => {
  const time = new Date(2026, 0, 4, 13, 5, 9).getTime();
  const rows = [{ time }, {}, { time, wrapped: true }];
  expect(gutterLabels(rows, "dddd h:mm tt", "en")).toEqual(["Sunday 1:05 PM", "", ""]);
  expect(gutterLabels(rows, "dddd HH:mm", "de")).toEqual(["Sonntag 13:05", "", ""]);
});
