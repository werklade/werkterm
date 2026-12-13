// Generates the AppImage-only library notice and corresponding-source archive.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join, relative, resolve, sep, posix } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

export const MULTIARCH = "x86_64-linux-gnu";
const ELF_MAGIC = Buffer.from([0x7f, 0x45, 0x4c, 0x46]);
const EXCLUDED = ["usr/bin/werkterm", "usr/bin/werkterm-elevate", "AppRun", "AppRun.wrapped"];
const COMPARE = (a, b) => a < b ? -1 : a > b ? 1 : 0;
const lf = text => text.replace(/\r\n?/g, "\n");

export function walkElfFiles(appDir, ignoreFile) {
  const files = [];
  const header = Buffer.alloc(4);
  function walk(dir, prefix) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const file = join(dir, entry.name);
      const rel = prefix + entry.name;
      if (entry.isDirectory()) walk(file, rel + "/");
      if (!entry.isFile() || EXCLUDED.includes(rel) || file === ignoreFile) continue;
      const fd = fs.openSync(file, "r");
      try {
        if (fs.readSync(fd, header, 0, header.length, 0) === header.length && header.equals(ELF_MAGIC)) {
          files.push(rel);
        }
      } finally {
        fs.closeSync(fd);
      }
    }
  }
  walk(resolve(appDir), "");
  return files.sort();
}

