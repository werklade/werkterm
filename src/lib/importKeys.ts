import type { ImportCandidate, ImportSelection } from "./sessions";

export interface KeyRef {
  path: string;
  count: number;
}

export function collectKeyRefs(candidates: readonly ImportCandidate[]): KeyRef[] {
  const refs = new Map<string, KeyRef>();
  for (const { kind, oneKey, keyPath } of candidates) {
    if (kind === "telnet" || oneKey || !keyPath?.trim()) continue;
    const ref = refs.get(keyPath);
    if (ref) ref.count += 1;
    else refs.set(keyPath, { path: keyPath, count: 1 });
  }
  return [...refs.values()];
}

export interface KeyOverrides {
  byPath: Record<string, string>;
  byCandidate: Record<string, string>;
}

function readOverride(overrides: Record<string, string>, key: string): string | undefined {
  if (!Object.prototype.hasOwnProperty.call(overrides, key)) return undefined;
  return overrides[key].trim() || undefined;
}

export function applyKeyOverrides(
  selections: readonly ImportSelection[],
  overrides: KeyOverrides,
): ImportSelection[] {
  return selections.map(selection => {
    const { auth, candidate } = selection;
    if (candidate.kind === "telnet" || auth.type !== "keyFile" || candidate.keyPath === null || candidate.oneKey !== null) {
      return selection;
    }
    const path = readOverride(overrides.byCandidate, candidate.key)
      ?? readOverride(overrides.byPath, candidate.keyPath)
      ?? auth.path;
    return { ...selection, auth: { ...auth, path } };
  });
}
