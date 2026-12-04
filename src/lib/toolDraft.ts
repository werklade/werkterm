import { createContext, createElement, useCallback, useContext, useLayoutEffect, useRef, useState, type ReactNode, type SetStateAction } from "react";
import { KEY_CHOICES } from "./certs";
import type { ToolName } from "./toolTabs";

export type DraftFields = Record<string, unknown>;
export interface ToolDraft {
  version: 1;
  tool: ToolName;
  fields: DraftFields;
}

type Validator = (value: unknown) => boolean;
const isRecord = (value: unknown): value is DraftFields =>
  value !== null && typeof value === "object" && !Array.isArray(value);
const string: Validator = value => typeof value === "string";
const boolean: Validator = value => typeof value === "boolean";
const integer: Validator = value => Number.isInteger(value);
const strings: Validator = value => Array.isArray(value) && value.every(string);
const oneOf = (...choices: unknown[]): Validator => value => choices.includes(value);

// Project objects onto their declared fields so extra properties never enter a draft.
function pick(value: unknown, shape: Record<string, Validator>): DraftFields | undefined {
  if (!isRecord(value)) return;
  const entries = Object.entries(shape).map(([key, valid]) => {
    const field = Object.prototype.hasOwnProperty.call(value, key) ? value[key] : undefined;
    return { key, field, valid: valid(field) };
  });
  if (!entries.every(entry => entry.valid)) return;
  return Object.fromEntries(entries.filter(entry => entry.field !== undefined).map(({ key, field }) => [key, field]));
}

const viewSource = (value: unknown) => {
  if (!isRecord(value)) return;
  const base = { kind: oneOf("file", "remote", "wsl"), path: string };
  switch (value.kind) {
    case "file": return pick(value, base);
    case "wsl": return pick(value, { ...base, distro: string });
    case "remote": return pick(value, {
      ...base, id: integer, sessionTitle: title => title === undefined || string(title),
    });
  }
};

const tunnelEditor = (value: unknown) => {
  const editor = pick(value, {
    id: string, name: string, kind: oneOf("local", "remote", "dynamic"),
    session_id: string, bind_address: string, bind_port: integer,
    target_host: string, target_port: port => port === null || integer(port),
    autostart: boolean, reconnect: boolean, allow_public: boolean,
  });
  if (editor) return { ...editor, allow_public: false };
};

type FieldReader = (value: unknown) => unknown;
const checked = (valid: Validator): FieldReader => value => valid(value) ? value : undefined;
const text = checked(string);
const flag = checked(boolean);
const schema: Record<ToolName, Record<string, FieldReader>> = {
  ascii: { query: text, extended: flag },
  ports: { query: text, sort: value => pick(value, {
    key: oneOf("protocol", "address", "port", "pid", "process"), ascending: boolean,
  }) },
  keygen: { kind: checked(oneOf("ed25519", "rsa")), bits: checked(oneOf(3072, 4096)), comment: text },
  tunnels: { editing: tunnelEditor },
  certificates: {
    tab: checked(oneOf("overview", "request", "view", "server")),
    "view.source": viewSource,
    "server.host": text, "server.port": text, "server.sni": text,
    "request.kind": checked(oneOf("single", "multi", "wildcard")),
    "request.domain": text, "request.includeWww": flag,
    "request.extraNames": checked(strings), "request.extraInput": text,
    "request.org": value => pick(value, { organization: string, locality: string, state: string, country: string }),
    "request.profile": text, "request.project": text, "request.keyId": checked(oneOf(...KEY_CHOICES.map(choice => choice.id))),
    "overview.query": text, "overview.archiveOpen": flag,
    "overview.collapsed": checked(strings), "overview.guide": checked(oneOf(null, true, false)),
  },
};

function draftFits(draft: ToolDraft): boolean | null {
  try {
    return new TextEncoder().encode(JSON.stringify(draft)).length <= 64 * 1024;
  } catch (error) {
    if (import.meta.env.DEV) console.error("Could not serialize tool draft", error);
    return null;
  }
}

