import { invoke } from "@tauri-apps/api/core";
import type { Channel } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import de from "../i18n/de.json";
import { setLanguage } from "../i18n";
import { canDiscardRenewal, openRenewalEntries, renewalRecords, renewalStatus } from "./renewal";
import {
  InstallFlow, INSTALL_PLAN_DEBOUNCE_MS, bundleForced, OUTPUT_LIMIT, canInstall, classifyInstallError, classifyReloadError, clipOutput, fingerprintShort, formatMode,
  initialInstallState, installBlockers, installNotices, installSource, parsePeriodName, serverInstallApi, servedState,
  type InstallApi, type InstallFlowState, type InstallMaterial,
} from "./renewalInstall";
import {
  certificate, certificatePath, entry, importedEntry, installPlan, installResult, reloadResult, renewalRecord, server, verifyResult,
} from "./renewal.fixtures";
import type { InstallPlan } from "./servers";
import type { SshPrompt } from "./ssh";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));

const invokeMock = vi.mocked(invoke);
const channel = {} as Channel<SshPrompt>;
const cert = certificate(10);
const material: InstallMaterial = { certificatePem: "LEAF", chainPem: "CHAIN" };
const wire = (code: string, args: Record<string, string> = {}, detail?: string) => `${code}: ${JSON.stringify({ args, detail })}`;

beforeEach(() => { invokeMock.mockReset(); setLanguage("de"); vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); setLanguage("de"); });

describe("period names", () => {
  it("parses both orders and rejects anything else", () => {
    expect(parsePeriodName("12.2026-06.2027")).toEqual({ from: [2026, 12], to: [2027, 6] });
    expect(parsePeriodName("2026.12-2027.06")).toEqual({ from: [2026, 12], to: [2027, 6] });
    for (const value of ["", "current", "13.2026-06.2027", "06.2027-12.2026", "12.2026", "12.2026-06.2027-01.2028", "12-2026", "01.1969-02.1969"]) {
      expect(parsePeriodName(value), value).toBeNull();
    }
  });
});

