import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  buildManifest, checkNotice, collectLibraries, commonLicenseNames, fenced, isCopyleft,
  licenseNames, renderNotice, runCli, tableCell, writeSources,
} from "./appimage-libraries.mjs";

const ELF = Buffer.from([0x7f, 0x45, 0x4c, 0x46]);
const LIB = "usr/lib/x86_64-linux-gnu";
const DEP5 = "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n";
const tempDirs = [];
afterEach(() => {
  for (const dir of tempDirs.splice(0)) rmSync(dir, { recursive: true, force: true });
});

function fixture() {
  const dir = mkdtempSync(join(tmpdir(), "appimage-libraries-test-"));
  tempDirs.push(dir);
  const root = join(dir, "system");
  const appDir = join(dir, "AppDir");
  const info = "var/lib/dpkg/info";
  const metadata = [];
  function write(base, file, content) {
    const path = join(base, file);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, content);
    return path;
  }
  mkdirSync(join(root, info), { recursive: true });
  function pkg(name, paths, { copyright = DEP5 + "License: MIT\n", source = name, version = "1" } = {}) {
    const architecture = process.platform === "win32" ? "" : ":amd64";
    write(root, `${info}/${name}${architecture}.list`, paths.map(path => "/" + path).join("\n"));
    if (copyright !== null) write(root, `usr/share/doc/${name}/copyright`, copyright);
    metadata.push([name, version, source, version].join("\t"));
  }
  const queryPackages = vi.fn(() => metadata.join("\n"));
  return {
    dir, root, appDir, pkg, queryPackages,
    elf: file => write(appDir, file, ELF),
    system: (file, content = ELF) => write(root, file, content),
    readCommonLicense: name => readFileSync(join(root, "usr/share/common-licenses", name), "utf8"),
    scan: options => collectLibraries({ appDir, root, queryPackages, ...options }),
  };
}

describe("AppDir inventory", () => {
  it("uses the realpath of an unversioned symlink before its development package", () => {
    const f = fixture();
    f.elf("usr/lib/libgio.so");
    const runtime = f.system(`${LIB}/libgio.so.0`);
    symlinkSync(runtime, join(f.root, LIB, "libgio.so"), "file");
    f.pkg("libgio-dev", [`${LIB}/libgio.so`]);
    f.pkg("libgio0", [`${LIB}/libgio.so.0`]);
    expect(f.scan()).toMatchObject([{ name: "libgio0", files: ["usr/lib/libgio.so"] }]);
    expect(f.queryPackages).toHaveBeenCalledExactlyOnceWith(["libgio0"]);
  });

  it("falls back to basenames in nested library paths and prefers runtime packages", () => {
    const f = fixture();
    f.elf("usr/lib/libpulsecommon.so");
    f.elf("usr/lib/libother.so");
    f.pkg("pulse-dev", [`${LIB}/dev/libpulsecommon.so`]);
    f.pkg("pulse", [`${LIB}/pulseaudio/libpulsecommon.so`]);
    f.pkg("other", ["lib/example/libother.so"]);
    expect(f.scan().map(pkg => pkg.name)).toEqual(["other", "pulse"]);
    expect(f.queryPackages).toHaveBeenCalledExactlyOnceWith(["other", "pulse"]);
  });

  it("lists ambiguous, unmapped, and missing-copyright files together", () => {
    const f = fixture();
    for (const name of ["ambiguous", "unmapped", "no-copyright"]) f.elf(`usr/lib/${name}.so`);
    f.pkg("first", [`${LIB}/first/ambiguous.so`]);
    f.pkg("second", [`${LIB}/second/ambiguous.so`]);
    f.pkg("undocumented", [`${LIB}/no-copyright.so`], { copyright: null });
    expect(() => f.scan()).toThrow(
      /usr\/lib\/ambiguous\.so: ambiguous.*first, second[\s\S]*usr\/lib\/unmapped\.so: no dpkg[\s\S]*usr\/lib\/no-copyright\.so: missing copyright/,
    );
  });

  it("skips symlinks, Werkterm binaries, root AppRun files and the notice itself", () => {
    const f = fixture();
    const target = f.elf("usr/bin/werkterm");
    f.elf("usr/bin/werkterm-elevate");
    f.elf("AppRun");
    f.elf("AppRun.wrapped");
    symlinkSync(target, join(f.appDir, "other"), "file");
    writeFileSync(join(f.appDir, "short"), ELF.subarray(0, 3));
    const ignoreFile = f.elf("notice.md");
    expect(f.scan({ ignoreFile })).toEqual([]);
    expect(f.queryPackages).not.toHaveBeenCalled();
  });
});

