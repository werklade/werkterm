import { describe, expect, it } from "vitest";
import { isValidProjectName, normalizeProjectName, normalizeOverviewView, PROJECT_NAME_CASES, validateProjectName } from "./certProject";

describe("project name table shared with the backend", () => {
  for (const { input, trimmed, problem } of PROJECT_NAME_CASES) {
    it(`handles ${JSON.stringify(input)}`, () => {
      expect(normalizeProjectName(input)).toBe(trimmed);
      expect(validateProjectName(input)).toBe(problem);
    });
  }
});

describe("trimming", () => {
  it("trims Unicode White_Space like Rust: U+0085 yes, U+FEFF no", () => {
    expect(normalizeProjectName("\u0085 a  ")).toBe("a");
    expect(normalizeProjectName("﻿ a")).toBe("﻿ a");
  });
  it("accepts only trimmed, valid names for selects", () => {
    expect(isValidProjectName("Kunde A")).toBe(true);
    expect(isValidProjectName(" Kunde A")).toBe(false);
    expect(isValidProjectName("a/b")).toBe(false);
    expect(isValidProjectName("")).toBe(false);
  });
});

describe("overview view", () => {
  it("falls back per part", () => {
    expect(normalizeOverviewView({ sort: "domain", direction: "x" })).toEqual({ sort: "domain", direction: "asc", group: "none", onlyProblems: false, guide: "auto" });
  });
  it("keeps the folder hint choice and falls back to auto for old or invalid values", () => {
    for (const guide of ["auto", "open", "closed"] as const) expect(normalizeOverviewView({ guide }).guide).toBe(guide);
    for (const guide of [undefined, true, false, "hidden", 1]) expect(normalizeOverviewView({ guide }).guide).toBe("auto");
  });
});
