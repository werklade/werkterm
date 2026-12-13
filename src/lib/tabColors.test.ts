import { describe, expect, it } from "vitest";
import { contrast, mixColor, normalizeTabColor, resolveTabColor, TAB_PALETTE, tabColorStyle, themeOf } from "./tabColors";

const werklade = {
  dark: { bgTab: "#222c36", bgTabActive: "#33414f", fg: "#e4e7eb" },
  light: { bgTab: "#e4e7eb", bgTabActive: "#ffffff", fg: "#1f2933" },
};

describe("tab colours", () => {
  it.each([
    ["dark", ["#f47067", "#f0c43c", "#7bc96f", "#3fc1c9", "#58a6ff", "#b392f0", "#f778ba", "#9aa5b1"]],
    ["light", ["#c62828", "#9a6700", "#2f7d32", "#00796b", "#1f5fbf", "#6f42c1", "#b3246f", "#616e7c"]],
  ] as const)("resolves the %s palette and preserves contrast in Werklade", (theme, expected) => {
    const vars = werklade[theme];
    expect(themeOf(vars.bgTab)).toBe(theme);
    expect(TAB_PALETTE.map(color => resolveTabColor(color, theme))).toEqual(expected);
    for (const [index, color] of TAB_PALETTE.entries()) {
      for (const active of [false, true]) {
        const base = active ? vars.bgTabActive : vars.bgTab;
        expect(contrast(vars.fg, mixColor(expected[index], base, 0.22))).toBeGreaterThanOrEqual(4.5);
        expect(tabColorStyle(color, vars, active)?.background).toContain(expected[index]);
      }
    }
  });

  it("uses WCAG luminance and contrast with computed RGB values", () => {
    expect(themeOf(" rgb(180, 180, 180) ")).toBe("dark");
    expect(themeOf("rgb(190 190 190)")).toBe("light");
    expect(contrast("#fff", "#000")).toBe(21);
  });

  it("keeps the active line and custom bar when the tint would reduce contrast too far", () => {
    const vars = { bgTab: "#ffffff", bgTabActive: "#ffffff", fg: "#666666" };
    expect(contrast(vars.fg, vars.bgTabActive)).toBeGreaterThan(4.5);
    expect(contrast(vars.fg, mixColor("#000000", vars.bgTabActive, 0.22))).toBeLessThan(4.5);
    expect(tabColorStyle("#000000", vars, true)).toEqual({ "--tab-bar": "#000000" });
    expect(tabColorStyle(undefined, vars, true)).toBeUndefined();
  });

  it("normalizes the palette and six-digit hex only", () => {
    for (const color of TAB_PALETTE) expect(normalizeTabColor(color.toUpperCase())).toBe(color);
    expect(normalizeTabColor("#ABCdEF")).toBe("#abcdef");
    for (const value of ["grey", " red", "red\n", "#abc", "#abcdef\n", "#12345g", "#abcdef00", null, 123, {}]) {
      expect(normalizeTabColor(value)).toBeUndefined();
    }
  });
});
