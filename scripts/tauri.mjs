// Wrapper around the Tauri CLI ("npm run tauri ...").
// For "tauri build" (also "android build"/"ios build") it adds rustc --remap-path-prefix
// flags so release binaries do not embed the build machine's home directory, Cargo/rustup
// homes or the project path (rustc puts source paths into panic and location messages).
// Cargo's own "trim-paths" profile option would do this, but it is not stable in the
// toolchain we use (checked with cargo 1.99.1). All other commands are passed through as-is.
// For desktop "tauri build" it also enables updater artifacts (.sig files) exactly when
// TAURI_SIGNING_PRIVATE_KEY is set, and refuses such a signed build while tauri.conf.json
// still carries the updater public key placeholder.
// On Windows, "tauri dev" and "tauri build" first build the administrator helper
// werkterm-elevate (issue #19/#40, docs/elevate.md). "dev" only needs it next to werkterm.exe
// in the shared target folder; "build" also copies it to src-tauri/binaries/ with the target
// triple and adds it as a sidecar (bundle.externalBin), so NSIS and MSI install it next to
// werkterm.exe. Linux and plain cargo commands are not affected.
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, realpathSync } from "node:fs";
import { createRequire } from "node:module";
import { constants, homedir } from "node:os";
import { dirname, join, posix, resolve, win32 } from "node:path";

const SEP = "\x1f";

/** Source prefixes to remap, least specific first: rustc applies the last matching flag. */
export function remapPrefixes({ platform, home, cargoHome, rustupHome, projectRoot }) {
  const { join } = platform === "win32" ? win32 : posix;
  return [
    [home, "~"],
    [cargoHome || (home && join(home, ".cargo")), "cargo"],
    [rustupHome || (home && join(home, ".rustup")), "rustup"],
    [projectRoot, "werkterm"],
  ].filter(([from]) => from);
}

/** Adds spelling variants rustc may see: symlink-resolved paths and both drive-letter cases on Windows. */
export function pathVariants(path, platform, realpath = p => p) {
  const variants = new Set([path]);
  try {
    variants.add(realpath(path));
  } catch {
    // Missing directories (e.g. no rustup home) need no extra variant.
  }
  if (platform === "win32") {
    for (const p of [...variants]) {
      if (/^[A-Za-z]:/.test(p)) {
        variants.add(p[0].toLowerCase() + p.slice(1));
        variants.add(p[0].toUpperCase() + p.slice(1));
      }
    }
  }
  return [...variants].filter(Boolean);
}

/** Existing user flags: CARGO_ENCODED_RUSTFLAGS wins over RUSTFLAGS, as in Cargo. */
export function existingRustflags(env) {
  if (env.CARGO_ENCODED_RUSTFLAGS !== undefined) return env.CARGO_ENCODED_RUSTFLAGS.split(SEP).filter(Boolean);
  if (env.RUSTFLAGS !== undefined) return env.RUSTFLAGS.split(/\s+/).filter(Boolean);
  return [];
}

/** Value for CARGO_ENCODED_RUSTFLAGS (unit-separated, so paths with spaces survive). */
export function encodedRustflags({ env, platform, home, projectRoot, realpath }) {
  const flags = existingRustflags(env);
  const prefixes = remapPrefixes({ platform, home, cargoHome: env.CARGO_HOME, rustupHome: env.RUSTUP_HOME, projectRoot });
  for (const [from, to] of prefixes) {
    for (const variant of pathVariants(from, platform, realpath)) flags.push(`--remap-path-prefix=${variant}=${to}`);
  }
  return flags.join(SEP);
}

/** True when the CLI arguments run a build: first non-option argument, also "android build"/"ios build". */
export function isBuild(args) {
  const words = args.filter(arg => !arg.startsWith("-"));
  if (words[0] === "build") return true;
  return (words[0] === "android" || words[0] === "ios") && words[1] === "build";
}

/**
 * Cargo config files that define rustflags. CARGO_ENCODED_RUSTFLAGS makes Cargo ignore
 * build.rustflags and target.*.rustflags from these files.
 */
