import { mixColor as composite, parseColor, relativeLuminance } from "./colorCodes";

export const TAB_PALETTE = ["red", "yellow", "green", "teal", "blue", "violet", "pink", "gray"] as const;
type Theme = "dark" | "light";
const shades: Record<(typeof TAB_PALETTE)[number], Record<Theme, string>> = {
  red: { dark: "#f47067", light: "#c62828" },
  yellow: { dark: "#f0c43c", light: "#9a6700" },
  green: { dark: "#7bc96f", light: "#2f7d32" },
  teal: { dark: "#3fc1c9", light: "#00796b" },
  blue: { dark: "#58a6ff", light: "#1f5fbf" },
  violet: { dark: "#b392f0", light: "#6f42c1" },
  pink: { dark: "#f778ba", light: "#b3246f" },
  gray: { dark: "#9aa5b1", light: "#616e7c" },
};

export function normalizeTabColor(value: unknown): string | undefined {
  if (typeof value !== "string") return undefined;
  const color = value.toLowerCase();
  if (TAB_PALETTE.some(name => name === color) || (color.length === 7 && /^#[0-9a-f]{6}$/.test(color))) return color;
}

export function resolveTabColor(color: string, theme: Theme): string {
  const name = TAB_PALETTE.find(name => name === color);
  return name ? shades[name][theme] : color;
}

export function themeOf(bgTab: string): Theme {
  const bg = parseColor(bgTab.trim());
  return bg && relativeLuminance(bg) >= 0.5 ? "light" : "dark";
}

export function contrast(a: string, b: string): number {
  const foreground = parseColor(a.trim());
  const background = parseColor(b.trim());
  if (!foreground || !background || background.a !== 1) return NaN;
  const first = relativeLuminance(composite(foreground, background));
  const second = relativeLuminance(background);
  return (Math.max(first, second) + 0.05) / (Math.min(first, second) + 0.05);
}

export function mixColor(color: string, base: string, share: number): string {
  const first = parseColor(color.trim());
  const second = parseColor(base.trim());
  if (!first || !second) return "";
  const weight = first.a * share;
  const baseWeight = second.a * (1 - share);
  const alpha = weight + baseWeight;
  if (!alpha) return "rgba(0, 0, 0, 0)";
  const channels = (["r", "g", "b"] as const).map(key => (first[key] * weight + second[key] * baseWeight) / alpha);
  return `rgba(${channels.join(", ")}, ${alpha})`;
}

/**
 * Inline style of a coloured tab: `--tab-bar` feeds the 3 px bar drawn by `.tab.tab-colored::after` (above the tab button,
 * so hover does not hide it); the tint is only set while the tab text keeps 4.5:1. The active tab's orange line stays in CSS.
 */
export function tabColorStyle(color: string | undefined, vars: { bgTab: string; bgTabActive: string; fg: string }, active: boolean): { "--tab-bar": string; background?: string } | undefined {
  const normalized = normalizeTabColor(color);
  if (!normalized) return undefined;
  const shade = resolveTabColor(normalized, themeOf(vars.bgTab));
  if (contrast(vars.fg, mixColor(shade, active ? vars.bgTabActive : vars.bgTab, 0.22)) >= 4.5) {
    return { "--tab-bar": shade, background: `color-mix(in srgb, ${shade} 22%, var(--${active ? "bg-tab-active" : "bg-tab"}))` };
  }
  return { "--tab-bar": shade };
}
