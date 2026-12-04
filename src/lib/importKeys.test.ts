import { describe, expect, it } from "vitest";
import { applyKeyOverrides, collectKeyRefs } from "./importKeys";
import type { ImportCandidate, ImportSelection } from "./sessions";

function candidate(key: string, changes: Partial<ImportCandidate> = {}): ImportCandidate {
  return {
    key,
    kind: "ssh",
    name: key,
    folder: "",
    host: "example.test",
    port: 22,
    user: null,
    keyPath: "original",
    oneKey: null,
    duplicateOf: null,
    ...changes,
  };
}

function selection(key: string): ImportSelection {
  return { candidate: candidate(key), user: null, auth: { type: "keyFile", path: "original" } };
}

describe("collectKeyRefs", () => {
  it("counts distinct paths in first-seen order and excludes unrelated candidates", () => {
    expect(collectKeyRefs([
      candidate("first", { keyPath: "first-path" }),
      candidate("second"),
      candidate("third", { keyPath: "first-path" }),
      candidate("telnet", { kind: "telnet" }),
      candidate("one-key", { oneKey: "account" }),
      candidate("empty", { keyPath: "" }),
      candidate("space", { keyPath: " " }),
      candidate("default", { keyPath: null }),
    ])).toEqual([{ path: "first-path", count: 2 }, { path: "original", count: 1 }]);
  });
});

describe("applyKeyOverrides", () => {
  it("prefers the session override, then the shared override, then the original auth path", () => {
    const single = selection("single");
    const shared = selection("shared");
    const original: ImportSelection = {
      ...selection("other"),
      candidate: candidate("other", { keyPath: "another-path" }),
      auth: { type: "keyFile", path: "original-auth-path" },
    };
    expect(applyKeyOverrides([single, shared, original], {
      byPath: { original: "shared-path" },
      byCandidate: { single: "single-path" },
    }).map(item => item.auth)).toEqual([
      { type: "keyFile", path: "single-path" },
      { type: "keyFile", path: "shared-path" },
      original.auth,
    ]);
  });

  it("falls back when overrides are empty or whitespace", () => {
    const input = selection("single");
    expect(applyKeyOverrides([input], {
      byPath: { original: "shared-path" },
      byCandidate: { single: " \t" },
    })[0].auth).toEqual({ type: "keyFile", path: "shared-path" });
    expect(applyKeyOverrides([input], {
      byPath: { original: " " },
      byCandidate: { single: "" },
    })[0].auth).toEqual(input.auth);
  });

  it("leaves telnet, OneKey, default auth, and auth without a referenced path untouched", () => {
    const input = selection("single");
    const selections: ImportSelection[] = [
      { ...input, candidate: candidate("single", { kind: "telnet" }) },
      { ...input, candidate: candidate("single", { oneKey: "account" }) },
      { ...input, auth: { type: "default" } },
      { ...input, candidate: candidate("single", { keyPath: null }) },
    ];
    applyKeyOverrides(selections, {
      byPath: { original: "shared-path" },
      byCandidate: { single: "single-path" },
    }).forEach((item, index) => expect(item).toBe(selections[index]));
  });

  it("creates new selection and auth objects without mutating its inputs", () => {
    const input = selection("single");
    Object.freeze(input.auth);
    Object.freeze(input.candidate);
    Object.freeze(input);
    const byPath = Object.freeze({ original: "shared-path" });
    const [result] = applyKeyOverrides(Object.freeze([input]), { byPath, byCandidate: {} });
    expect(result).not.toBe(input);
    expect(result.auth).not.toBe(input.auth);
    expect(input.auth).toEqual({ type: "keyFile", path: "original" });
    expect(byPath).toEqual({ original: "shared-path" });
  });
});

describe("applyKeyOverrides trimming", () => {
  it("stores replacements without surrounding whitespace", () => {
    const [result] = applyKeyOverrides([selection("one")], { byPath: { original: "  /keys/new  " }, byCandidate: {} });
    expect(result.auth).toEqual({ type: "keyFile", path: "/keys/new" });
  });
});
