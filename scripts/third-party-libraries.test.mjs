import { describe, expect, it } from "vitest";
import { isLicenseAccepted, isLicenseTextFile, renderNpmSection, selectNpmEntries } from "./third-party-libraries.mjs";

describe("isLicenseAccepted", () => {
  const accepted = new Set(["MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "Zlib"]);

  it.each([
    ["MIT", true],
    ["MIT OR Apache-2.0", true],
    ["(MIT AND Zlib)", true],
    ["GPL-3.0", false],
    ["UNLICENSED", false],
    ["GPL-3.0 OR MIT", true],
    ["MIT AND GPL-3.0", false],
    ["(MIT OR GPL-3.0) AND Zlib", true],
    ["(MIT OR GPL-3.0) AND UNLICENSED", false],
    ["Apache-2.0 WITH LLVM-exception", true],
    ["MIT OR", false],
  ])("evaluates %s", (expression, expected) => {
    expect(isLicenseAccepted(expression, accepted)).toBe(expected);
  });
});

describe("selectNpmEntries", () => {
  it("keeps production packages and installed optional packages, including nested packages", () => {
    const lock = {
      lockfileVersion: 3,
      packages: {
        "": { version: "1.0.0" },
        "node_modules/parent": { version: "1.0.0" },
        "node_modules/parent/node_modules/@scope/child": { version: "2.0.0" },
        "node_modules/dev": { version: "1.0.0", dev: true },
        "node_modules/dev-optional": { version: "1.0.0", devOptional: true },
        "node_modules/installed": { version: "1.0.0", optional: true },
        "node_modules/absent": { version: "1.0.0", optional: true },
      },
    };
    const entries = selectNpmEntries(lock, path => path === "node_modules/installed");
    expect(entries.map(({ name, version }) => [name, version])).toEqual([
      ["parent", "1.0.0"],
      ["@scope/child", "2.0.0"],
      ["installed", "1.0.0"],
    ]);
  });
});

describe("renderNpmSection", () => {
  it("groups matching notices and sorts groups and package names independently of input order", () => {
    const packages = [
      { name: "z", version: "2.0.0", license: "MIT", text: "MIT text  \r\n" },
      { name: "b", version: "1.0.0", license: "ISC", text: "ISC text" },
      { name: "a", version: "1.0.0", license: "MIT", text: "MIT text\n" },
    ];
    const expected = [
      "## npm packages",
      "",
      "### ISC",
      "",
      "Used by: b 1.0.0",
      "",
      "```text",
      "ISC text",
      "```",
      "",
      "### MIT",
      "",
      "Used by: a 1.0.0, z 2.0.0",
      "",
      "```text",
      "MIT text",
      "```",
    ].join("\n");
    expect(renderNpmSection(packages)).toBe(expected);
    expect(renderNpmSection([...packages].reverse())).toBe(expected);
  });
});

describe("isLicenseTextFile", () => {
  it("accepts license and notice files with suffixes", () => {
    for (const name of ["LICENSE", "license.md", "LICENSE-MIT", "LICENSE_APACHE-2.0", "COPYING", "NOTICE.txt"]) {
      expect(isLicenseTextFile(name)).toBe(true);
    }
  });

  it("rejects SPDX documents and unrelated files", () => {
    for (const name of ["LICENSE.spdx", "license.SPDX", "licensed.js", "README.md"]) {
      expect(isLicenseTextFile(name)).toBe(false);
    }
  });
});