function projectToolDraft(tool: ToolName, draft: unknown): ToolDraft | null {
  if (!isRecord(draft) || draft.version !== 1 || draft.tool !== tool || !isRecord(draft.fields)) return null;
  const fields: DraftFields = {};
  for (const [key, read] of Object.entries(schema[tool])) {
    if (!Object.prototype.hasOwnProperty.call(draft.fields, key)) continue;
    const value = read(draft.fields[key]);
    if (value !== undefined) fields[key] = value;
  }
  return { version: 1, tool, fields };
}

export function normalizeToolDraft(tool: ToolName, draft: unknown): ToolDraft | null {
  const projected = projectToolDraft(tool, draft);
  return projected && draftFits(projected) ? projected : null;
}

interface ToolDraftState {
  initial: DraftFields;
  register(key: string, getLatest: () => unknown): () => void;
  readonly edited?: boolean;
  markEdited?(): void;
}

export const ToolDraftContext = createContext<ToolDraftState | null>(null);

export function createToolDraft(initial: DraftFields = {}) {
  const fields = new Map<string, () => unknown>();
  return {
    initial,
    /** Set once a field changed through its setter, i.e. by the user rather than by restoring. */
    edited: false,
    markEdited() { this.edited = true; },
    register(key: string, getLatest: () => unknown) {
      if (fields.has(key)) {
        if (import.meta.env.DEV) console.error(`Duplicate tool draft field: ${key}`);
        return () => {};
      }
      fields.set(key, getLatest);
      return () => { fields.delete(key); };
    },
    collect(): DraftFields {
      return Object.fromEntries(Array.from(fields, ([key, getLatest]) => [key, getLatest()]));
    },
  };
}

export class ToolDraftTooLarge extends Error {
  constructor() {
    super("TOOL_DRAFT_TOO_LARGE");
  }
}

export function collectToolDraft(tool: ToolName, instance: ReturnType<typeof createToolDraft> | undefined) {
  if (!instance) return null;
  const draft = { version: 1, tool, fields: instance.collect() };
  const projected = projectToolDraft(tool, draft);
  if (!projected) return null;
  const fits = draftFits(projected);
  if (fits === false) throw new ToolDraftTooLarge();
  return fits ? projected : null;
}

export function ToolDraftProvider({ instance, children }: { instance: ToolDraftState; children: ReactNode }) {
  return createElement(ToolDraftContext.Provider, { value: instance }, children);
}

export function seedToolDraft<T>(initial: DraftFields, key: string, fallback: T, validate?: Validator): T {
  if (!Object.prototype.hasOwnProperty.call(initial, key)) return fallback;
  const value = initial[key];
  const matches = validate ?? (candidate => {
    if (fallback === null) return candidate === null;
    if (Array.isArray(fallback)) return Array.isArray(candidate);
    if (typeof fallback === "object") return isRecord(candidate);
    return typeof candidate === typeof fallback;
  });
  return matches(value) ? value as T : fallback;
}

/**
 * State of one draft field. The setter marks the draft as edited when the value changes; the third
 * element restores a value programmatically (e.g. a suggestion from the backend) without doing so.
 */
export function useToolDraft<T>(key: string, fallback: T, validate?: Validator) {
  const instance = useContext(ToolDraftContext);
  const [value, setValue] = useState<T>(() => seedToolDraft(instance?.initial ?? {}, key, fallback, validate));
  const latest = useRef(value);
  useLayoutEffect(() => { latest.current = value; }, [value]);
  useLayoutEffect(() => instance?.register(key, () => latest.current), [instance, key]);
  const edit = useCallback((next: SetStateAction<T>) => setValue(previous => {
    const value = typeof next === "function" ? (next as (previous: T) => T)(previous) : next;
    if (!Object.is(value, previous)) instance?.markEdited?.();
    return value;
  }), [instance]);
  return [value, edit, setValue] as const;
}