describe("installable record", () => {
  const source = (entries = [importedEntry()], path = certificatePath, fingerprintSha256 = cert.fingerprintSha256) =>
    installSource(certificate(10, { path, fingerprintSha256 }), server, entries);

  it("offers nothing for a record that is marked installed", () => {
    const installed = importedEntry({ renewal: renewalRecord({
      keyPath: "/k", csrPath: "/c", installed: { at: 1_800_000_000, serverId: server.id, certificatePath, backupDir: "/var/backups/werkterm/20261206-101500" },
    }) });
    expect(source([installed])).toBeNull();
    expect(openRenewalEntries(cert, server, [entry({ renewal: installed.renewal })])).toHaveLength(0);
    expect(canDiscardRenewal(installed)).toBe(false);
  });

  it("assigns the imported folder of a later server preparation to the server period, like the row status does", () => {
    // First prepared locally and discarded (archived folders are not in the list), then prepared on the server: folder "...-2".
    const withPeriod = certificate(10, { preparedPeriods: [{ period: "12.2026-06.2027", keyPath: "/k", csrPath: "/c" }] });
    const older = importedEntry({ folderName: "lambda.werkterm.test-2026-12-06", path: "/certs/lambda.werkterm.test-2026-12-06",
      renewal: renewalRecord({ period: "06.2026-12.2026", keyPath: "/k0", csrPath: "/c0" }) });
    const second = importedEntry({ folderName: "lambda.werkterm.test-2026-12-06-2", path: "/certs/lambda.werkterm.test-2026-12-06-2" });
    for (const entries of [[older, second], [second, older]]) {
      expect(renewalRecords(withPeriod, server, entries)[0]).toBe(second);
      expect(renewalStatus(withPeriod, server, entries)?.entry).toBe(second);
      expect(installSource(withPeriod, server, entries)?.entry).toBe(second);
    }
    expect(renewalStatus(withPeriod, server, [second])).toEqual({ periods: ["12.2026-06.2027"], entry: second });
  });

  it("uses exactly the record of the status and does not fall back to another one (A open, B imported)", () => {
    const open = entry({ folderName: "a", path: "/certs/a", renewal: renewalRecord({ period: "12.2026-06.2027", keyPath: "/k", csrPath: "/c" }) });
    const imported = importedEntry({ folderName: "b", path: "/certs/b", renewal: renewalRecord({ period: "06.2026-12.2026", keyPath: "/k0", csrPath: "/c0" }) });
    const withPeriod = certificate(10, { preparedPeriods: [{ period: "12.2026-06.2027", keyPath: "/k", csrPath: "/c" }] });
    for (const entries of [[open, imported], [imported, open]]) {
      expect(renewalStatus(withPeriod, server, entries)?.entry).toBe(open);
      expect(installSource(withPeriod, server, entries)).toBeNull();
    }
    // Without a period on the server both are candidates; whichever the status shows is the one install checks.
    const plain = certificate(10);
    for (const entries of [[open, imported], [imported, open]]) {
      const shown = renewalStatus(plain, server, entries)?.entry;
      expect(installSource(plain, server, entries)?.entry ?? null).toBe(shown?.certificate ? shown : null);
    }
  });

  it("offers nothing once the imported certificate is the one Apache already serves", () => {
    const imported = importedEntry();
    const same = { ...imported, certificate: { ...imported.certificate!, sha256: cert.fingerprintSha256.toUpperCase() } };
    expect(source([same])).toBeNull();
    const other = { ...imported, certificate: { ...imported.certificate!, sha256: "cd".repeat(32) } };
    expect(source([other])).not.toBeNull();
  });

  it("takes a server record with key on the server and an imported certificate", () => {
    const found = source();
    expect(found?.period).toEqual({ from: [2026, 12], to: [2027, 6] });
    expect(found?.keyPath).toContain("example.test.key");
    expect(found?.csrPath).toContain("example.test.csr");
  });
  it.each([
    ["no certificate imported yet", importedEntry({ certificate: null })],
    ["another connection", importedEntry({ renewal: renewalRecord({ serverId: "other", keyPath: "/k", csrPath: "/c" }) })],
    ["a local renewal", importedEntry({ renewal: renewalRecord({ mode: "local", keyOnServer: false, keyPath: "/k", csrPath: "/c" }) })],
    ["another certificate", importedEntry({ renewal: renewalRecord({ certificatePath: "/elsewhere.crt", keyPath: "/k", csrPath: "/c" }) })],
    ["unknown server paths", importedEntry({ renewal: renewalRecord({ keyPath: null, csrPath: null }) })],
    ["an unreadable period", importedEntry({ renewal: renewalRecord({ period: "somewhere", keyPath: "/k", csrPath: "/c" }) })],
  ])("offers nothing for %s", (_name, entry) => {
    expect(source([entry])).toBeNull();
  });
});

describe("wrappers", () => {
  it("send the camelCase parameter names of the Rust commands", async () => {
    invokeMock.mockResolvedValue(undefined);
    const options = {
      target: { certificatePath, fingerprintSha256: cert.fingerprintSha256 }, period: { from: [2026, 12] as [number, number], to: [2027, 6] as [number, number] },
      keyPath: "/k", csrPath: "/c", certificatePem: "LEAF", chainPem: null, bundle: true,
    };
    const api = serverInstallApi(server, () => channel);
    const plan = installPlan();
    await api.plan(options);
    await api.install(options, plan);
    await api.reload("/var/backups/werkterm/20261206-101500");
    await api.verify("example.test", 8443, "LEAF");
    expect(invokeMock.mock.calls).toEqual([
      ["server_certs_install_plan", { ...options, server, onPrompt: channel }],
      ["server_certs_install", { ...options, expect: plan, server, onPrompt: channel }],
      ["server_certs_reload", { server, onPrompt: channel, backupDir: "/var/backups/werkterm/20261206-101500" }],
      ["server_certs_verify_served", { sessionId: server.sessionId, serverName: "example.test", port: 8443, certificatePem: "LEAF" }],
    ]);
  });
});

