// Pure, dependency-free parts of the certificate projects (project names and overview view options).
// Kept apart from certs.ts so that settings.ts can validate them without pulling in the Tauri bridge.

export const PROJECT_NAME_MAX = 64;
export type ProjectProblem = "required" | "length" | "chars" | "dot" | "reserved";

// Unicode White_Space exactly as Rust's str::trim sees it. Not String.prototype.trim: that also strips U+FEFF (not White_Space)
// and keeps U+0085 (White_Space), which would make client and backend disagree.
const WHITE_SPACE = "\\t\\n\\v\\f\\r \\u0085\\u00a0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000";
const LEADING = new RegExp(`^[${WHITE_SPACE}]+`);
const TRAILING = new RegExp(`[${WHITE_SPACE}]+$`);
const trimLikeRust = (value: string): string => value.replace(LEADING, "").replace(TRAILING, "");
// Control characters, C1 controls, zero-width and bidi formatting characters, BOM.
const FORBIDDEN_CHARACTERS = /[\u0000-\u001f\u007f-\u009f​-‏‪-‮⁦-⁩﻿]/;
const RESERVED_NAMES = /^(CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|COM[1-9¹²³]|LPT[1-9¹²³])$/i;

/** Names are used as folder names: surrounding white space is dropped before checking and sending. */
export const normalizeProjectName = (value: string): string => trimLikeRust(value);

/** Mirrors the backend rule: not empty, at most 64 characters, none of / \ : * ? " < > | or invisible/control characters, no trailing dot, no reserved device name. */
export function validateProjectName(value: string): ProjectProblem | null {
  const name = normalizeProjectName(value);
  if (!name) return "required";
  if ([...name].length > PROJECT_NAME_MAX) return "length";
  if (FORBIDDEN_CHARACTERS.test(name) || /[\\/:*?"<>|]/.test(name)) return "chars";
  if (name.endsWith(".")) return "dot";
  // Windows reserves the device names with any extension as well ("CON.txt").
  if (name.toLowerCase() === "_archive") return "reserved";
  if (RESERVED_NAMES.test(trimLikeRust(name.split(".")[0]))) return "reserved";
  return null;
}

/** A name exactly as the backend would accept it: valid and already trimmed (used to filter lists offered in selects). */
export const isValidProjectName = (name: string): boolean => validateProjectName(name) === null && normalizeProjectName(name) === name;

/** Shared with the Rust tests: input, and the expected result after trimming and checking. */
export const PROJECT_NAME_CASES: readonly { input: string; trimmed: string; problem: ProjectProblem | null }[] = [
  { input: "Kunde A", trimmed: "Kunde A", problem: null },
  { input: " Kunde　", trimmed: "Kunde", problem: null },
  { input: "\u0085Kunde ", trimmed: "Kunde", problem: null },
  { input: "﻿Kunde", trimmed: "﻿Kunde", problem: "chars" },
  { input: "Kunde​", trimmed: "Kunde​", problem: "chars" },
  { input: "a‮b", trimmed: "a‮b", problem: "chars" },
  { input: "a\u0085b", trimmed: "a\u0085b", problem: "chars" },
  { input: "a\u007fb", trimmed: "a\u007fb", problem: "chars" },
  { input: "   ", trimmed: "", problem: "required" },
  { input: "CONIN$", trimmed: "CONIN$", problem: "reserved" },
  { input: "conout$.txt", trimmed: "conout$.txt", problem: "reserved" },
  { input: "COM¹", trimmed: "COM¹", problem: "reserved" },
  { input: "lpt³.log", trimmed: "lpt³.log", problem: "reserved" },
  { input: "COM0", trimmed: "COM0", problem: null },
  { input: "name.", trimmed: "name.", problem: "dot" },
  { input: "a".repeat(65), trimmed: "a".repeat(65), problem: "length" },
];

export const SORT_KEYS = ["attention", "expiry", "issued", "requested", "domain"] as const;
export const SORT_DIRECTIONS = ["asc", "desc"] as const;
export const GROUP_MODES = ["none", "project", "expiryMonth", "state"] as const;
export type SortKey = typeof SORT_KEYS[number];
export type SortDirection = typeof SORT_DIRECTIONS[number];
export type GroupMode = typeof GROUP_MODES[number];
/** Folder hint: "auto" opens it for an empty main folder; "open"/"closed" is the user's last choice. */
export const GUIDE_MODES = ["auto", "open", "closed"] as const;
export type GuideMode = typeof GUIDE_MODES[number];

/** View choices of the overview; stored per device. */
export interface CertOverviewView { sort: SortKey; direction: SortDirection; group: GroupMode; onlyProblems: boolean; guide: GuideMode }
export const defaultOverviewView: CertOverviewView = { sort: "attention", direction: "asc", group: "none", onlyProblems: false, guide: "auto" };

/** Unknown or malformed parts fall back to the defaults, one by one. */
export function normalizeOverviewView(input: unknown): CertOverviewView {
  const v = input && typeof input === "object" && !Array.isArray(input) ? input as Record<string, unknown> : {};
  const pick = <T extends string>(allowed: readonly T[], value: unknown, fallback: T): T => (allowed as readonly unknown[]).includes(value) ? value as T : fallback;
  return {
    sort: pick(SORT_KEYS, v.sort, defaultOverviewView.sort),
    direction: pick(SORT_DIRECTIONS, v.direction, defaultOverviewView.direction),
    group: pick(GROUP_MODES, v.group, defaultOverviewView.group),
    onlyProblems: typeof v.onlyProblems === "boolean" ? v.onlyProblems : defaultOverviewView.onlyProblems,
    guide: pick(GUIDE_MODES, v.guide, defaultOverviewView.guide),
  };
}
