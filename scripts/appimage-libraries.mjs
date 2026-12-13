// Generates the AppImage-only library notice and corresponding-source archive.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { dirname, isAbsolute, join, relative, resolve, sep, posix } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

export const MULTIARCH = "x86_64-linux-gnu";
const COMPARE = (a, b) => a < b ? -1 : a > b ? 1 : 0;
const lf = text => text.replace(/\r\n?/g, "\n");

export function isExcludedAppDirFile(file) {
  // Werkterm.png at the root is the AppImage icon that linuxdeploy copies from Werkterm's own icons.
  return /^(?:usr\/bin\/werkterm(?:-elevate)?|AppRun(?:\.wrapped)?|\.DirIcon|Werkterm\.png)$/.test(file)
    || /^(?:usr\/share\/applications\/)?[^/]*\.desktop$/.test(file)
    || /^usr\/share\/(?:icons\/hicolor\/[^/]+\/apps|pixmaps)\/werkterm\.png$/.test(file)
    || /^(?:apprun-hooks|usr\/lib\/Werkterm)\//.test(file)
    || posix.basename(file) === "gschemas.compiled"
    || /^usr\/lib\/.*\.cache$/.test(file)
    || /^usr\/share\/doc\/[^/]+\/copyright$/.test(file);
}

function walkAppDir(appDir, errors) {
  appDir = fs.realpathSync(appDir);
  const files = [];
  function walk(dir, prefix) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const file = join(dir, entry.name);
      const rel = prefix + entry.name;
      if (entry.isSymbolicLink()) {
        let target;
        try {
          target = fs.realpathSync(file);
        } catch (error) {
          if (error.code !== "ENOENT" && error.code !== "ENOTDIR") {
            errors.push(`${rel}: cannot resolve symlink (${error.code})`);
            continue;
          }
          target = resolve(dirname(file), fs.readlinkSync(file));
        }
        const fromAppDir = relative(appDir, target);
        if (fromAppDir === ".." || fromAppDir.startsWith(".." + sep) || isAbsolute(fromAppDir)) {
          errors.push(`${rel}: symlink resolves outside the AppDir (${target})`);
        }
      } else if (entry.isDirectory()) {
        walk(file, rel + "/");
      } else if (entry.isFile() && !isExcludedAppDirFile(rel)) {
        files.push(rel);
      }
    }
  }
  walk(appDir, "");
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
  if (rel.startsWith("usr/share/")) return ["/" + rel];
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
  const pkg = rel.startsWith("usr/share/") ? undefined : selectPackage(index.basenames.get(posix.basename(rel)));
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

export function commonLicenseNames(texts, components = []) {
  const names = new Set(["LGPL-2.1", "GPL-2", ...components.flatMap(component => component.commonLicenses ?? [])]);
  for (const text of texts) {
    for (const [, reference] of text.matchAll(/\/usr\/share\/common-licenses\/([A-Za-z0-9.+_-]+)/g)) {
      names.add(reference.replace(/\.+$/, ""));
    }
  }
  return [...names].sort();
}