describe("plan evaluation", () => {
  it("blocks on a key mismatch, missing names and missing sudo, but not on validity", () => {
    expect(installBlockers(installPlan(), true)).toEqual([]);
    expect(installBlockers(installPlan(), false)).toEqual([{ kind: "sudo" }]);
    const bad = installPlan({ checks: { keyMatchesCertificate: false, namesMissing: ["www.example.test"], notYetValid: true, expired: true } });
    expect(installBlockers(bad, true)).toEqual([{ kind: "key" }, { kind: "names", names: ["www.example.test"] }]);
    const dated = installPlan({ checks: { keyMatchesCertificate: true, namesMissing: [], notYetValid: true, expired: true } });
    expect(installBlockers(dated, true)).toEqual([]);
  });
  it("leaves the check results out of the notices", () => {
    const plan = installPlan({ warnings: ["SERVER_CERTS_INSTALL_NAMES_MISSING", "CLIENT_CA_KEPT", "CLIENT_CA_KEPT", "LINK_SHARED_OUTSIDE_APACHE"] });
    expect(installNotices(plan)).toEqual(["CLIENT_CA_KEPT", "LINK_SHARED_OUTSIDE_APACHE"]);
  });
  it("formats permission bits and fingerprints", () => {
    expect(formatMode(0o644)).toBe("0644");
    expect(formatMode(0o2755)).toBe("02755");
    expect(fingerprintShort("ab".repeat(32))).toBe("AB:AB:AB:AB:AB:AB:AB:AB…");
    expect(fingerprintShort("AB:CD")).toBe("AB:CD");
  });
  it("cuts long command output", () => {
    expect(clipOutput("short")).toBe("short");
    expect(clipOutput("x".repeat(OUTPUT_LIMIT + 50))).toBe(`${"x".repeat(OUTPUT_LIMIT)}…`);
  });
});

describe("failures", () => {
  it("recognises a changed server", () => {
    expect(classifyInstallError("SERVER_CERTS_INSTALL_CHANGED")).toEqual({ kind: "changed", message: de["error.SERVER_CERTS_INSTALL_CHANGED"] });
  });
  it("shows server output when a changed server caused a complete rollback", () => {
    const output = "Checksum changed\nUndone /etc/a.crt";
    expect(classifyInstallError(wire("SERVER_CERTS_INSTALL_CHANGED", { undone: "1" }, output)))
      .toEqual({ kind: "rolledBack", message: de["renewal.install.failure.changedUndone"], output });
  });
  it("keeps the incomplete rollback view when the server changed", () => {
    const output = "Undo /etc/a.conf: exit 1";
    const failure = classifyInstallError(wire("SERVER_CERTS_INSTALL_ROLLBACK_INCOMPLETE",
      { cause: "SERVER_CERTS_INSTALL_CHANGED", paths: "/etc/a.conf", backupDir: "/var/backups/werkterm/test" }, output));
    expect(failure).toEqual({
      kind: "incomplete", message: de["renewal.install.failure.changedIncomplete"], paths: ["/etc/a.conf"],
      backupDir: "/var/backups/werkterm/test", output,
    });
    expect(failure.message).toContain("Der Server hat sich während der Installation geändert.");
  });
  it.each(["SERVER_CERTS_INSTALL_CONFIGTEST_FAILED", "SERVER_CERTS_INSTALL_KEY_MISMATCH"])("keeps the output of %s apart from the message", code => {
    const failure = classifyInstallError(wire(code, {}, "AH00526: Syntax error on line 12"));
    expect(failure).toEqual({ kind: "rolledBack", message: de[`error.${code}` as keyof typeof de], output: "AH00526: Syntax error on line 12" });
  });
  it("reads paths and backup folder of an incomplete rollback", () => {
    const failure = classifyInstallError(wire("SERVER_CERTS_INSTALL_ROLLBACK_INCOMPLETE",
      { cause: "SERVER_CERTS_INSTALL_WRITE_FAILED", paths: "/etc/a.conf, /etc/b.crt", backupDir: "/var/backups/werkterm/20261206-101500" }, "Undo /etc/a.conf: exit 1"));
    expect(failure).toEqual({
      kind: "incomplete", message: de["error.SERVER_CERTS_INSTALL_ROLLBACK_INCOMPLETE"], paths: ["/etc/a.conf", "/etc/b.crt"],
      backupDir: "/var/backups/werkterm/20261206-101500", output: "Undo /etc/a.conf: exit 1",
    });
  });
  it("shows other errors with their output", () => {
    expect(classifyInstallError(wire("SERVER_CERTS_INSTALL_UNRESOLVED", {}, "Unresolved TLS directives")))
      .toEqual({ kind: "error", message: de["error.SERVER_CERTS_INSTALL_UNRESOLVED"], output: "Unresolved TLS directives" });
    expect(classifyInstallError(new Error("boom"))).toEqual({ kind: "error", message: "boom", output: "" });
  });
  it.each(["NOT_RUNNING", "BUSY", "FAILED", "CONFIGTEST_FAILED"])("explains the reload error %s", name => {
    const failure = classifyReloadError(wire(`SERVER_CERTS_RELOAD_${name}`, {}, "output"));
    expect(failure.message).toBe(de[`error.SERVER_CERTS_RELOAD_${name}` as keyof typeof de]);
    expect(failure.output).toBe("output");
  });
});