export function configsWithRustflags({ startDir, cargoHome }) {
  const candidates = [];
  for (let dir = resolve(startDir); ; dir = dirname(dir)) {
    candidates.push(join(dir, ".cargo", "config.toml"), join(dir, ".cargo", "config"));
    if (dirname(dir) === dir) break;
  }
  if (cargoHome) candidates.push(join(cargoHome, "config.toml"), join(cargoHome, "config"));
  const seen = new Set();
  return candidates.filter(file => {
    if (seen.has(file) || !existsSync(file)) return false;
    seen.add(file);
    try {
      return readFileSync(file, "utf8")
        .split(/\r?\n/)
        .some(line => /^\s*(?:[\w."'-]+\.)?rustflags\s*=/.test(line.replace(/#.*/, "")));
    } catch {
      return false;
    }
  });
}

export const PUBKEY_PLACEHOLDER = "WERKTERM_UPDATER_PUBKEY_PLACEHOLDER";
const UPDATER_ARTIFACTS_CONFIG = JSON.stringify({ bundle: { createUpdaterArtifacts: true } });

/** Updater public key from tauri.conf.json contents ("" when missing). */
export function updaterPubkey(confText) {
  const key = JSON.parse(confText)?.plugins?.updater?.pubkey;
  return typeof key === "string" ? key : "";
}

/**
 * Updater handling for desktop "build": with a signing key, adds a --config that turns on
 * createUpdaterArtifacts right after the "build" word (before any "--" runner arguments);
 * without one, leaves the arguments alone and returns a notice. A signing key together with
 * an empty or placeholder public key is an error, so a release cannot ship unusable updates.
 */
export function updaterBuildArgs(args, env, pubkey) {
  const index = args.findIndex(arg => !arg.startsWith("-"));
  if (index < 0 || args[index] !== "build" || args.slice(0, index).includes("--")) return { args };
  if (!env.TAURI_SIGNING_PRIVATE_KEY) {
    return { args, notice: "tauri: building without updater signatures (TAURI_SIGNING_PRIVATE_KEY is not set)" };
  }
  if (!pubkey.trim() || pubkey.includes(PUBKEY_PLACEHOLDER)) {
    return {
      args,
      error:
        "tauri: TAURI_SIGNING_PRIVATE_KEY is set, but plugins.updater.pubkey in src-tauri/tauri.conf.json is still the placeholder. " +
        "Enter the public key of the signing key there, or unset TAURI_SIGNING_PRIVATE_KEY for an unsigned build.",
    };
  }
  return { args: [...args.slice(0, index + 1), "--config", UPDATER_ARTIFACTS_CONFIG, ...args.slice(index + 1)] };
}

export const ELEVATE_HELPER = "werkterm-elevate";
const HELPER_SIDECAR_CONFIG = JSON.stringify({ bundle: { externalBin: [`binaries/${ELEVATE_HELPER}`] } });

/** Tauri CLI options before a "--" runner separator. */
function cliOptions(args) {
  const end = args.indexOf("--");
  return end < 0 ? args : args.slice(0, end);
}

/**
 * How to build the administrator helper for this CLI call: null except for desktop "dev" and
 * "build" on Windows. `release` matches the werkterm.exe profile ("build" unless "--debug",
 * "dev" only with "--release"), so the helper lands next to it; `target` is the "--target"
 * triple, if any.
 */
export function elevateHelperPlan(args, platform) {
  if (platform !== "win32") return null;
  const options = cliOptions(args);
  const command = options.find(arg => !arg.startsWith("-"));
  if (command !== "dev" && command !== "build") return null;
  const index = options.findIndex(arg => arg === "--target" || arg === "-t");
  const inline = options.find(arg => arg.startsWith("--target="));
  const target = inline ? inline.slice("--target=".length) : index >= 0 ? options[index + 1] ?? null : null;
  const release = command === "build" ? !options.includes("--debug") && !options.includes("-d") : options.includes("--release");
  return { command, release, target: target || null };
}

/** cargo arguments that build the helper (same workspace and target folder as Werkterm). */
export function helperCargoArgs(plan) {
  return ["build", "--manifest-path", join("src-tauri", "Cargo.toml"), "-p", ELEVATE_HELPER, ...(plan.release ? ["--release"] : []), ...(plan.target ? ["--target", plan.target] : [])];
}

/** Built helper below the project root. */
export function helperArtifact(plan, projectRoot) {
  return join(projectRoot, "src-tauri", "target", ...(plan.target ? [plan.target] : []), plan.release ? "release" : "debug", `${ELEVATE_HELPER}.exe`);
}

/** Sidecar file name Tauri expects for bundle.externalBin ("<name>-<target triple>.exe"). */
export function helperSidecar(projectRoot, triple) {
  return join(projectRoot, "src-tauri", "binaries", `${ELEVATE_HELPER}-${triple}.exe`);
}

/** Adds the sidecar --config right after the "build" word (before any "--" runner arguments). */
export function sidecarBuildArgs(args) {
  const index = args.findIndex(arg => !arg.startsWith("-"));
  if (index < 0 || args[index] !== "build" || args.slice(0, index).includes("--")) return args;
  return [...args.slice(0, index + 1), "--config", HELPER_SIDECAR_CONFIG, ...args.slice(index + 1)];
}

function hostTriple() {
  const result = spawnSync("rustc", ["-vV"], { encoding: "utf8" });
  return result.status === 0 ? /^host: (\S+)$/m.exec(result.stdout)?.[1] ?? null : null;
}

/** Builds the helper; for "build" also stages the sidecar. Returns the adjusted CLI arguments. */
function prepareElevateHelper(args, env, projectRoot) {
  const plan = elevateHelperPlan(args, process.platform);
  if (!plan) return args;
  const cargo = spawnSync("cargo", helperCargoArgs(plan), { cwd: projectRoot, env, stdio: "inherit" });
  if (cargo.status !== 0) {
    console.error(`tauri: building ${ELEVATE_HELPER} failed (cargo ${helperCargoArgs(plan).join(" ")})`);
    process.exit(cargo.status ?? 1);
  }
  if (plan.command !== "build") return args;
  const triple = plan.target ?? hostTriple();
  if (!triple) {
    console.error("tauri: could not read the Rust host triple (rustc -vV) for the helper sidecar");
    process.exit(1);
  }
  const sidecar = helperSidecar(projectRoot, triple);
  mkdirSync(dirname(sidecar), { recursive: true });
  copyFileSync(helperArtifact(plan, projectRoot), sidecar);
  return sidecarBuildArgs(args);
}

function exitCodeForSignal(signal) {
  return 128 + (constants.signals[signal] ?? 0);
}

function main() {
  let args = process.argv.slice(2);
  const env = { ...process.env };
  const projectRoot = resolve(import.meta.dirname, "..");
  if (isBuild(args)) {
    const conf = readFileSync(join(projectRoot, "src-tauri", "tauri.conf.json"), "utf8");
    const updater = updaterBuildArgs(args, env, updaterPubkey(conf));
    if (updater.error) {
      console.error(updater.error);
      process.exit(1);
    }
    if (updater.notice) console.error(updater.notice);
    args = updater.args;
    const home = homedir();
    for (const file of configsWithRustflags({ startDir: join(projectRoot, "src-tauri"), cargoHome: env.CARGO_HOME || join(home, ".cargo") })) {
      console.error(`WARNING: ${file} sets rustflags; they are ignored for this build because CARGO_ENCODED_RUSTFLAGS is used (scripts/tauri.mjs). Move them to RUSTFLAGS to keep them.`);
    }
    env.CARGO_ENCODED_RUSTFLAGS = encodedRustflags({ env, platform: process.platform, home, projectRoot, realpath: realpathSync });
    delete env.RUSTFLAGS;
  }
  // After the rustflags: the helper gets the same path remapping as werkterm.exe.
  args = prepareElevateHelper(args, env, projectRoot);
  const cli = createRequire(import.meta.url).resolve("@tauri-apps/cli/tauri.js");
  const child = spawn(process.execPath, [cli, ...args], { stdio: "inherit", env });
  for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => child.kill(signal));
  child.on("error", error => {
    console.error(`tauri: could not start the Tauri CLI: ${error.message}`);
    process.exit(1);
  });
  child.on("exit", (code, signal) => process.exit(code ?? (signal ? exitCodeForSignal(signal) : 1)));
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(import.meta.filename)) main();