export function collectLibraries({ appDir, root = sep, triplet = MULTIARCH, queryPackages }) {
  root = fs.realpathSync(root);
  const index = readDpkgIndex(join(root, "var/lib/dpkg/info"));
  const filesByPackage = new Map();
  const errors = [];
  for (const file of walkAppDir(appDir, errors)) {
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

export function buildManifest(packages, components = []) {
  const sources = groupSources(packages)
    .filter(group => group.binaries.some(pkg => pkg.copyleft))
    .map(({ source, version }) => ({ source, version }));
  const lines = sources.map(({ source, version }) => `${source} ${version}\n`);
  const archives = components.flatMap(({ name, archive = [] }) =>
    archive.map(({ file, url, sha256 }) => {
      lines.push(`component ${file} ${sha256 ?? url}\n`);
      return { name, file, url };
    }),
  );
  const hash = createHash("sha256").update(lines.sort().join("")).digest("hex").slice(0, 12);
  return { hash, archive: `Werkterm-appimage-sources-${hash}.tar`, sources, components: archives };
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

export function renderNotice({ packages, sourcesUrl, components, readLicenseText, readCommonLicense }) {
  const groups = groupSources(packages);
  const lines = [
    "# Third-party libraries in the AppImage", "",
    "The Werkterm AppImage bundles the following libraries from Ubuntu 24.04 LTS (amd64) and the AppImage tooling. The .deb package does not contain them; it uses the libraries of the system. The libraries compiled into Werkterm itself are listed in THIRD-PARTY-LIBRARIES.md, bundled icons and fonts in THIRD-PARTY-NOTICES.md.", "",
    "Generated by `scripts/appimage-libraries.mjs`. Do not edit by hand.", "",
    "## Source code", "",
    "The corresponding source code of the libraries under the GNU GPL, GNU LGPL or another copyleft license (column \"Copyleft\" below) is available as one archive:", "",
    sourcesUrl, "",
    "It contains these Ubuntu source packages in exactly the listed versions (`apt-get source <package>=<version>`), the source of the fixed components marked below and a SOURCES.txt with the list of files. Each archive has its own permanent GitHub release that is not deleted; AppImages built with the same versions point to the same archive.", "",
    "Written offer: for at least three years after the last distribution of this version of the AppImage, Werklade gives anyone who asks a complete machine-readable copy of this corresponding source code, for a charge no more than the cost of physically performing the distribution. Ask through the issue tracker of the project: https://github.com/werklade/werkterm/issues", "",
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
  for (const component of components) {
    lines.push(`### ${component.name}`, "");
    if (component.version) lines.push(`- Version: ${component.version}`);
    lines.push(`- License: ${component.license}`,
      `- Source: ${component.source}`, `- Copyleft: ${component.copyleft ? "yes" : "no"}`);
    if (component.archive?.length) lines.push("- Source archive: contained in the archive above");
    lines.push("");
    if (!component.licenseTexts.length && !component.commonLicenses?.length) {
      lines.push("No license text is stated by upstream.", "");
    }
    for (const file of component.licenseTexts) lines.push(fenced(readLicenseText(file)), "");
  }
  lines.push("## Common license texts", "");
  for (const name of commonLicenseNames(packages.map(pkg => pkg.copyright), components)) {
    lines.push(`### ${name}`, "", fenced(readCommonLicense(name)), "");
  }
  return lines.join("\n");
}

/** Attempts per download and the wait before the 2nd attempt (doubled for the 3rd); tests set delayMs to 0. */
export const downloadRetry = { attempts: 3, delayMs: 2000 };

/** Network errors, 429 and 5xx are worth another attempt; 404 and other client errors are final. */
const retryableStatus = status => status === 429 || status >= 500;

async function fetchSource(fetch, url) {
  for (let attempt = 1; ; attempt++) {
    let status;
    try {
      const response = await fetch(url);
      // A body that breaks off mid-download is a network error too, so reading it is part of the attempt.
      if (response.ok) return Buffer.from(await response.arrayBuffer());
      status = response.status;
    } catch (error) {
      if (attempt >= downloadRetry.attempts) throw error;
    }
    if (status !== undefined && (!retryableStatus(status) || attempt >= downloadRetry.attempts)) {
      throw new Error(`HTTP ${status} from ${url}`);
    }
    await new Promise(resolve => setTimeout(resolve, downloadRetry.delayMs * 2 ** (attempt - 1)));
  }
}

function sourceChecksums(dsc) {
  let text = lf(dsc.toString("utf8"));
  if (text.startsWith("-----BEGIN PGP SIGNED MESSAGE-----\n")) {
    const headerEnd = text.indexOf("\n\n");
    const signature = text.indexOf("\n-----BEGIN PGP SIGNATURE-----", headerEnd);
    if (headerEnd === -1 || signature === -1) throw new Error("Invalid clear-signed dsc");
    text = text.slice(headerEnd + 2, signature).replace(/^- /gm, "");
  }
  const [paragraph] = text.trimStart().split(/\n[ \t]*\n/, 1);
  const field = /^Checksums-Sha256:([^\n]*(?:\n[ \t]+[^\n]*)*)/im.exec(paragraph);
  if (!field) throw new Error("Missing Checksums-Sha256 field in dsc");
  if (!field[1].trim()) throw new Error("Empty Checksums-Sha256 field in dsc");
  return field[1].trim().split("\n").map(line => {
    const entry = /^([a-f0-9]{64})[ \t]+(\d+)[ \t]+([a-z0-9][a-z0-9.+_~-]*)$/i.exec(line.trim());
    if (!entry || !Number.isSafeInteger(Number(entry[2]))) {
      throw new Error(`Invalid Checksums-Sha256 entry: ${line.trim()}`);
    }
    const [, sha256, size, file] = entry;
    return { sha256: sha256.toLowerCase(), size: Number(size), file };
  });
}

async function downloadLaunchpadSource({ source, version, downloads, fetch }) {
  const base = "https://launchpad.net/ubuntu/+archive/primary/+files/";
  const descriptor = `${source}_${version.slice(version.indexOf(":") + 1)}.dsc`;
  const dsc = await fetchSource(fetch, base + encodeURIComponent(descriptor));
  const entries = sourceChecksums(dsc);
  fs.writeFileSync(join(downloads, descriptor), dsc, { flag: "wx" });
  for (const { sha256, size, file } of entries) {
    const body = await fetchSource(fetch, base + encodeURIComponent(file));
    if (body.length !== size) {
      throw new Error(`Size mismatch for ${file}: expected ${size}, got ${body.length}`);
    }
    const actual = createHash("sha256").update(body).digest("hex");
    if (actual !== sha256) throw new Error(`SHA-256 mismatch for ${file}: expected ${sha256}, got ${actual}`);
    fs.writeFileSync(join(downloads, file), body, { flag: "wx" });
  }
}

export async function writeSources({ manifest, outDir, components, run, fetch = globalThis.fetch, tempRoot = tmpdir() }) {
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
      let origin = "";
      try {
        run("apt-get", ["source", "--download-only", `${source}=${version}`], downloads);
      } catch (aptError) {
        fs.rmSync(downloads, { recursive: true });
        fs.mkdirSync(downloads);
        try {
          await downloadLaunchpadSource({ source, version, downloads, fetch });
        } catch (error) {
          throw new Error(`Failed to download ${source}=${version} from Launchpad: ${error.message}\napt-get: ${aptError.message}`);
        }
        origin = " (from Launchpad)";
      }
      const files = fs.readdirSync(downloads, { withFileTypes: true }).filter(entry => entry.isFile())
        .map(entry => entry.name).sort();
      if (!files.length) throw new Error(`apt-get downloaded no files for ${source}=${version}`);
      for (const file of files) stage(file);
      listing.push(`${source} ${version}${origin}`, ...files.map(file => `  ${file}`), "");
      fs.rmSync(downloads, { recursive: true });
    }
    for (const { name, version, archive } of components) {
      if (!archive?.length) continue;
      fs.mkdirSync(downloads);
      listing.push(`component ${name} ${version}`);
      for (const { file, url, sha256 } of archive) {
        try {
          const body = await fetchSource(fetch, url);
          if (sha256 !== undefined) {
            const actual = createHash("sha256").update(body).digest("hex");
            if (actual !== sha256.toLowerCase()) {
              throw new Error(`SHA-256 mismatch for ${file}: expected ${sha256}, got ${actual}`);
            }
          }
          fs.writeFileSync(join(downloads, file), body);
          stage(file);
        } catch (error) {
          throw new Error(`Failed to download ${name} source from ${url}: ${error.message}`);
        }
        listing.push(`  ${file}`);
      }
      listing.push("");
      fs.rmSync(downloads, { recursive: true });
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
  const keys = ["appdir", "runtime-commit", ...required[command]];
  const { values } = parseArgs({
    args: options,
    options: Object.fromEntries(keys.map(key => [key, { type: "string" }])),
  });
  for (const key of keys) if (!values[key]) throw new Error(`--${key} is required`);
  const runtimeCommit = values["runtime-commit"];
  const { runtimeCommit: checkedCommit, components } = JSON.parse(
    fs.readFileSync(join(scriptsDir, "appimage-components.json"), "utf8"),
  );
  if (!/^[0-9a-f]{7,40}$/i.test(runtimeCommit) || !checkedCommit.toLowerCase().startsWith(runtimeCommit.toLowerCase())) {
    throw new Error(`The AppImage uses type2-runtime ${runtimeCommit}, scripts/appimage-components.json was checked for ${checkedCommit}. Check scripts/common/install-dependencies.sh of that runtime commit for the libfuse/squashfuse versions and update the file.`);
  }
  const packages = collectLibraries({
    appDir: values.appdir,
    root,
    queryPackages: names => run("dpkg-query", [
      "-W", "-f=${Package}\\t${Version}\\t${source:Package}\\t${source:Version}\\n", "--", ...names,
    ]),
  });
  if (command === "manifest" || command === "sources") {
    const manifest = buildManifest(packages, components);
    if (command === "manifest") return JSON.stringify(manifest, null, 2);
    return writeSources({ manifest, outDir: values["out-dir"], components, run });
  }
  const notice = renderNotice({
    packages, sourcesUrl: values["sources-url"], components,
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