describe("served certificate", () => {
  it("tells the new certificate from the old one, another one and a failed handshake", () => {
    const old = cert.fingerprintSha256;
    expect(servedState(verifyResult(), old)).toBe("new");
    expect(servedState(verifyResult({ served: false, servedSha256: old.toUpperCase() }), old)).toBe("old");
    expect(servedState(verifyResult({ served: false, servedSha256: "ff".repeat(32) }), old)).toBe("foreign");
    expect(servedState(verifyResult({ served: false, servedSha256: null, handshakeError: "connection refused" }), old)).toBe("error");
    expect(servedState(verifyResult({ served: false, handshakeError: "certificate name mismatch" }), old)).toBe("error");
  });
});

// ---- Flow ----

const deferred = <T>() => {
  let resolve!: (value: T) => void, reject!: (reason: unknown) => void;
  const promise = new Promise<T>((done, fail) => { resolve = done; reject = fail; });
  return { promise, resolve, reject };
};
/** Lets pending promise callbacks run without moving the debounce timers. */
const flush = async () => { await vi.advanceTimersByTimeAsync(0); };

function setup(patch: Partial<InstallApi> = {}, sudo = true) {
  const api = {
    plan: vi.fn(async () => installPlan()), install: vi.fn(async () => installResult()), reload: vi.fn(async () => reloadResult()),
    verify: vi.fn(async () => verifyResult()), ...patch,
  };
  const source = installSource(cert, server, [importedEntry()])!;
  const onInstalled = vi.fn();
  const loadMaterial = vi.fn(async () => material);
  const flow = new InstallFlow({ api, source, cert, sudo, loadMaterial, onInstalled });
  return { api, flow, onInstalled, loadMaterial, state: (): InstallFlowState => flow.getState() };
}