export function readDpkgIndex(infoDir) {
  const paths = new Map();
  const basenames = new Map();
  for (const file of fs.readdirSync(infoDir).sort()) {
    if (!file.endsWith(".list")) continue;
    const pkg = file.slice(0, -5).split(":")[0];
    for (const path of lf(fs.readFileSync(join(infoDir, file), "utf8")).split("\n")) {
      if (!path.startsWith("/")) continue;
      if (!paths.has(path)) paths.set(path, new Set());
      paths.get(path).add(pkg);
      if (!/^\/(?:usr\/)?lib\//.test(path)) continue;
      const name = posix.basename(path);
      if (!basenames.has(name)) basenames.set(name, new Set());
      basenames.get(name).add(pkg);
    }
  }
  return { paths, basenames };
}

export function candidatePaths(rel, triplet = MULTIARCH) {
  const name = posix.basename(rel);
  const multiarchLib = `/usr/lib/${triplet}/`;
  const paths = new Set();
  if (rel.startsWith(multiarchLib.slice(1))) paths.add("/" + rel);
  if (rel.startsWith("usr/lib/")) {
    paths.add(multiarchLib + rel.slice("usr/lib/".length));
    paths.add("/" + rel);
  }
  paths.add(multiarchLib + name);
  paths.add(`/lib/${triplet}/${name}`);
  return [...paths];
}

function selectPackage(packages) {
  if (!packages?.size) return undefined;
  const runtime = [...packages].filter(pkg => !pkg.endsWith("-dev"));
  const preferred = runtime.length ? runtime : [...packages];
  if (preferred.length > 1) throw new Error(`ambiguous package ownership (${preferred.sort().join(", ")})`);
  return preferred[0];
}

export function mapLibrary(rel, { root, index, triplet }) {
  for (const candidate of candidatePaths(rel, triplet)) {
    const file = join(root, candidate);
    if (!fs.existsSync(file)) continue;
    const real = relative(root, fs.realpathSync(file)).split(sep).join("/");
    const pkg = selectPackage(index.paths.get("/" + real))
      ?? selectPackage(index.paths.get(candidate));
    if (pkg) return pkg;
  }
  const pkg = selectPackage(index.basenames.get(posix.basename(rel)));
  if (!pkg) throw new Error("no dpkg package found");
  return pkg;
}

export function parsePackageMetadata(text) {
  return new Map(lf(text).trimEnd().split("\n").filter(Boolean).map(line => {
    const [name, version, source, sourceVersion] = line.split("\t");
    return [name, { name, version, source: source || name, sourceVersion: sourceVersion || version }];
  }));
}

export function licenseNames(text) {
  if (!/^Format(?:-Specification)?:[^\n]*copyright-format/im.test(text)) return ["see copyright text"];
  const names = [...lf(text).matchAll(/^License:[ \t]*(.+)$/gim)]
    .flatMap(([, expression]) => expression.split(/\s+(?:or|and)\s+|[,|]/i))
    .map(name => name.trim()).filter(Boolean);
  return names.length ? [...new Set(names)] : ["see copyright text"];
}

export function isCopyleft(text) {
  return /\b(?:L?GPL|AGPL|MPL|EPL|CDDL)\b|GNU (?:Lesser |Library |Affero )?General Public|Mozilla Public License/i.test(text);
}

export function commonLicenseNames(texts) {
  const names = new Set(["LGPL-2.1", "GPL-2"]);
  for (const text of texts) {
    for (const [, reference] of text.matchAll(/\/usr\/share\/common-licenses\/([A-Za-z0-9.+_-]+)/g)) {
      names.add(reference.replace(/\.+$/, ""));
    }
  }
  return [...names].sort();
}

export function collectLibraries({ appDir, root = sep, triplet = MULTIARCH, queryPackages, ignoreFile }) {
  root = fs.realpathSync(root);
  const index = readDpkgIndex(join(root, "var/lib/dpkg/info"));
  const filesByPackage = new Map();
  const errors = [];
  for (const file of walkElfFiles(appDir, ignoreFile)) {
    try {
      const pkg = mapLibrary(file, { root, index, triplet });
      if (!filesByPackage.has(pkg)) filesByPackage.set(pkg, []);
      filesByPackage.get(pkg).push(file);
    } catch (error) {
      errors.push(`${file}: ${error.message}`);
    }
  }
  const names = [...filesByPackage.keys()].sort();
  const metadata = parsePackageMetadata(names.length ? queryPackages(names) : "");
  const packages = [];
  for (const name of names) {
    const files = filesByPackage.get(name);
    const copyrightPath = join(root, "usr/share/doc", name, "copyright");
    if (!fs.existsSync(copyrightPath)) {
      errors.push(`${files.join(", ")}: missing copyright file for ${name} (${copyrightPath})`);
      continue;
    }
    const pkg = metadata.get(name);
    if (!pkg) {
      errors.push(`${files.join(", ")}: missing dpkg metadata for ${name}`);
      continue;
    }
    const copyright = fs.readFileSync(copyrightPath, "utf8");
    packages.push({ ...pkg, files, copyright, licenses: licenseNames(copyright), copyleft: isCopyleft(copyright) });
  }
  if (errors.length) throw new Error(`AppImage library inventory failed:\n${errors.join("\n")}`);
  return packages;
}

export function groupSources(packages) {
  const groups = new Map();
  for (const pkg of [...packages].sort((a, b) => COMPARE(a.name, b.name))) {
    const key = `${pkg.source} ${pkg.sourceVersion}`;
    if (!groups.has(key)) groups.set(key, { source: pkg.source, version: pkg.sourceVersion, binaries: [] });
    groups.get(key).binaries.push(pkg);
  }
  return [...groups.keys()].sort().map(key => groups.get(key));
}

export function buildManifest(packages, runtimeCommit) {
  const sources = groupSources(packages)
    .filter(group => group.binaries.some(pkg => pkg.copyleft))
    .map(({ source, version }) => ({ source, version }));
  const lines = sources.map(({ source, version }) => `${source} ${version}\n`);
  if (runtimeCommit) lines.push(`type2-runtime ${runtimeCommit}\n`);
  const hash = createHash("sha256").update(lines.join("")).digest("hex").slice(0, 12);
  return { hash, archive: `Werkterm-appimage-sources-${hash}.tar`, sources };
}

export function tableCell(text) {
  return text.replaceAll("|", "\\|");
}

export function fenced(text) {
  const body = lf(text);
  let length = 3;
  for (const [run] of body.matchAll(/`+/g)) length = Math.max(length, run.length + 1);
  const fence = "`".repeat(length);
  return `${fence}\n${body}${body.endsWith("\n") ? "" : "\n"}${fence}`;
}

export function resolveComponents(components, runtimeCommit) {
  return components.map(component => {
    if (component.source.includes("{runtimeCommit}") && !runtimeCommit) {
      throw new Error(`--runtime-commit is required for ${component.name}`);
    }
    return { ...component, source: component.source.replaceAll("{runtimeCommit}", runtimeCommit || "") };
  });
}

export function renderNotice({ packages, sourcesUrl, runtimeCommit, components, readLicenseText, readCommonLicense }) {
  const groups = groupSources(packages);
  const lines = [
    "# Third-party libraries in the AppImage", "",
    "The Werkterm AppImage bundles the following libraries from Ubuntu 24.04 LTS (amd64) and the AppImage tooling. The .deb package does not contain them; it uses the libraries of the system. The libraries compiled into Werkterm itself are listed in THIRD-PARTY-LIBRARIES.md, bundled icons and fonts in THIRD-PARTY-NOTICES.md.", "",
    "Generated by `scripts/appimage-libraries.mjs`. Do not edit by hand.", "",
    "## Source code", "",
    "The corresponding source code of the libraries under the GNU GPL, GNU LGPL or another copyleft license is available as one archive from the same place as this AppImage:", "",
    sourcesUrl, "",
    "It contains the Ubuntu source packages listed below in exactly these versions (`apt-get source <package>=<version>`)" +
      (runtimeCommit ? " and the AppImage runtime source." : "."), "",
    "## Overview", "",
    "| Source package | Version | Binary packages | Licenses | Copyleft |",
    "|---|---|---|---|---|",
  ];
  for (const { source, version, binaries } of groups) {
    const licenses = [...new Set(binaries.flatMap(pkg => pkg.licenses))];
    const summary = licenses.length > 6 ? [...licenses.slice(0, 6), "…"] : licenses;
    const cells = [source, version, binaries.map(pkg => pkg.name).join(", "), summary.join(", "),
      binaries.some(pkg => pkg.copyleft) ? "yes" : "no"];
    lines.push(`| ${cells.map(tableCell).join(" | ")} |`);
  }
  lines.push("", "## Bundled files", "");
  for (const { source, version, binaries } of groups) {
    lines.push(`### ${source} ${version}`, "",
      ...binaries.flatMap(pkg => pkg.files).sort().map(file => `- ${file}`), "");
  }
  lines.push("## Copyright and license texts", "");
  for (const pkg of [...packages].sort((a, b) => COMPARE(a.name, b.name))) {
    lines.push(`### ${pkg.name} ${pkg.version}`, "", fenced(pkg.copyright), "");
  }
  lines.push("## Fixed components", "");
  for (const component of resolveComponents(components, runtimeCommit)) {
    lines.push(`### ${component.name}`, "", `- License: ${component.license}`,
      `- Source: ${component.source}`, `- Copyleft: ${component.copyleft ? "yes" : "no"}`, "");
    for (const file of component.licenseTexts) lines.push(fenced(readLicenseText(file)), "");
  }
  lines.push("## Common license texts", "");
  for (const name of commonLicenseNames(packages.map(pkg => pkg.copyright))) {
    lines.push(`### ${name}`, "", fenced(readCommonLicense(name)), "");
  }
  return lines.join("\n");
}

export async function writeSources({ manifest, outDir, runtimeCommit, run, fetchRuntime = globalThis.fetch, tempRoot = tmpdir() }) {
  const work = fs.mkdtempSync(join(tempRoot, "werkterm-appimage-"));
  try {
    const listing = [];
    // Isolate each download so shared upstream tarballs can be attributed to each version.
    const downloads = join(work, "downloads");
    const staging = join(work, "archive");
    fs.mkdirSync(staging);
    function stage(file) {
      const from = join(downloads, file);
      const to = join(staging, file);
      if (!fs.existsSync(to)) fs.renameSync(from, to);
      else if (!fs.readFileSync(from).equals(fs.readFileSync(to))) {
        throw new Error(`Conflicting source files named ${file}`);
      }
    }
    for (const { source, version } of manifest.sources) {
      fs.mkdirSync(downloads);
      try {
        run("apt-get", ["source", "--download-only", `${source}=${version}`], downloads);
      } catch (error) {
        throw new Error(`Failed to download ${source}=${version}. Check that deb-src is configured and the exact version is available.\n${error.message}`);
      }
      const files = fs.readdirSync(downloads, { withFileTypes: true }).filter(entry => entry.isFile())
        .map(entry => entry.name).sort();
      if (!files.length) throw new Error(`apt-get downloaded no files for ${source}=${version}`);
      for (const file of files) stage(file);
      listing.push(`${source} ${version}`, ...files.map(file => `  ${file}`), "");
      fs.rmSync(downloads, { recursive: true });
    }
    if (runtimeCommit) {
      const file = `type2-runtime-${runtimeCommit}.tar.gz`;
      const url = `https://github.com/AppImage/type2-runtime/archive/${runtimeCommit}.tar.gz`;
      try {
        const response = await fetchRuntime(url);
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        fs.writeFileSync(join(staging, file), Buffer.from(await response.arrayBuffer()));
      } catch (error) {
        throw new Error(`Failed to download AppImage runtime source from ${url}: ${error.message}`);
      }
      listing.push(`type2-runtime ${runtimeCommit}`, `  ${file}`, "");
    }
    fs.writeFileSync(join(staging, "SOURCES.txt"), listing.join("\n"));
    fs.mkdirSync(outDir, { recursive: true });
    const output = resolve(outDir, manifest.archive);
    // Stage the tar on the destination filesystem so a failed run leaves no partial archive.
    const pending = fs.mkdtempSync(join(outDir, ".appimage-sources-"));
    try {
      const tar = resolve(pending, manifest.archive);
      run("tar", ["-cf", tar, "--owner=0", "--group=0", "--numeric-owner", "--mtime=@0",
        "--mode=644", "--", ...fs.readdirSync(staging).sort()], staging);
      fs.renameSync(tar, output);
    } finally {
      fs.rmSync(pending, { recursive: true, force: true });
    }
    return output;
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

export function checkNotice(actual, expected, file) {
  if (actual === expected) return;
  const oldLines = actual.split("\n");
  const newLines = expected.split("\n");
  const index = newLines.findIndex((line, i) => line !== oldLines[i]);
  const first = index === -1 ? newLines.length : index;
  const diff = [`--- ${file}`, "+++ regenerated notice", `@@ line ${first + 1} @@`];
  if (first < oldLines.length) diff.push(`-${JSON.stringify(oldLines[first])}`);
  if (first < newLines.length) diff.push(`+${JSON.stringify(newLines[first])}`);
  throw new Error(diff.join("\n"));
}

export async function runCli(args, { run, scriptsDir, root = sep }) {
  const [command, ...options] = args;
  const required = {
    manifest: [], sources: ["out-dir"], generate: ["out", "sources-url"], check: ["file", "sources-url"],
  };
  if (!Object.hasOwn(required, command)) throw new Error("Expected manifest, sources, generate, or check");
  const keys = ["appdir", ...required[command]];
  const { values } = parseArgs({
    args: options,
    options: Object.fromEntries([...keys, "runtime-commit"].map(key => [key, { type: "string" }])),
  });
  for (const key of keys) if (!values[key]) throw new Error(`--${key} is required`);
  const runtimeCommit = values["runtime-commit"];
  if (runtimeCommit !== undefined && !/^[0-9a-f]{7,40}$/i.test(runtimeCommit)) {
    throw new Error("--runtime-commit must be a Git commit SHA");
  }
  const packages = collectLibraries({
    appDir: values.appdir,
    root,
    ignoreFile: values.file && resolve(values.file),
    queryPackages: names => run("dpkg-query", [
      "-W", "-f=${Package}\\t${Version}\\t${source:Package}\\t${source:Version}\\n", "--", ...names,
    ]),
  });
  const components = resolveComponents(
    JSON.parse(fs.readFileSync(join(scriptsDir, "appimage-components.json"), "utf8")), runtimeCommit,
  );
  if (command === "manifest" || command === "sources") {
    const manifest = buildManifest(packages, runtimeCommit);
    if (command === "manifest") return JSON.stringify(manifest, null, 2);
    return writeSources({ manifest, outDir: values["out-dir"], runtimeCommit, run });
  }
  const notice = renderNotice({
    packages, sourcesUrl: values["sources-url"], runtimeCommit, components,
    readLicenseText: name => fs.readFileSync(join(scriptsDir, "license-texts", name), "utf8"),
    readCommonLicense: name => fs.readFileSync(join(root, "usr/share/common-licenses", name), "utf8"),
  });
  if (command === "generate") fs.writeFileSync(values.out, notice);
  else checkNotice(fs.readFileSync(values.file, "utf8"), notice, values.file);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    if (process.platform !== "linux") throw new Error("This CLI requires Linux");
    const output = await runCli(process.argv.slice(2), {
      run: (command, args, cwd) => execFileSync(command, args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }),
      scriptsDir: fileURLToPath(new URL(".", import.meta.url)),
    });
    if (output !== undefined) console.log(output);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
