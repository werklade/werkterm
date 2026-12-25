import { ansiKeys, terminalThemes, type TerminalTheme } from "./terminalThemes";
import { t, type TextKey } from "../i18n";
import { luminance, mixColor, parseColor, relativeLuminance } from "./colorCodes";
import werkladeTokens from "../brand/werklade.tokens.json";
import { retroDesignDefs, type RetroDesignDef } from "./retroDesigns";
export const uiTokens = ["bg-content", "bg-app", "bg-panel", "bg-panel-alt", "bg-toolbar", "bg-menubar", "bg-input", "bg-hover", "bg-active", "bg-tab", "bg-tab-active", "fg-primary", "fg-secondary", "fg-muted", "fg-inverse", "accent", "accent-hover", "accent-hover-fill", "border", "border-strong", "focus-ring", "danger", "warning", "success", "on-accent", "monitor-ok", "monitor-warn", "monitor-critical", "selection", "backdrop", "shadow", "warning-bg", "error-bg", "indent-guide", "diff-added", "diff-deleted", "diff-added-text", "diff-deleted-text"] as const;
export const editorTokens = ["keyword", "string", "comment", "number", "function", "type", "variable", "property", "operator", "tag", "attribute", "meta", "invalid", "gutter-fg", "active-line", "selection", "cursor"] as const;
export type UiToken = typeof uiTokens[number];
export type EditorToken = typeof editorTokens[number];
export interface Design {
    name: string;
    ui: Record<UiToken, string>;
    terminal: TerminalTheme;
    editor: Record<EditorToken, string>;
}
export interface StoredDesign {
    id: string;
    design: Design;
}
const baseUi: Record<UiToken, string> = {
    "bg-content": "#000000",
    "bg-app": "#1e1e1e",
    "bg-panel": "#252526",
    "bg-panel-alt": "#2d2d2e",
    "bg-toolbar": "#333333",
    "bg-menubar": "#444444",
    "bg-input": "#2a2a2a",
    "bg-hover": "#3c3c3c",
    "bg-active": "#4b4b4b",
    "bg-tab": "#333333",
    "bg-tab-active": "#5e5e5e",
    "fg-primary": "#d4d4d4",
    "fg-secondary": "#a9b7c6",
    "fg-muted": "#7a7a7a",
    "fg-inverse": "#1e1e1e",
    "accent": "#1769ff",
    "accent-hover": "#3d84ff",
    "accent-hover-fill": "#3d84ff",
    "border": "#2a2a2a",
    "border-strong": "#3c3c3c",
    "focus-ring": "#1769ff",
    "danger": "#f44747",
    "warning": "#e3961a",
    "success": "#00b452",
    "on-accent": "#ffffff",
    "monitor-ok": "#00b452",
    "monitor-warn": "#e3961a",
    "monitor-critical": "#f44747",
    "selection": "#3c3c3c",
    "backdrop": "#00000099",
    "shadow": "#00000088",
    "warning-bg": "#e3961a20",
    "error-bg": "#591c1c",
    "indent-guide": "#7a7a7a40",
    "diff-added": "#254e37",
    "diff-deleted": "#602c36",
    "diff-added-text": "#35724b",
    "diff-deleted-text": "#8a3d4b"
};
const makeEditor = (values: string[]) => Object.fromEntries(editorTokens.map((key, i) => [key, values[i]])) as Record<EditorToken, string>;
const oldEditor = makeEditor(["#c678dd", "#98c379", "#829b7a", "#d19a66", "#61afef", "#e5c07b", "#abb2bf", "#e06c75", "#56b6c2", "#e06c75", "#d19a66", "#c678dd", "#ffffff", "#999999", "#ffffff0b", "#3c3c3c", "#1769ff"]);
// Werklade designs come from the werklade/design tokens (copy in src/brand, update via npm run sync-design).
function fromTokens(id: keyof typeof werkladeTokens.themes): Design {
    const theme = werkladeTokens.themes[id];
    return { name: theme.name, ui: { ...baseUi, ...theme.ui }, terminal: { ...theme.terminal } as TerminalTheme, editor: { ...theme.editor } as Record<EditorToken, string> };
}
// Retro designs live in the app (retroDesigns.ts); derived UI and editor tokens follow from their palette.
function fromRetro(def: RetroDesignDef): Design {
    const u = def.ui, t = def.terminal;
    const ui = {
        ...baseUi, ...u,
        "accent-hover-fill": u["accent-hover"], "monitor-ok": u.success, "monitor-warn": u.warning, "monitor-critical": u.danger,
        "warning-bg": `${u.warning}20`, "error-bg": `${u.danger}20`, "indent-guide": `${u["fg-muted"]}40`,
    } as Record<UiToken, string>;
    const editor = makeEditor([t.magenta, t.green, u["fg-muted"], t.yellow, t.blue, t.brightYellow, t.foreground, t.red, t.cyan, t.red, t.yellow, t.brightMagenta, u.danger, u["fg-muted"], "#ffffff0b", t.selectionBackground as string, t.cursor as string]);
    return { name: def.name, ui, terminal: { ...t }, editor };
}
export const builtInDesigns: Record<string, Design> = {
    "Werkterm Dunkel": { name: "Werkterm Dunkel", ui: baseUi, terminal: { ...terminalThemes["Werkterm Dunkel"] }, editor: oldEditor },
    "Werklade Dunkel": fromTokens("dark"),
    "Werklade Hell": fromTokens("light"),
    ...Object.fromEntries(retroDesignDefs.map(def => [def.name, fromRetro(def)])),
};
const colorPattern = /^#[0-9a-f]{6}([0-9a-f]{2})?$/i;
export function normalizeDesign(input: unknown, fallback: Design = builtInDesigns["Werklade Dunkel"]): Design {
  const value = input && typeof input === "object" ? input as Record<string, unknown> : {};
  function group<T extends string>(input: unknown, base: Record<T, string>): Record<T, string> {
    const colors = input && typeof input === "object" ? input as Record<string, unknown> : {};
    return Object.fromEntries(Object.keys(base).map(key => [key,
      typeof colors[key] === "string" && colorPattern.test(colors[key]) ? colors[key] : base[key as T],
    ])) as Record<T, string>;
  }
  const terminalFallback = Object.fromEntries([...ansiKeys, "background", "foreground", "cursor", "selectionBackground"]
    .map(key => [key, fallback.terminal[key as keyof TerminalTheme] as string]));
  const ui = group(value.ui, fallback.ui);
  // Designs saved before accent-hover-fill existed keep their own hover colour for the button fill.
  const storedUi = value.ui && typeof value.ui === "object" ? value.ui as Record<string, unknown> : {};
  const valid = (key: string) => typeof storedUi[key] === "string" && colorPattern.test(storedUi[key] as string);
  if (valid("accent-hover") && !valid("accent-hover-fill")) ui["accent-hover-fill"] = ui["accent-hover"];
  return {
    name: typeof value.name === "string" && value.name.trim() ? value.name.trim().slice(0, 60) : fallback.name,
    ui, terminal: group(value.terminal, terminalFallback) as TerminalTheme,
    editor: group(value.editor, fallback.editor),
  };
}
/**
 * Built-in design an own design most likely started from: the one sharing the most colors. Design files do not
 * record their origin, so this also covers copies made by older versions. A tie goes to "Werklade Dunkel".
 */