describe("install flow: preview", () => {
  it("loads the certificate material once and the plan for the record, bundle off", async () => {
    const { api, flow, loadMaterial, state } = setup();
    expect(state()).toEqual(initialInstallState);
    flow.start();
    await flush();
    expect(loadMaterial).toHaveBeenCalledTimes(1);
    expect(api.plan).toHaveBeenCalledWith({
      target: { certificatePath, fingerprintSha256: cert.fingerprintSha256 }, period: { from: [2026, 12], to: [2027, 6] },
      keyPath: expect.stringContaining("example.test.key"), csrPath: expect.stringContaining("example.test.csr"),
      certificatePem: "LEAF", chainPem: "CHAIN", bundle: false,
    });
    expect(state().plan).toEqual(installPlan());
    expect(state().planLoading).toBe(false);
    expect(canInstall(state(), true)).toBe(true);
  });

  it("shows a load error and keeps the install button off", async () => {
    const { flow, state } = setup({ plan: vi.fn(async () => { throw wire("SERVER_CERTS_INSTALL_NO_VHOST"); }) });
    flow.start();
    await flush();
    expect(state().plan).toBeNull();
    expect(state().planError).toBe(de["error.SERVER_CERTS_INSTALL_NO_VHOST"]);
    expect(canInstall(state(), true)).toBe(false);
  });

  it("keeps the output of a failed Apache query apart from the plan error", async () => {
    const { flow, state } = setup({ plan: vi.fn(async () => { throw wire("SERVER_CERTS_INSTALL_DUMP_UNAVAILABLE", {}, "AH00526: Syntax error"); }) });
    flow.start();
    await flush();
    expect(state().planError).toBe("Apache-Konfiguration lässt sich nicht lesen (apache2ctl -S fehlgeschlagen). Konfiguration auf dem Server prüfen.");
    expect(state().planOutput).toBe("AH00526: Syntax error");
  });

  it("plans again with bundle on when the client CA file stays, and keeps the option fixed", async () => {
    const forced = installPlan({ chain: null, warnings: ["CLIENT_CA_KEPT"] });
    const { api, flow, state } = setup({ plan: vi.fn(async () => forced) });
    flow.start();
    await flush();
    expect(api.plan).toHaveBeenCalledTimes(2);
    expect(api.plan).toHaveBeenNthCalledWith(1, expect.objectContaining({ bundle: false }));
    expect(api.plan).toHaveBeenNthCalledWith(2, expect.objectContaining({ bundle: true }));
    expect(state().bundle).toBe(true);
    expect(bundleForced(state().plan)).toBe(true);
    expect(state().planLoading).toBe(false);
    flow.setBundle(false);
    await vi.advanceTimersByTimeAsync(INSTALL_PLAN_DEBOUNCE_MS * 2);
    expect(state().bundle).toBe(true);
    expect(api.plan).toHaveBeenCalledTimes(2);
    expect(bundleForced(installPlan())).toBe(false);
  });

  it("reloads the plan with bundle after a pause and drops the answer of the older request", async () => {
    const first = deferred<InstallPlan>(), second = deferred<InstallPlan>();
    const planA = installPlan({ sha256: "aa" }), planB = installPlan({ sha256: "bb", chain: null });
    const { api, flow, state } = setup({ plan: vi.fn().mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise) });
    flow.start();
    await flush();
    flow.setBundle(true);
    expect(state().bundle).toBe(true);
    expect(state().planLoading).toBe(true);
    expect(canInstall(state(), true)).toBe(false);
    expect(api.plan).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(INSTALL_PLAN_DEBOUNCE_MS);
    expect(api.plan).toHaveBeenCalledTimes(2);
    expect(api.plan).toHaveBeenLastCalledWith(expect.objectContaining({ bundle: true }));
    second.resolve(planB);
    await flush();
    first.resolve(planA);
    await flush();
    expect(state().plan).toEqual(planB);
    expect(state().planLoading).toBe(false);
  });

  it("ignores an answer that arrives while the toggle is still waiting, and sends one request for quick toggling", async () => {
    const first = deferred<InstallPlan>();
    const { api, flow, state } = setup({ plan: vi.fn().mockReturnValueOnce(first.promise).mockResolvedValue(installPlan({ sha256: "later" })) });
    flow.start();
    await flush();
    flow.setBundle(true);
    first.resolve(installPlan({ sha256: "stale" }));
    await flush();
    expect(state().plan).toBeNull();
    expect(state().planLoading).toBe(true);
    flow.setBundle(false);
    flow.setBundle(true);
    await vi.advanceTimersByTimeAsync(INSTALL_PLAN_DEBOUNCE_MS * 3);
    expect(api.plan).toHaveBeenCalledTimes(2);
    expect(state().plan?.sha256).toBe("later");
  });

  it("does not touch the state after dispose", async () => {
    const pending = deferred<InstallPlan>();
    const { flow, state } = setup({ plan: vi.fn(() => pending.promise) });
    flow.start();
    await flush();
    flow.dispose();
    pending.resolve(installPlan());
    await flush();
    expect(state().plan).toBeNull();
  });
});

