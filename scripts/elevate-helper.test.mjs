import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { ELEVATE_HELPER, elevateHelperPlan, helperArtifact, helperCargoArgs, helperSidecar, sidecarBuildArgs, updaterBuildArgs } from "./tauri.mjs";

describe("administrator helper in the Tauri wrapper", () => {
  it("builds the helper only for desktop dev and build on Windows", () => {
    expect(elevateHelperPlan(["dev"], "win32")).toEqual({ command: "dev", release: false, target: null });
    expect(elevateHelperPlan(["build"], "win32")).toEqual({ command: "build", release: true, target: null });
    expect(elevateHelperPlan(["build", "--debug"], "win32")).toEqual({ command: "build", release: false, target: null });
    expect(elevateHelperPlan(["dev", "--release"], "win32")).toEqual({ command: "dev", release: true, target: null });
    expect(elevateHelperPlan(["dev", "--", "--release"], "win32")?.release).toBe(false);
    expect(elevateHelperPlan(["build", "--target", "aarch64-pc-windows-msvc"], "win32")?.target).toBe("aarch64-pc-windows-msvc");
    expect(elevateHelperPlan(["build", "--target=x86_64-pc-windows-msvc"], "win32")?.target).toBe("x86_64-pc-windows-msvc");
    // Runner arguments after "--" are not CLI options.
    expect(elevateHelperPlan(["build", "--", "--debug"], "win32")?.release).toBe(true);
    for (const args of [["build"], ["dev"]]) expect(elevateHelperPlan(args, "linux")).toBeNull();
    for (const args of [["info"], ["android", "build"], ["icon", "x.png"], [], ["--", "build"]]) expect(elevateHelperPlan(args, "win32")).toBeNull();
  });

  it("names cargo arguments, artifact and sidecar paths", () => {
    const release = { command: "build", release: true, target: null };
    expect(helperCargoArgs(release)).toEqual(["build", "--manifest-path", join("src-tauri", "Cargo.toml"), "-p", ELEVATE_HELPER, "--release"]);
    expect(helperCargoArgs({ command: "dev", release: false, target: "t" })).toEqual(["build", "--manifest-path", join("src-tauri", "Cargo.toml"), "-p", ELEVATE_HELPER, "--target", "t"]);
    expect(helperArtifact(release, "/p")).toBe(join("/p", "src-tauri", "target", "release", "werkterm-elevate.exe"));
    expect(helperArtifact({ command: "build", release: false, target: "t" }, "/p")).toBe(join("/p", "src-tauri", "target", "t", "debug", "werkterm-elevate.exe"));
    expect(helperSidecar("/p", "x86_64-pc-windows-msvc")).toBe(join("/p", "src-tauri", "binaries", "werkterm-elevate-x86_64-pc-windows-msvc.exe"));
  });

  it("adds the sidecar after the build word and keeps the updater config working", () => {
    const sidecar = JSON.stringify({ bundle: { externalBin: ["binaries/werkterm-elevate"] } });
    expect(sidecarBuildArgs(["build", "--debug"])).toEqual(["build", "--config", sidecar, "--debug"]);
    expect(sidecarBuildArgs(["dev"])).toEqual(["dev"]);
    expect(sidecarBuildArgs(["--", "build"])).toEqual(["--", "build"]);
    const signed = updaterBuildArgs(sidecarBuildArgs(["build"]), { TAURI_SIGNING_PRIVATE_KEY: "k" }, "pubkey").args;
    expect(signed.filter(arg => arg === "--config")).toHaveLength(2);
    expect(signed).toContain(sidecar);
  });

  it("keeps the sidecar out of the static configuration (Linux bundles and plain cargo builds)", () => {
    for (const file of ["tauri.conf.json", "tauri.windows.conf.json"]) {
      const conf = JSON.parse(readFileSync(new URL(`../src-tauri/${file}`, import.meta.url), "utf8"));
      expect(conf.bundle?.externalBin, file).toBeUndefined();
    }
  });
});