export function designOrigin(design: Design): Design {
  const colors = (d: Design) => (["ui", "terminal", "editor"] as const).flatMap(group => Object.entries(d[group]).map(([key, color]) => [`${group}.${key}`, String(color).toLowerCase()] as const));
  const own = new Map(colors(design));
  const shared = (candidate: Design) => colors(candidate).filter(([key, color]) => own.get(key) === color).length;
  const start = normalizeDesign(builtInDesigns["Werklade Dunkel"]);
  return Object.values(builtInDesigns).map(candidate => normalizeDesign(candidate)).reduce((best, candidate) => shared(candidate) > shared(best) ? candidate : best, start);
}
const users = new Map<string, Design>();
export const designsChangedEvent = "werkterm-designs-changed";
function changed() {
  if (typeof window !== "undefined") window.dispatchEvent(new Event(designsChangedEvent));
}
export function registerUserDesign(id: string, design: Design) { users.set(id, normalizeDesign(design)); changed(); }
export function unregisterUserDesign(id: string) { users.delete(id); changed(); }
export function getUserDesigns(): StoredDesign[] { return [...users].map(([id, design]) => ({ id, design })); }
export interface DesignDiff { added: StoredDesign[]; updated: StoredDesign[]; removed: string[] }
/** Compares registered user designs with a fresh list from disk (designs normalized like registerUserDesign). */
export function diffUserDesigns(current: readonly StoredDesign[], fresh: readonly StoredDesign[]): DesignDiff {
  const before = new Map(current.map(item => [item.id, item.design]));
  const after = new Map(fresh.map(item => [item.id, normalizeDesign(item.design)]));
  const diff: DesignDiff = { added: [], updated: [], removed: [] };
  for (const [id, design] of after) {
    const old = before.get(id);
    if (!old) diff.added.push({ id, design });
    else if (JSON.stringify(old) !== JSON.stringify(design)) diff.updated.push({ id, design });
  }
  diff.removed = [...before.keys()].filter(id => !after.has(id));
  return diff;
}
let designWrites = 0;
/**
 * Marks an own write to designs/ as outstanding (debounce, create, rename, delete). While any is outstanding the
 * focus check does not sync designs, so a half-saved own state is never replaced by the file on disk.
 * Returns the release function; calling it more than once has no further effect.
 */