describe("install flow: install", () => {
  const ready = async (patch: Partial<InstallApi> = {}, sudo = true) => {
    const setupResult = setup(patch, sudo);
    setupResult.flow.start();
    await flush();
    return setupResult;
  };

  it("installs with the shown plan as expectation, reports the change and keeps the revert commands", async () => {
    const { api, flow, onInstalled, state } = await ready();
    await flow.install();
    expect(api.install).toHaveBeenCalledWith(expect.objectContaining({ bundle: false, certificatePem: "LEAF" }), installPlan());
    expect(onInstalled).toHaveBeenCalledTimes(1);
    expect(state().result?.revertCommands.join("\n")).toContain("revert.sh");
    expect(state().installing).toBe(false);
    expect(canInstall(state(), true)).toBe(false);
    flow.setBundle(true);
    expect(state().bundle).toBe(false);
  });

  it("starts only one install for a double click", async () => {
    const pending = deferred<ReturnType<typeof installResult>>();
    const { api, flow } = await ready({ install: vi.fn(() => pending.promise) });
    const first = flow.install();
    await flow.install();
    pending.resolve(installResult());
    await first;
    expect(api.install).toHaveBeenCalledTimes(1);
  });

  it("does not install while the plan is outdated, blocked, or sudo is off", async () => {
    const outdated = await ready();
    outdated.flow.setBundle(true);
    await outdated.flow.install();
    expect(outdated.api.install).not.toHaveBeenCalled();
    const mismatch = await ready({ plan: vi.fn(async () => installPlan({ checks: { keyMatchesCertificate: false, namesMissing: [], notYetValid: false, expired: false } })) });
    await mismatch.flow.install();
    expect(mismatch.api.install).not.toHaveBeenCalled();
    const noSudo = await ready({}, false);
    await noSudo.flow.install();
    expect(noSudo.api.install).not.toHaveBeenCalled();
  });

  it("asks for a new preview after a changed server and installs nothing meanwhile", async () => {
    const { api, flow, onInstalled, state } = await ready({ install: vi.fn(async () => { throw "SERVER_CERTS_INSTALL_CHANGED"; }) });
    await flow.install();
    expect(state().failure?.kind).toBe("changed");
    expect(onInstalled).not.toHaveBeenCalled();
    expect(canInstall(state(), true)).toBe(false);
    await flow.install();
    expect(api.install).toHaveBeenCalledTimes(1);
    await flow.loadPlan();
    await flush();
    expect(state().failure).toBeNull();
    expect(canInstall(state(), true)).toBe(true);
  });

  it.each([
    wire("SERVER_CERTS_INSTALL_CONFIGTEST_FAILED", {}, "Syntax error on line 12"),
    wire("SERVER_CERTS_INSTALL_KEY_MISMATCH"),
    wire("SERVER_CERTS_INSTALL_WRITE_FAILED", { path: "/etc/x" }),
    wire("SERVER_CERTS_INSTALL_TIMEOUT"),
  ])("uses up the plan after the failure %s: no second install with it, a reloaded preview unlocks it", async error => {
    const { api, flow, state } = await ready({ install: vi.fn(async () => { throw error; }) });
    await flow.install();
    expect(state().failure).not.toBeNull();
    expect(state().result).toBeNull();
    expect(canInstall(state(), true)).toBe(false);
    await flow.install();
    expect(api.install).toHaveBeenCalledTimes(1);
    await flow.loadPlan();
    expect(state().failure).toBeNull();
    expect(canInstall(state(), true)).toBe(true);
  });

  it("shows a rolled back install with the server output", async () => {
    const { flow, state } = await ready({ install: vi.fn(async () => { throw wire("SERVER_CERTS_INSTALL_CONFIGTEST_FAILED", {}, "Syntax error on line 12"); }) });
    await flow.install();
    expect(state().failure).toEqual({ kind: "rolledBack", message: de["error.SERVER_CERTS_INSTALL_CONFIGTEST_FAILED"], output: "Syntax error on line 12" });
  });

  it("explains an existing backup folder instead of asking for a free path", () => {
    const failure = classifyInstallError(wire("SERVER_CERTS_WRITE_EXISTS", { path: "/var/backups/werkterm/20261206-101500" }));
    expect(failure).toMatchObject({ kind: "error", message: de["renewal.install.exists"] });
    expect(failure.message).toBe("Sicherungsordner existiert bereits. Vorschau neu laden.");
  });

  it("marks the record installed after the install, then reports the change; a failing mark is only a hint", async () => {
    const markInstalled = vi.fn(async () => undefined);
    const order: string[] = [];
    const withMark = (mark: () => Promise<void>) => {
      const s = setup();
      const flow = new InstallFlow({
        api: s.api, source: installSource(cert, server, [importedEntry()])!, cert, sudo: true, loadMaterial: async () => material,
        markInstalled: async result => { order.push(`mark:${result.backupDir}`); await mark(); }, onInstalled: () => { order.push("installed"); },
      });
      return flow;
    };
    const ok = withMark(markInstalled);
    ok.start(); await flush(); await ok.install();
    expect(order).toEqual(["mark:/var/backups/werkterm/20261206-101500", "installed"]);
    expect(ok.getState().result).not.toBeNull();
    expect(ok.getState().markError).toBe("");
    const bad = withMark(async () => { throw wire("CERT_RECORD_UNREADABLE"); });
    bad.start(); await flush(); await bad.install();
    expect(bad.getState().result).not.toBeNull();
    expect(bad.getState().markError).not.toBe("");
    expect(bad.getState().failure).toBeNull();
  });

  it("blocks a further install after an incomplete rollback until the preview is reloaded", async () => {
    const { flow, state } = await ready({
      install: vi.fn(async () => { throw wire("SERVER_CERTS_INSTALL_ROLLBACK_INCOMPLETE", { cause: "SERVER_CERTS_INSTALL_WRITE_FAILED", paths: "/etc/a.conf", backupDir: "/var/backups/werkterm/x" }, "Undo failed"); }),
    });
    await flow.install();
    expect(state().failure).toMatchObject({ kind: "incomplete", paths: ["/etc/a.conf"], backupDir: "/var/backups/werkterm/x", output: "Undo failed" });
    expect(canInstall(state(), true)).toBe(false);
  });

  it("keeps an incomplete rollback on screen when the bundle option is toggled, until the preview is reloaded on purpose", async () => {
    const { api, flow, state } = await ready({
      install: vi.fn(async () => { throw wire("SERVER_CERTS_INSTALL_ROLLBACK_INCOMPLETE", { cause: "x", paths: "/etc/a.conf", backupDir: "/var/backups/werkterm/x" }); }),
    });
    await flow.install();
    flow.setBundle(true);
    await vi.advanceTimersByTimeAsync(INSTALL_PLAN_DEBOUNCE_MS * 2);
    expect(state().bundle).toBe(false);
    expect(state().failure?.kind).toBe("incomplete");
    expect(api.plan).toHaveBeenCalledTimes(1);
    await flow.install();
    expect(api.install).toHaveBeenCalledTimes(1);
    await flow.loadPlan();
    expect(state().failure).toBeNull();
    expect(canInstall(state(), true)).toBe(true);
  });

  it("asks the host to rescan after an open outcome (incomplete rollback, other error) but not after a clean rollback or a changed server", async () => {
    const outcomes: [string, boolean][] = [
      [wire("SERVER_CERTS_INSTALL_ROLLBACK_INCOMPLETE", { cause: "x", paths: "/a", backupDir: "/b" }), true],
      [wire("SERVER_CERTS_INSTALL_TIMEOUT"), true],
      [wire("SERVER_CERTS_INSTALL_CONFIGTEST_FAILED", {}, "x"), false],
      ["SERVER_CERTS_INSTALL_CHANGED", false],
    ];
    for (const [error, rescan] of outcomes) {
      const { flow, onInstalled } = await ready({ install: vi.fn(async () => { throw error; }) });
      await flow.install();
      expect(onInstalled, error).toHaveBeenCalledTimes(rescan ? 1 : 0);
    }
  });
});

