import { normalizeServerConnections, type ServerConnection } from "./servers";
import { normalizeNpmConnections, type NpmConnection } from "./npm";
import { getDesign } from "./designs";
import { ansiKeys, importedThemeId, terminalThemes, type TerminalTheme } from "./terminalThemes";
import { emptyPasteRemember, normalizePasteRemember, type PasteRemember } from "./paste";
import { defaultLineTimePattern, normalizeLineTimePattern } from "./lineTimes";
import { t, type LanguageSetting } from "../i18n";
import { defaultOverviewView, normalizeOverviewView, normalizeProjectName, validateProjectName, type CertOverviewView } from "./certProject";
export type UpdateChannelSetting = "stable" | "test";
/** Allowed overall interface sizes in percent (webview zoom). */
export const uiScales = [90, 100, 110, 125, 150] as const;
export type UiScale = typeof uiScales[number];
export type ToolOpening = "tab" | "window";
export interface Settings {
  toolOpening: ToolOpening;
  design: string;
  iconSet: string;
  tuxEnabled: boolean; tuxIdleMinutes: number; tuxCount: number;
  tuxSpeed: "slow" | "normal" | "fast" | "faster"; tuxFall: "slow" | "normal" | "fast"; tuxDig: "off" | "low" | "normal" | "high";
  /** "low": 15 instead of 30 frames per second and at most 2 Tuxes, for weak graphics or busy compositors (#90). Per device (see localOnlyKeys): graphics differ between devices. */
  tuxPerformance: "normal" | "low";
  /** Let the Tux walker start by itself in a virtual machine as well (Linux, per device). */
  tuxInVm: boolean;
  logFolder: string; logAllSessions: boolean; logStripAnsi: boolean; pasteConfirm: import("./paste").PasteConfirm;
  pasteRemember: PasteRemember;
  copyOnSelect: boolean; rightClick: "menu" | "paste";
  confirmCloseSsh: boolean;
  splitMode: "single" | "columns" | "rows" | "quad";
  bars: "menu" | "toolbar" | "both"; toolbarSize: "small" | "standard" | "labels";
  compact: boolean; sidebarVisible: boolean; sidebarRight: boolean; tabNumbers: boolean; tabClose: boolean;
  followTerminalFolder: boolean; shellIntegration: boolean; sshPromptCommand: boolean; monitoring: boolean;
  fontFamily: string; fontSize: number; lineHeight: number; cursorStyle: "block" | "bar" | "underline";
  cursorBlink: boolean; scrollback: number;
  /** Colours user, server and path of a shell prompt in the terminal (decorations only; copied text stays plain). */
  promptHighlight: boolean;
  localHostTitle: boolean;
  sessionHostTitle: boolean;
  /** Shows the arrival time of each terminal line in a column left of the terminal. */
  lineTimestamps: boolean;
  lineTimeFormat: string;
  theme: string; importedTheme?: TerminalTheme;
  editorFontSize: number; editorWrap: boolean; editorTabSize: 2 | 4 | 8; confirmRemoteSave: boolean;
  /** One update check at program start (only pkg.werklade.de, no data sent). On by default since #69; a stored false stays off. */
  updateCheckOnStart: boolean;
  /** Update channel of this device; WERKTERM_UPDATE_CHANNEL overrides it. Per device (see localOnlyKeys). */
  updateChannel: UpdateChannelSetting;
  /** UI language; "system" follows the OS locale. Per device (see localOnlyKeys). */
  language: LanguageSetting;
  /** Overall interface size in percent (webview zoom). Per device (see localOnlyKeys): screens differ between devices. */
  uiScale: UiScale;
  /** Main folder of the certificate tool (one sub folder per request). Per device (see localOnlyKeys): paths differ between devices. */
  certStoreFolder: string;
  /** NPM connections for the certificate overview. Per device (see localOnlyKeys): SSH routes and keyring entries are local. */
  npmConnections: NpmConnection[];
  /** Server scans use device-local SSH sessions and keyring entries. */
  serverConnections: ServerConnection[];
  /** Saved organisation data for certificate requests; synced between devices. */
  certOrgProfiles: CertOrgProfile[];
  /** Profile chosen by hand per store folder: key "project/folder" (or "folder"), value = profile name, "" = explicitly none. A missing key means automatic. Per device (see localOnlyKeys): the keys refer to the device-local certStoreFolder. */
  certProfileAssignments: Record<string, string>;
  /** Sorting, grouping and filter of the certificate overview. Per device (see localOnlyKeys). */
  certOverviewView: CertOverviewView;
}
/** Organisation data of a certificate request, saved under a name; optionally the default profile and linked to a project. */
export interface CertOrgProfile { name: string; organization: string; locality: string; state: string; country: string; isDefault?: boolean; project?: string }
export const maxCertOrgProfiles = 50;
const profileFieldLimit = 64;
/** Keeps only well-formed profiles: strings trimmed and length-limited, unique names, at most 50 entries. */
export function normalizeCertOrgProfiles(input: unknown): CertOrgProfile[] {
  if (!Array.isArray(input)) return [];
  const result: CertOrgProfile[] = [];
  // Control characters are removed first, so a profile can never carry line breaks into the CSR subject.
  const text = (value: unknown, limit = profileFieldLimit) => typeof value === "string" ? [...value].filter(character => { const code = character.charCodeAt(0); return code >= 32 && code !== 127; }).join("").trim().slice(0, limit).trim() : "";
  for (const entry of input) {
    if (result.length >= maxCertOrgProfiles) break;
    if (!entry || typeof entry !== "object" || Array.isArray(entry)) continue;
    const v = entry as Record<string, unknown>;
    const name = text(v.name);
    if (!name || result.some(item => item.name.toLowerCase() === name.toLowerCase())) continue;
    const country = text(v.country).toUpperCase();
    const item: CertOrgProfile = { name, organization: text(v.organization), locality: text(v.locality), state: text(v.state), country: /^[A-Z]{2}$/.test(country) ? country : "" };
    // At most one default: the first one wins.
    if (v.isDefault === true && !result.some(other => other.isDefault)) item.isDefault = true;
    const project = normalizeProjectName(text(v.project, 200));
    if (project && validateProjectName(project) === null) item.project = project;
    result.push(item);
  }
  return result;
}
export const maxCertProfileAssignments = 2000;
const hasControlCharacter = (value: string): boolean => [...value].some(character => { const code = character.charCodeAt(0); return code < 32 || code === 127; });
/** Keeps only plain string pairs: key 1 to 512 and value up to 64 characters, no control characters; beyond 2000 entries the newest (last) ones stay. */
export function normalizeCertProfileAssignments(input: unknown): Record<string, string> {
  if (!input || typeof input !== "object" || Array.isArray(input)) return {};
  const entries: [string, string][] = [];
  for (const [key, value] of Object.entries(input)) {
    if (typeof value !== "string" || key.length === 0 || key.length > 512 || value.length > 64 || hasControlCharacter(key) || hasControlCharacter(value)) continue;
    entries.push([key, value]);
  }
  return Object.fromEntries(entries.slice(-maxCertProfileAssignments));
}
export const defaultSettings: Settings = {
  toolOpening: "tab",
  design: "Werklade Dunkel",
  iconSet: "Werklade",
  tuxEnabled: true, tuxIdleMinutes: 10, tuxCount: 4, tuxSpeed: "normal", tuxFall: "normal", tuxDig: "normal", tuxPerformance: "normal", tuxInVm: false,
  logFolder: "", logAllSessions: false, logStripAnsi: true, pasteConfirm: "multiline", pasteRemember: emptyPasteRemember(),
  copyOnSelect: true, rightClick: "menu",
  confirmCloseSsh: true,
  splitMode: "single",
  bars: "both", toolbarSize: "labels", compact: false, sidebarVisible: true, sidebarRight: false, tabNumbers: false, tabClose: true,
  followTerminalFolder: true, shellIntegration: true, sshPromptCommand: true, monitoring: true,
  fontFamily: '"Cascadia Mono", "DejaVu Sans Mono", monospace', fontSize: 14, lineHeight: 1,
  cursorStyle: "block", cursorBlink: true, scrollback: 1000, promptHighlight: true, localHostTitle: true, sessionHostTitle: false, lineTimestamps: false, lineTimeFormat: defaultLineTimePattern, theme: "design",
  editorFontSize: 14, editorWrap: false, editorTabSize: 4, confirmRemoteSave: true,
  updateCheckOnStart: true,
  updateChannel: "stable",
  language: "system",
  uiScale: 100,
  certStoreFolder: "",
  npmConnections: [],
  serverConnections: [],
  certOrgProfiles: [],
  certProfileAssignments: {},
  certOverviewView: defaultOverviewView,
};
const storageKey = "werkterm.settings";
export function normalizeSettings(input: unknown): Settings {
  const v = input && typeof input === "object" && !Array.isArray(input) ? input as Record<string, unknown> : {};
  const result = { ...defaultSettings, npmConnections: normalizeNpmConnections(v.npmConnections), serverConnections: normalizeServerConnections(v.serverConnections), pasteRemember: normalizePasteRemember(v.pasteRemember), certOrgProfiles: normalizeCertOrgProfiles(v.certOrgProfiles), certProfileAssignments: normalizeCertProfileAssignments(v.certProfileAssignments), certOverviewView: normalizeOverviewView(v.certOverviewView) };
  if (input && typeof input === "object" && !Array.isArray(input)) {
    result.iconSet = typeof v.iconSet === "string" && v.iconSet.trim() ? v.iconSet.slice(0,64) : "Standard";
    result.design = typeof v.design === "string" ? v.design.slice(0,60) : "Werkterm Dunkel";
    if (!("theme" in v)) result.theme = "Werkterm Dunkel";
  }
  for (const key of ["tuxEnabled", "tuxInVm", "copyOnSelect", "logAllSessions", "logStripAnsi", "confirmCloseSsh", "followTerminalFolder", "shellIntegration", "sshPromptCommand", "monitoring", "cursorBlink", "promptHighlight", "localHostTitle", "sessionHostTitle", "lineTimestamps", "editorWrap", "confirmRemoteSave", "compact", "sidebarVisible", "sidebarRight", "tabNumbers", "tabClose", "updateCheckOnStart"] as const) if (typeof v[key] === "boolean") result[key] = v[key];
  for (const [key, min, max] of [["tuxIdleMinutes", 1, 120], ["tuxCount", 1, 8], ["fontSize", 8, 32], ["editorFontSize", 8, 32], ["lineHeight", 1, 2], ["scrollback", 1000, 100000]] as const) {
    const value = v[key]; if (typeof value === "number" && Number.isFinite(value)) result[key] = Math.max(min, Math.min(max, key === "lineHeight" ? value : Math.round(value)));
  }
  result.lineTimeFormat = normalizeLineTimePattern(v.lineTimeFormat);
  if (v.toolOpening === "window") result.toolOpening = v.toolOpening;
  if (v.tuxSpeed === "slow" || v.tuxSpeed === "normal" || v.tuxSpeed === "fast" || v.tuxSpeed === "faster") result.tuxSpeed = v.tuxSpeed;
  if (v.tuxFall === "slow" || v.tuxFall === "normal" || v.tuxFall === "fast") result.tuxFall = v.tuxFall;
  if (v.tuxDig === "off" || v.tuxDig === "low" || v.tuxDig === "normal" || v.tuxDig === "high") result.tuxDig = v.tuxDig;
  if (v.tuxPerformance === "normal" || v.tuxPerformance === "low") result.tuxPerformance = v.tuxPerformance;
  if (v.rightClick === "menu" || v.rightClick === "paste") result.rightClick = v.rightClick;
  if (typeof v.logFolder === "string") result.logFolder = v.logFolder;
  if (typeof v.certStoreFolder === "string") result.certStoreFolder = v.certStoreFolder.slice(0, 1024);
  if (v.updateChannel === "stable" || v.updateChannel === "test") result.updateChannel = v.updateChannel;
  if ((uiScales as readonly unknown[]).includes(v.uiScale)) result.uiScale = v.uiScale as UiScale;
  if (v.language === "system" || v.language === "de" || v.language === "en") result.language = v.language;
  if (v.pasteConfirm === "always" || v.pasteConfirm === "never" || v.pasteConfirm === "multiline") result.pasteConfirm = v.pasteConfirm;
  if (v.splitMode === "single" || v.splitMode === "columns" || v.splitMode === "rows" || v.splitMode === "quad") result.splitMode = v.splitMode;
  if (v.bars === "menu" || v.bars === "toolbar" || v.bars === "both") result.bars = v.bars;
  if (v.toolbarSize === "small" || v.toolbarSize === "standard" || v.toolbarSize === "labels") result.toolbarSize = v.toolbarSize;
  if (typeof v.fontFamily === "string" && v.fontFamily.trim()) result.fontFamily = v.fontFamily.slice(0, 500);
  if (v.cursorStyle === "block" || v.cursorStyle === "bar" || v.cursorStyle === "underline") result.cursorStyle = v.cursorStyle;
  if (v.editorTabSize === 2 || v.editorTabSize === 4 || v.editorTabSize === 8) result.editorTabSize = v.editorTabSize;
  if (v.importedTheme && typeof v.importedTheme === "object") {
    const colors = v.importedTheme as Record<string, unknown>;
    const base = terminalThemes["Werkterm Dunkel"];
    result.importedTheme = { ...base };
    for (const key of [...ansiKeys, "background", "foreground", "cursor", "selectionBackground"] as const) if (typeof colors[key] === "string" && /^#[0-9a-f]{6}$/i.test(colors[key])) result.importedTheme[key] = colors[key];
  }
  if (typeof v.theme === "string" && (v.theme === "design" || Object.prototype.hasOwnProperty.call(terminalThemes, v.theme) || (v.theme === importedThemeId && result.importedTheme))) result.theme = v.theme;
  return result;
}
export function selectedTheme(settings: Settings): TerminalTheme { return settings.theme === "design" ? getDesign(settings.design).terminal : settings.theme === importedThemeId && settings.importedTheme ? settings.importedTheme : terminalThemes[settings.theme] ?? terminalThemes["Werkterm Dunkel"]; }
/** Raw localStorage text. Only a cache: settings.json is the source of truth. */
export function cachedSettingsText(): string | null {
  try { return localStorage.getItem(storageKey); } catch { return null; }
}
/** Synchronous cache read for the very first render (no design flicker). */
export function loadSettings(): Settings {
  try { return normalizeSettings(JSON.parse(cachedSettingsText() ?? "null")); } catch { return { ...defaultSettings }; }
}
/** Writes the localStorage cache only; the file write is done by SettingsSync. */
export function saveSettings(settings: Settings): void { try { localStorage.setItem(storageKey, JSON.stringify(normalizeSettings(settings))); } catch { /* Session settings remain usable. */ } }
/** Settings that describe this device (local paths, language, update channel, interface size). They live in localStorage only, never in settings.json. */
export const localOnlyKeys = ["logFolder", "language", "updateChannel", "uiScale", "certStoreFolder", "certProfileAssignments", "certOverviewView", "npmConnections", "serverConnections", "tuxPerformance", "tuxInVm"] as const;
const isLocalKey = (key: string): boolean => (localOnlyKeys as readonly string[]).includes(key);
/** JSON text of the shared settings file: normalized, without device-local keys. */
export function serializeSettings(settings: Settings): string {
  const shared: Record<string, unknown> = { ...normalizeSettings(settings) };
  for (const key of localOnlyKeys) delete shared[key];
  return JSON.stringify(shared, null, 2);
}
const localValues = (cacheText: string | null): Pick<Settings, typeof localOnlyKeys[number]> => {
  let settings = defaultSettings;
  try { settings = normalizeSettings(JSON.parse(cacheText ?? "null")); } catch { /* Use device defaults. */ }
  const { logFolder, language, updateChannel, uiScale, certStoreFolder, certProfileAssignments, certOverviewView, npmConnections, serverConnections, tuxPerformance, tuxInVm } = settings;
  return { logFolder, language, updateChannel, uiScale, certStoreFolder, certProfileAssignments, certOverviewView, npmConnections, serverConnections, tuxPerformance, tuxInVm };
};

const isPlainObject = (value: unknown): boolean => !!value && typeof value === "object" && !Array.isArray(value);
/** A start check the user turned off stays off even when settings.json is missing and the cache is not migrated (#69). */
const cachedStartCheckOff = (cacheText: string | null): Partial<Settings> => {
  try {
    const parsed: unknown = JSON.parse(cacheText ?? "null");
    return isPlainObject(parsed) && (parsed as Record<string, unknown>).updateCheckOnStart === false ? { updateCheckOnStart: false } : {};
  } catch { return {}; }
};
export type LoadOutcome = { ok: true; settings: Settings; migrated: boolean } | { ok: false; error: string };
/**
 * Merges the settings file with the localStorage cache.
 * File present: it wins (except device-local keys, which come from the cache); an unreadable file is an error
 * (never overwritten with defaults).
 * File absent: only with `allowMigrate` the cache values are adopted once (`migrated`, to be written to the file);
 * otherwise defaults apply and nothing is migrated.
 */
export function interpretLoaded(fileText: string | null, cacheText: string | null, allowMigrate = true): LoadOutcome {
  const local = localValues(cacheText);
  if (fileText !== null) {
    let parsed: unknown;
    try { parsed = JSON.parse(fileText); } catch { return { ok: false, error: t("settings.error.invalidJson") }; }
    if (!isPlainObject(parsed)) return { ok: false, error: t("settings.error.notObject") };
    return { ok: true, settings: { ...normalizeSettings(parsed), ...local }, migrated: false };
  }
  if (cacheText === null || !allowMigrate) return { ok: true, settings: { ...normalizeSettings(null), ...local, ...cachedStartCheckOff(cacheText) }, migrated: false };
  try {
    const parsed: unknown = JSON.parse(cacheText);
    return { ok: true, settings: normalizeSettings(parsed), migrated: isPlainObject(parsed) };
  } catch { return { ok: true, settings: normalizeSettings(null), migrated: false }; }
}

/**
 * Three-way merge after a write conflict: keys the user changed here (mine vs. base, top level; pasteRemember
 * per session entry) win, everything else is taken from the file as it is now (theirs). Without a known base
 * every key that differs from theirs counts as changed here.
 */
export function mergeSettings(base: Settings | null, mine: Settings, theirs: Settings): Settings {
  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
  const reference = (base ?? theirs) as unknown as Record<string, unknown>;
  const own = mine as unknown as Record<string, unknown>;
  const result: Record<string, unknown> = { ...theirs };
  for (const key of new Set([...Object.keys(own), ...Object.keys(reference)])) {
    if (key === "pasteRemember") continue;
    if (isLocalKey(key)) { result[key] = own[key]; continue; }
    if (same(own[key], reference[key])) continue;
    if (own[key] === undefined) delete result[key]; else result[key] = own[key];
  }
  const before = (base ?? theirs).pasteRemember;
  const global = same(mine.pasteRemember.global, before.global) ? theirs.pasteRemember.global : mine.pasteRemember.global;
  const sessions = { ...theirs.pasteRemember.sessions };
  for (const id of new Set([...Object.keys(mine.pasteRemember.sessions), ...Object.keys(before.sessions)])) {
    const mineEntry = mine.pasteRemember.sessions[id];
    if (same(mineEntry, before.sessions[id])) continue;
    if (mineEntry === undefined) delete sessions[id]; else sessions[id] = mineEntry;
  }
  result.pasteRemember = { global, sessions };
  return { ...normalizeSettings(result), logFolder: mine.logFolder, language: mine.language, updateChannel: mine.updateChannel, uiScale: mine.uiScale, certStoreFolder: mine.certStoreFolder, certProfileAssignments: mine.certProfileAssignments, certOverviewView: mine.certOverviewView, tuxPerformance: mine.tuxPerformance, tuxInVm: mine.tuxInVm, npmConnections: mine.npmConnections, serverConnections: mine.serverConnections };
}