export function beginDesignWrite(): () => void {
  designWrites++;
  let released = false;
  return () => { if (!released) { released = true; designWrites--; } };
}
export const designWritesPending = (): boolean => designWrites > 0;
export interface DesignSync { changed: boolean; activeChanged: boolean; activeRemoved: boolean; missing: string | null }
/**
 * Applies a fresh list from disk to the registered user designs: new ones are registered, changed ones replaced,
 * missing ones unregistered. `active` is the design name from the settings. If the active user design is missing
 * from the list, it is kept the first time (`missing` names it, the caller checks again later), because the file
 * may be half synced or renamed before settings.json arrives. Only when it is missing again (`missingBefore`
 * equals `active`) it is removed and reported as `activeRemoved`; getDesign then falls back to the default design.
 */
export function syncUserDesigns(fresh: readonly StoredDesign[], active: string, missingBefore: string | null = null): DesignSync {
  const before = getUserDesigns();
  const builtIn = Object.prototype.hasOwnProperty.call(builtInDesigns, active);
  const oldActive = builtIn ? undefined : before.find(item => item.design.name === active);
  const diff = diffUserDesigns(before, fresh);
  const gone = !!oldActive && !fresh.some(item => normalizeDesign(item.design).name === active);
  const keep = gone && missingBefore !== active ? oldActive.id : null;
  if (keep) {
    diff.removed = diff.removed.filter(id => id !== keep);
    diff.updated = diff.updated.filter(item => item.id !== keep);
  }
  const missing = keep ? active : null;
  if (diff.added.length + diff.updated.length + diff.removed.length === 0) return { changed: false, activeChanged: false, activeRemoved: false, missing };
  for (const id of diff.removed) users.delete(id);
  for (const { id, design } of [...diff.added, ...diff.updated]) users.set(id, design);
  const now = builtIn ? undefined : getUserDesigns().find(item => item.design.name === active)?.design;
  changed();
  return { changed: true, activeChanged: !!now && JSON.stringify(oldActive?.design) !== JSON.stringify(now), activeRemoved: !!oldActive && !now, missing };
}
export function getDesign(name: string): Design {
  return (Object.prototype.hasOwnProperty.call(builtInDesigns, name) ? builtInDesigns[name] : undefined)
    ?? [...users.values()].find(design => design.name === name) ?? builtInDesigns["Werklade Dunkel"];
}
const designLabels: Record<string, TextKey> = { "Werkterm Dunkel": "design.name.werktermDark", "Werklade Dunkel": "design.name.werkladeDark", "Werklade Hell": "design.name.werkladeLight", "Retro Lemminge": "design.name.retroLemminge", "Retro Gerüst": "design.name.retroGeruest", "Retro Hüpfer": "design.name.retroHuepfer" };
/** Display name of a design id: built-in names are translated, user-created names are shown as they are. */
export function designLabel(id: string): string {
  return Object.prototype.hasOwnProperty.call(designLabels, id) ? t(designLabels[id]) : id;
}
export function designColorScheme(design: Design): "light" | "dark" {
  return luminance(parseColor(design.ui["bg-app"])!) > 140 ? "light" : "dark";
}
export function applyDesign(design: Design) {
  const root = document.documentElement;
  for (const [key, value] of Object.entries(design.ui)) root.style.setProperty(`--${key}`, value);
  for (const [key, value] of Object.entries(design.editor)) root.style.setProperty(`--editor-${key}`, value);
  for (const [key, value] of Object.entries(design.terminal)) {
    const name = ({ background: "bg", foreground: "fg", selectionBackground: "selection" } as Record<string, string>)[key]
      ?? key.replace(/[A-Z]/g, character => `-${character.toLowerCase()}`);
    root.style.setProperty(`--term-${name}`, value as string);
  }
  root.style.colorScheme = designColorScheme(design);
}
export function contrastRatio(foreground: string, background: string): number {
  const bg = parseColor(background)!;
  const fg = mixColor(parseColor(foreground)!, bg);
  const a = relativeLuminance(fg), b = relativeLuminance(bg);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}