describe("licenses and notice", () => {
  it("splits, trims and deduplicates DEP-5 identifiers in order", () => {
    expect(licenseNames(DEP5 + "License: MIT or LGPL-2.1 and BSD-2-Clause, Apache-2.0 | GPL-2\nLicense: MIT\n"))
      .toEqual(["MIT", "LGPL-2.1", "BSD-2-Clause", "Apache-2.0", "GPL-2"]);
    expect(licenseNames("License: MIT\n")).toEqual(["see copyright text"]);
  });

  it("detects copyleft conservatively", () => {
    expect(isCopyleft("GNU Lesser General Public License, version 2.1")).toBe(true);
    expect(isCopyleft("License: LGPL-2.1+")).toBe(true);
    expect(isCopyleft("License: MIT or BSD-2-Clause")).toBe(false);
  });

  it("collects unique common license references and strips trailing punctuation", () => {
    expect(commonLicenseNames(["See /usr/share/common-licenses/Apache-2.0.\n(/usr/share/common-licenses/GPL-2),",
      "/usr/share/common-licenses/Apache-2.0; /usr/share/common-licenses/GPL-3+"])).toEqual([
      "Apache-2.0", "GPL-2", "GPL-3+", "LGPL-2.1",
    ]);
  });

  it("escapes table pipes and chooses a fence longer than embedded backticks", () => {
    expect(tableCell("a|b")).toBe("a\\|b");
    expect(fenced("start\r\n`````\r\nend")).toBe("``````\nstart\n`````\nend\n``````");
  });

  it("renders component versions, archives, and license texts", () => {
    const source = "https://example.invalid/src";
    const notice = renderNotice({
      packages: [], sourcesUrl: "https://example.invalid/x.tar",
      components: [
        { name: "Library", version: "2", source, license: "GPL-3", copyleft: true,
          licenseTexts: [], commonLicenses: ["GPL-3"], archive: [{ file: "lib.tar", url: source }] },
        { name: "Tool", version: "", source, license: "none", copyleft: false, licenseTexts: [] },
        { name: "Runtime", version: "1", source, license: "MIT", copyleft: false, licenseTexts: ["LICENSE"] },
      ],
      readCommonLicense: name => `Text of ${name}`,
      readLicenseText: name => `Text of ${name}`,
    });
    expect(notice).toContain(`### Library\n\n- Version: 2\n- License: GPL-3\n- Source: ${source}\n- Copyleft: yes\n- Source archive: contained in the archive above\n\n### Tool`);
    expect(notice).toContain(`### Tool\n\n- License: none\n- Source: ${source}\n- Copyleft: no\n\nNo license text is stated by upstream.`);
    expect(notice).toContain("Text of LICENSE");
    expect(notice).toContain("### GPL-3\n\n```\nText of GPL-3");
  });

  it("renders reproducible LF output and reports discrepancies", () => {
    const f = fixture();
    f.elf("usr/lib/a.so");
    f.elf("usr/lib/b.so");
    f.pkg("aaa", [`${LIB}/a.so`], { source: "src", copyright: DEP5 + "License: LGPL-2.1\r\n" });
    f.pkg("bbb", [`${LIB}/b.so`], { source: "src" });
    for (const name of ["GPL-2", "LGPL-2.1"]) f.system(`usr/share/common-licenses/${name}`, name);
    const packages = f.scan();
    const options = { sourcesUrl: "https://example.invalid/x.tar", components: [], readCommonLicense: f.readCommonLicense };
    const notice = renderNotice({ ...options, packages });
    expect(notice).toBe(renderNotice({ ...options, packages: [...packages].reverse() }));
    expect(notice).toContain("| src | 1 | aaa, bbb | LGPL-2.1, MIT | yes |");
    expect(notice).toContain("### src 1\n\n- usr/lib/a.so\n- usr/lib/b.so");
    expect(notice).not.toContain("\r");
    expect(notice).toMatch(/[^\n]\n$/);
    expect(() => checkNotice(notice, notice, "notice.md")).not.toThrow();
    expect(() => checkNotice(notice.replace("https:", "http:"), notice, "notice.md")).toThrow(
      /--- notice\.md\n\+\+\+ regenerated notice[\s\S]*-"http:[^\n]*\n\+"https:/,
    );
  });
});

it("hashes sorted and deduplicated copyleft source versions", () => {
  const packages = [
    { name: "a", source: "z", sourceVersion: "1", copyleft: true },
    { name: "b", source: "a", sourceVersion: "3", copyleft: true },
    { name: "c", source: "a", sourceVersion: "3", copyleft: true },
    { name: "d", source: "mit", sourceVersion: "4", copyleft: false },
  ];
  const manifest = buildManifest(packages);
  expect(manifest).toEqual(buildManifest([...packages].reverse()));
  expect(manifest.sources).toEqual([{ source: "a", version: "3" }, { source: "z", version: "1" }]);
  expect(manifest.archive).toBe(`Werkterm-appimage-sources-${manifest.hash}.tar`);
  expect(manifest.hash).toMatch(/^[a-f0-9]{12}$/);
  const file = "example.tar";
  const url = "https://example.invalid/example.tar";
  const sha256 = "a".repeat(64);
  const components = [{ name: "Example", archive: [{ file, url, sha256 }, { file: "other.tar", url }] }];
  const withArchives = buildManifest(packages, components);
  expect(withArchives.components).toEqual([{ name: "Example", file, url }, { name: "Example", file: "other.tar", url }]);
  expect(withArchives.hash).toBe(
    createHash("sha256").update(`a 3\ncomponent ${file} ${sha256}\ncomponent other.tar ${url}\nz 1\n`).digest("hex").slice(0, 12),
  );
  components[0].archive[0].sha256 = "b".repeat(64);
  expect(buildManifest(packages, components).hash).not.toBe(withArchives.hash);
});