describe("install flow: reload and served certificate", () => {
  const installed = async (patch: Partial<InstallApi> = {}) => {
    const setupResult = setup(patch);
    setupResult.flow.start();
    await flush();
    await setupResult.flow.install();
    return setupResult;
  };

  it("reloads only the installed backup folder and only once it succeeded", async () => {
    const early = setup();
    early.flow.start();
    await flush();
    await early.flow.reload();
    expect(early.api.reload).not.toHaveBeenCalled();
    const { api, flow, state } = await installed();
    await flow.reload();
    expect(api.reload).toHaveBeenCalledWith("/var/backups/werkterm/20261206-101500");
    expect(state().reloaded).toEqual(reloadResult());
    await flow.reload();
    expect(api.reload).toHaveBeenCalledTimes(1);
  });

  it("explains a reload that failed and allows another attempt", async () => {
    const { api, flow, state } = await installed({ reload: vi.fn().mockRejectedValueOnce(wire("SERVER_CERTS_RELOAD_NOT_RUNNING", {}, "No running Apache master found")).mockResolvedValue(reloadResult()) });
    await flow.reload();
    expect(state().reloadError).toEqual({ code: "SERVER_CERTS_RELOAD_NOT_RUNNING", message: de["error.SERVER_CERTS_RELOAD_NOT_RUNNING"], output: "No running Apache master found" });
    expect(state().reloaded).toBeNull();
    await flow.reload();
    expect(api.reload).toHaveBeenCalledTimes(2);
    expect(state().reloadError).toBeNull();
    expect(state().reloaded?.active).toBe(true);
  });

  it("never checks the served certificate by itself, only on a click and only after the reload", async () => {
    const { api, flow, state } = await installed();
    await flow.verify({ serverName: "example.test", port: 443 });
    expect(api.verify).not.toHaveBeenCalled();
    await flow.reload();
    await vi.advanceTimersByTimeAsync(10 * 60 * 1000);
    expect(api.verify).not.toHaveBeenCalled();
    await flow.verify({ serverName: "example.test", port: 443 });
    expect(api.verify).toHaveBeenCalledTimes(1);
    expect(api.verify).toHaveBeenCalledWith("example.test", 443, "LEAF");
    expect(state().verify["example.test:443"]).toMatchObject({ status: "done", state: "new" });
    expect(state().verify["www.example.test:443"]).toBeUndefined();
  });

  it("checks every listed name for \"check all\" and reports old, other and failed results per name", async () => {
    const answers = [
      verifyResult({ served: false, servedSha256: cert.fingerprintSha256 }),
      verifyResult({ served: false, servedSha256: null, handshakeError: "connection refused" }),
    ];
    const { api, flow, state } = await installed({ verify: vi.fn().mockResolvedValueOnce(answers[0]).mockResolvedValueOnce(answers[1]) });
    await flow.reload();
    await flow.verifyAll();
    expect(api.verify).toHaveBeenCalledTimes(2);
    expect(state().verify["example.test:443"]).toMatchObject({ status: "done", state: "old" });
    expect(state().verify["www.example.test:443"]).toMatchObject({ status: "done", state: "error" });
  });

  it("shows a failing check as an error entry", async () => {
    const { flow, state } = await installed({ verify: vi.fn(async () => { throw wire("SERVER_CERTS_SESSION_MISSING"); }) });
    await flow.reload();
    await flow.verify({ serverName: "example.test", port: 443 });
    expect(state().verify["example.test:443"]).toEqual({ status: "error", message: de["error.SERVER_CERTS_SESSION_MISSING"] });
  });
});