it("stages flat source archive entries and their inventory using injected downloads", async () => {
  const { dir } = fixture();
  const url = "https://example.invalid/runtime.tar.gz";
  const components = [{ name: "Runtime", version: "1234567", archive: [{
    file: "runtime.tar.gz", url, sha256: createHash("sha256").update("runtime").digest("hex"),
  }, { file: "extra.tar.gz", url: "https://example.invalid/extra.tar.gz" }] }];
  const manifest = buildManifest([{ name: "libfoo", source: "foo", sourceVersion: "1:2", copyleft: true }], components);
  const run = vi.fn((command, args, cwd) => {
    if (command === "apt-get") {
      expect(args).toEqual(["source", "--download-only", "foo=1:2"]);
      writeFileSync(join(cwd, "foo_2.dsc"), "descriptor");
      writeFileSync(join(cwd, "foo_2.orig.tar.gz"), "source");
    } else {
      expect(command).toBe("tar");
      expect(args.slice(2)).toEqual(["--owner=0", "--group=0", "--numeric-owner", "--mtime=@0", "--mode=644",
        "--", "SOURCES.txt", "extra.tar.gz", "foo_2.dsc", "foo_2.orig.tar.gz", "runtime.tar.gz"]);
      expect(readFileSync(join(cwd, "SOURCES.txt"), "utf8")).toBe(
        "foo 1:2\n  foo_2.dsc\n  foo_2.orig.tar.gz\n\ncomponent Runtime 1234567\n  runtime.tar.gz\n  extra.tar.gz\n",
      );
      expect(readFileSync(join(cwd, "runtime.tar.gz"), "utf8")).toBe("runtime");
      writeFileSync(args[1], "archive");
    }
  });
  const fetch = vi.fn(async () => ({ ok: true, arrayBuffer: async () => new TextEncoder().encode("runtime").buffer }));
  const outDir = join(dir, "out");
  expect(await writeSources({ manifest, outDir, components, run, fetch, tempRoot: dir }))
    .toBe(join(outDir, manifest.archive));
  expect(fetch.mock.calls).toEqual([[url], ["https://example.invalid/extra.tar.gz"]]);
});

it.each([
  [{ ok: true, arrayBuffer: async () => new ArrayBuffer(0) }, /SHA-256 mismatch for example.tar/],
  [{ ok: false, status: 404 }, /HTTP 404/],
])("rejects a failed component download (%j)", async (response, error) => {
  const { dir } = fixture();
  const components = [{ name: "Example", version: "1", archive: [{
    url: "https://example.invalid/example.tar", file: "example.tar", sha256: "a".repeat(64),
  }] }];
  const run = vi.fn();
  await expect(writeSources({
    manifest: buildManifest([], components), outDir: join(dir, "out"), components, run,
    fetch: async () => response, tempRoot: dir,
  })).rejects.toThrow(error);
  expect(run).not.toHaveBeenCalled();
});

describe("runtime commit validation", () => {
  const runtimeCommit = "fedfad51acc2860b2916a1eef32ba4a500ff31ef";
  function cli() {
    const { dir, root, appDir } = fixture();
    mkdirSync(appDir);
    writeFileSync(join(dir, "appimage-components.json"), JSON.stringify({ runtimeCommit, components: [] }));
    return (command, ...args) => runCli([command, "--appdir", appDir, ...args], { scriptsDir: dir, root, run: vi.fn() });
  }

  it.each(["manifest", "generate", "check", "sources"])("requires --runtime-commit for %s", async command => {
    await expect(cli()(command)).rejects.toThrow("--runtime-commit is required");
  });

  it.each([runtimeCommit, "fedfad5"])("accepts %s", async commit => {
    expect(JSON.parse(await cli()("manifest", "--runtime-commit", commit))).toEqual(buildManifest([]));
  });

  it.each(["abcdef0", "fedfad"])("rejects %s with instructions to update the component metadata", async commit => {
    await expect(cli()("manifest", "--runtime-commit", commit)).rejects.toThrow(
      `The AppImage uses type2-runtime ${commit}, scripts/appimage-components.json was checked for ${runtimeCommit}. Check scripts/common/install-dependencies.sh of that runtime commit for the libfuse/squashfuse versions and update the file.`,
    );
  });
});
