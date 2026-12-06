import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import de from "../i18n/de.json";
import { setLanguage } from "../i18n";
import { emptyOrg } from "./certs";
import {
  CERT_ORG, DEFAULT_RENEWAL_KEY, NO_ORG, canDiscardRenewal, defaultOrgId, passphraseState, periodEdit, periodErrorText, renewalKey, discardPlan, discardShellCommands, livePaths, samePathForm, snapshotLivePaths, splitLivePaths, expectFromPlan, extraCertificateNames, inWarnPeriod, localKey, monthValue, openRenewalEntries,
  orgOptions, parseMonth, periodProblem, planBlockers, posixDirname, preparedPaths, recordPaths, remotePeriodFolders, renewalStatus, runDiscard, shellQuote, runImport, runLocalRenewal, runServerPrepare, serverOrganization,
  serverPrepareBlock, suggestedKeyId, validRenewalOrg,
} from "./renewal";
import { certificate, entry, importResult, plan, renewalRecord, scan, server, vhost } from "./renewal.fixtures";
import { vhostWarningCodes } from "./servers";
import type { Channel } from "@tauri-apps/api/core";
import type { SshPrompt } from "./ssh";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));

const invokeMock = vi.mocked(invoke);
const channel = {} as Channel<SshPrompt>;
const target = { certificatePath: certificate(10).path, fingerprintSha256: certificate(10).fingerprintSha256 };
const calls = () => invokeMock.mock.calls.map(([command]) => command);

beforeEach(() => { invokeMock.mockReset(); setLanguage("de"); });
afterEach(() => setLanguage("de"));

describe("period input", () => {
  it("parses month values and rejects anything else", () => {
    expect(parseMonth("2026-12")).toEqual([2026, 12]);
    expect(parseMonth(" 2027-01 ")).toEqual([2027, 1]);
    for (const value of ["", "2026-13", "2026-00", "26-12", "2026-1", "1969-12", "Dezember 2026"]) expect(parseMonth(value)).toBeNull();
    expect(monthValue([2026, 3])).toBe("2026-03");
  });
  it("reports unparsable and reversed periods", () => {
    expect(periodProblem(null, [2027, 1])).toBe("invalid");
    expect(periodProblem([2027, 2], [2027, 1])).toBe("order");
    expect(periodProblem([2027, 1], [2027, 1])).toBeNull();
    expect(periodProblem([2026, 12], [2027, 6])).toBeNull();
  });
  it("re-plans only for a valid period that differs from the loaded plan", () => {
    expect(periodEdit("2026-12", "2027-06", { from: [2026, 12], to: [2027, 6] })).toEqual({ kind: "same" });
    expect(periodEdit("2026-12", "2027-12", { from: [2026, 12], to: [2027, 6] })).toEqual({ kind: "load", period: { from: [2026, 12], to: [2027, 12] } });
    expect(periodEdit("2026-12", "2027-12", null)).toEqual({ kind: "load", period: { from: [2026, 12], to: [2027, 12] } });
    // Half-typed values (as a text fallback of the month input delivers them) never load.
    for (const partial of ["", "2", "202", "2027-", "2027-1"]) expect(periodEdit("2026-12", partial, null)).toEqual({ kind: "invalid" });
    expect(periodEdit("2027-06", "2026-12", null)).toEqual({ kind: "order" });
  });
  it("has an error text only for invalid and reversed periods", () => {
    expect(periodErrorText({ kind: "invalid" })).toBe(de["renewal.period.invalid"]);
    expect(periodErrorText({ kind: "order" })).toBe(de["renewal.period.order"]);
    expect(periodErrorText({ kind: "same" })).toBe("");
    expect(periodErrorText({ kind: "load", period: { from: [2026, 12], to: [2027, 6] } })).toBe("");
  });
});

describe("passphrase", () => {
  it("blocks while the repetition differs or the passphrase is empty", () => {
    expect(passphraseState(false, "", "")).toBe("off");
    expect(passphraseState(false, "secret", "other")).toBe("off");
    expect(passphraseState(true, "", "")).toBe("missing");
    expect(passphraseState(true, "secret", "")).toBe("mismatch");
    expect(passphraseState(true, "secret", "secreT")).toBe("mismatch");
    expect(passphraseState(true, "secret", "secret")).toBe("ok");
  });
});

describe("key and organisation choices", () => {
  it("takes the suggested key and falls back to RSA 3072 for unsupported ones", () => {
    expect(suggestedKeyId(plan())).toBe("rsa-3072");
    expect(suggestedKeyId(plan({ suggestedKey: { kind: "rsa", bits: 4096 } }))).toBe("rsa-4096");
    expect(suggestedKeyId(plan({ suggestedKey: { kind: "ec", curve: "P-384" } }))).toBe("ec-p384");
    expect(suggestedKeyId(plan({ suggestedKey: { kind: "rsa", bits: 1024 } }))).toBe("rsa-3072");
    expect(suggestedKeyId(plan({ suggestedKey: { kind: "ec", curve: "P-521" } }))).toBe("rsa-3072");
  });
  it("maps keys to the local request shape", () => {
    expect(localKey({ kind: "rsa", bits: 2048 })).toEqual({ kind: "rsa", bits: 2048 });
    expect(localKey({ kind: "ec", curve: "P-256" })).toEqual({ kind: "p256", bits: null });
    expect(localKey({ kind: "ec", curve: "P-384" })).toEqual({ kind: "p384", bits: null });
  });
  it("preselects no profile for DV certificates and the certificate's O otherwise", () => {
    expect(defaultOrgId(emptyOrg())).toBe(NO_ORG);
    expect(defaultOrgId({ ...emptyOrg(), organization: "  " })).toBe(NO_ORG);
    expect(defaultOrgId({ ...emptyOrg(), organization: "Muster GmbH" })).toBe(CERT_ORG);
    const options = orgOptions({ ...emptyOrg(), organization: "Muster GmbH", country: "DE" }, [
      { name: "Zweit", organization: "Zweit AG", locality: "", state: "", country: "" },
      { name: "Leer", organization: "", locality: "", state: "", country: "" },
    ]);
    expect(options.map(option => option.id)).toEqual([NO_ORG, CERT_ORG, "profile:Zweit"]);
    expect(orgOptions(emptyOrg(), []).map(option => option.id)).toEqual([NO_ORG]);
  });
  it("sends an empty organisation as null and validates the backend limits", () => {
    expect(serverOrganization(null)).toBeNull();
    expect(serverOrganization({ ...emptyOrg(), organization: "   " })).toBeNull();
    expect(serverOrganization({ ...emptyOrg(), organization: " Muster GmbH " })).toBe("Muster GmbH");
    expect(validRenewalOrg("Muster GmbH")).toBe(true);
    expect(validRenewalOrg("a".repeat(65))).toBe(false);
    expect(validRenewalOrg('Muster "GmbH"')).toBe(false);
    expect(validRenewalOrg("Muster\\GmbH")).toBe(false);
    expect(validRenewalOrg("Muster\nGmbH")).toBe(false);
    expect(validRenewalOrg(null)).toBe(true);
    expect(validRenewalOrg("   ")).toBe(false);
    expect(validRenewalOrg(` ${"a".repeat(64)} `)).toBe(true);
    expect(validRenewalOrg("O'Reilly")).toBe(true);
    expect(validRenewalOrg("Müller & Söhne")).toBe(true);
  });
  it.each([
    "­", "؜", "᠎", "​", "‏", "‪", "‮", "⁠", "⁤", "⁦", "⁯", "﻿", "￹", "￻",
  ])("rejects the format character %j like the backend", char => {
    expect(validRenewalOrg(`Muster${char}GmbH`)).toBe(false);
    expect(validRenewalOrg(`${char}Muster GmbH`)).toBe(false);
  });
  it("keeps the default key choice as the fallback", () => {
    expect(renewalKey("unknown")).toEqual(renewalKey(DEFAULT_RENEWAL_KEY));
    expect(renewalKey(DEFAULT_RENEWAL_KEY)).toEqual({ kind: "rsa", bits: 3072 });
  });
});

describe("plan blockers", () => {
  it("blocks on unsafe paths, an existing period and a missing OpenSSL", () => {
    expect(serverPrepareBlock(plan())).toBeNull();
    for (const code of ["SERVER_CERTS_WRITE_UNSAFE_PATH", "SERVER_CERTS_RENEWAL_PERIOD_EXISTS", "SERVER_CERTS_RENEWAL_OPENSSL_MISSING"]) {
      expect(planBlockers(plan({ warnings: [code] }))).toEqual([code]);
      expect(serverPrepareBlock(plan({ warnings: [code] }))).toBe(de[`error.${code}` as keyof typeof de]);
    }
    expect(planBlockers(plan({ openssl: { available: false, path: null, version: null } }))).toEqual(["SERVER_CERTS_RENEWAL_OPENSSL_MISSING"]);
  });
  it("does not block on notes and on a plan without target paths it names the reason", () => {
    expect(serverPrepareBlock(plan({ warnings: ["SERVER_CERTS_RENEWAL_KEY_TYPE_CHANGED"] }))).toBeNull();
    expect(serverPrepareBlock(plan({ keyPath: null }))).toBe(de["renewal.block.targets"]);
    expect(serverPrepareBlock(plan({ layout: "none" }))).toBe(de["renewal.block.layout"]);
  });
  it("builds the expectation from the shown plan", () => {
    const shown = plan();
    expect(expectFromPlan(shown)).toEqual({
      periodName: "12.2026-06.2027", keyPath: shown.keyPath, csrPath: shown.csrPath, names: ["example.test"], create: shown.create.map(item => item.path),
    });
    expect(expectFromPlan(plan({ csrPath: null }))).toBeNull();
  });
});

describe("prepare on the server", () => {
  const prepared = {
    recordFolder: "/certs/example.test-2026-12-06", period: plan().period, keyPath: plan().keyPath, csrPath: plan().csrPath,
    csrPem: "-----BEGIN CERTIFICATE REQUEST-----\nAAAA\n-----END CERTIFICATE REQUEST-----\n", created: [], warnings: [],
  };
  const run = (org: string | null = null) => runServerPrepare({
    server, onPrompt: channel, plan: plan(), target, key: { kind: "rsa", bits: 3072 }, organization: org, storeBase: "/certs",
  });

  it("sends the expectation, period, key, null organisation and store, and maps the result", async () => {
    invokeMock.mockResolvedValueOnce(prepared);
    const outcome = await run();
    expect(invokeMock).toHaveBeenCalledWith("server_certs_renewal_prepare", {
      server, onPrompt: channel, target, period: { from: [2026, 12], to: [2027, 6] }, expect: expectFromPlan(plan()),
      key: { kind: "rsa", bits: 3072 }, subjectOrg: null, store: { base: "/certs" },
    });
    expect(outcome).toEqual({ kind: "ok", view: {
      mode: "server", recordFolder: prepared.recordFolder, csrPem: prepared.csrPem, csrPath: prepared.csrPath, keyPath: prepared.keyPath,
      period: "12.2026-06.2027", warnings: [],
    } });
  });
  it("passes a chosen organisation", async () => {
    invokeMock.mockResolvedValueOnce(prepared);
    await run("Muster GmbH");
    expect(invokeMock.mock.calls[0][1]).toMatchObject({ subjectOrg: "Muster GmbH" });
  });
  it("offers a plan reload when the server changed meanwhile", async () => {
    invokeMock.mockRejectedValueOnce("SERVER_CERTS_RENEWAL_CHANGED");
    expect(await run()).toEqual({ kind: "changed", message: de["error.SERVER_CERTS_RENEWAL_CHANGED"] });
  });
  it("reports other errors with their translated text and the leftover paths", async () => {
    invokeMock.mockRejectedValueOnce(`SERVER_CERTS_RENEWAL_ROLLBACK_INCOMPLETE: ${JSON.stringify({ args: { cause: "SERVER_CERTS_WRITE_FAILED", paths: "/a/key, /a/csr" } })}`);
    const outcome = await run();
    expect(outcome.kind).toBe("error");
    expect(outcome.kind === "error" && outcome.message).toContain("/a/key, /a/csr");
  });
  it("refuses a plan without target paths without calling the server", async () => {
    const outcome = await runServerPrepare({ server, onPrompt: channel, plan: plan({ keyPath: null }), target, key: { kind: "rsa", bits: 3072 }, organization: null, storeBase: "/certs" });
    expect(outcome.kind).toBe("error");
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe("local renewal (certificate outside a store layout)", () => {
  const created = {
    folder: "/certs/example.test-2026-12-06", keyPath: "/certs/example.test-2026-12-06/example.test.key", csrPath: "/certs/example.test-2026-12-06/example.test.csr",
    csrPem: "PEM", subject: "CN=example.test", names: ["example.test"], keyDescription: {}, recordFile: "/certs/example.test-2026-12-06/werkterm-renewal.json",
  };
  const local = (passphrase: string, extra = {}) => {
    const create = vi.fn().mockResolvedValue(created);
    return { create, run: () => runLocalRenewal({
      server, plan: plan({ layout: "none", orderOptions: ["www.example.test"] }), target, key: { kind: "ec", curve: "P-256" }, org: null, passphrase,
      baseDir: "/certs", create, ...extra,
    }) };
  };

  it("generates the key locally without a passphrase by default and records no server paths", async () => {
    const { create, run } = local("");
    const outcome = await run();
    expect(create).toHaveBeenCalledWith({
      baseDir: "/certs", project: null, names: ["example.test"], organization: null, key: { kind: "p256", bits: null }, passphrase: null,
      renewal: {
        serverId: server.id, serverName: server.name, certificatePath: target.certificatePath, previousFingerprintSha256: target.fingerprintSha256,
        layout: "none", domainFolder: null, period: null,
        remote: { keyPath: null, csrPath: null, certFolder: null, previousFiles: { certificate: null, key: null, chain: null } },
        names: ["example.test"], orderOptions: ["www.example.test"],
      },
    });
    expect(outcome).toMatchObject({ kind: "ok", view: { mode: "local", recordFolder: created.folder, period: null } });
    expect(invokeMock).not.toHaveBeenCalled();
  });
  it("sends a typed passphrase for this one call only", async () => {
    const { create, run } = local("geheim");
    await run();
    expect(create.mock.calls[0][0].passphrase).toBe("geheim");
    expect(JSON.stringify(await run())).not.toContain("geheim");
  });
  it("maps a field error of the backend to its message", async () => {
    const create = vi.fn().mockRejectedValue(`CERT_INVALID_INPUT: ${JSON.stringify({ detail: "passphrase" })}`);
    const outcome = await runLocalRenewal({ server, plan: plan({ layout: "none" }), target, key: { kind: "rsa", bits: 3072 }, org: null, passphrase: "x", baseDir: "/certs", create });
    expect(outcome).toEqual({ kind: "error", message: de["cert.req.error.passphrase"] });
  });
});

describe("import", () => {
  it("previews without writing and passes the expected names", async () => {
    const run = vi.fn().mockResolvedValue(importResult());
    const outcome = await runImport({ folder: "/certs/a", sources: ["/dl/c.pem"], expectedNames: ["example.test"], write: false, run });
    expect(run).toHaveBeenCalledWith({ folder: "/certs/a", sources: ["/dl/c.pem"], expectedNames: ["example.test"], write: false, overwrite: false });
    expect(outcome.kind).toBe("ok");
  });
  it("asks for an overwrite when the target exists and then writes with overwrite", async () => {
    const run = vi.fn().mockRejectedValueOnce("CERT_IMPORT_EXISTS").mockResolvedValueOnce(importResult({ written: "example.test.crt" }));
    expect(await runImport({ folder: "/certs/a", sources: ["/dl/c.pem"], write: true, run })).toEqual({ kind: "exists" });
    expect(run.mock.calls[0][0]).toEqual({ folder: "/certs/a", sources: ["/dl/c.pem"], write: true, overwrite: false });
    const second = await runImport({ folder: "/certs/a", sources: ["/dl/c.pem"], write: true, overwrite: true, run });
    expect(run.mock.calls[1][0]).toMatchObject({ write: true, overwrite: true });
    expect(second).toMatchObject({ kind: "ok", result: { written: "example.test.crt" } });
  });
  it("shows other errors translated", async () => {
    const run = vi.fn().mockRejectedValue("CERT_IMPORT_NO_MATCHING_LEAF");
    expect(await runImport({ folder: "/certs/a", sources: ["/dl/c.pem"], write: false, run })).toEqual({
      kind: "error", message: de["error.CERT_IMPORT_NO_MATCHING_LEAF"],
    });
  });
  it("lists names beyond the request as information only", () => {
    expect(extraCertificateNames(["DNS:example.test", "DNS:WWW.example.test.", "DNS:extra.example.test", "IP:10.0.0.1"], ["example.test", "www.example.test"]))
      .toEqual(["extra.example.test", "IP:10.0.0.1"]);
    expect(extraCertificateNames(["DNS:example.test"], undefined)).toEqual([]);
    expect(extraCertificateNames(["DNS:example.test"], [])).toEqual([]);
  });
});

describe("discard", () => {
  it("only archives the local record folder, never a server command", async () => {
    invokeMock.mockResolvedValue("/certs/_archive/example.test-2026-12-06");
    const result = await runDiscard({ recordFolder: "/certs/example.test-2026-12-06", baseDir: "/certs" });
    expect(calls()).toEqual(["cert_store_archive"]);
    expect(invokeMock).toHaveBeenCalledWith("cert_store_archive", { baseDir: "/certs", path: "/certs/example.test-2026-12-06" });
    expect(result).toEqual({ archivedTo: "/certs/_archive/example.test-2026-12-06" });
  });
  it("passes an archive failure on without any server call", async () => {
    invokeMock.mockRejectedValue("CERT_FAILED");
    await expect(runDiscard({ recordFolder: "/certs/x", baseDir: "/certs" })).rejects.toBe("CERT_FAILED");
    expect(calls()).toEqual(["cert_store_archive"]);
  });
  it("takes the server paths from the scanned period the record names", () => {
    const cert = certificate(10, { preparedPeriods: [
      { period: "06.2026-12.2026", keyPath: "/k1", csrPath: "/c1" }, { period: "12.2026-06.2027", keyPath: "/k2", csrPath: null },
    ] });
    expect(preparedPaths(cert, entry())).toEqual({ keyPath: "/k2", csrPath: null });
    expect(preparedPaths(cert, entry({ renewal: renewalRecord({ period: "01.2030-06.2030" }) }))).toBeNull();
    expect(preparedPaths(cert, entry({ renewal: undefined }))).toBeNull();
  });
});

describe("server shell commands", () => {
  it("derives POSIX parents and quotes single quotes", () => {
    expect(posixDirname("/a/b/c.key")).toBe("/a/b");
    expect(posixDirname("/c.key")).toBe("/");
    expect(posixDirname("c.key")).toBeNull();
    expect(shellQuote("/srv/it's here/a.key")).toBe(`'/srv/it'\\''s here/a.key'`);
  });
  it("quotes a path with a quote and a space in every command", () => {
    const commands = discardShellCommands({ keyPath: "/etc/ssl key/o'neil/12.2026-06.2027/a.key", csrPath: "/etc/ssl key/o'neil/12.2026-06.2027/a.csr" }, new Set()).split("\n");
    expect(commands).toEqual([
      `rm -- '/etc/ssl key/o'\\''neil/12.2026-06.2027/a.key'`,
      `rm -- '/etc/ssl key/o'\\''neil/12.2026-06.2027/a.csr'`,
      `rmdir -- '/etc/ssl key/o'\\''neil/12.2026-06.2027'`,
    ]);
  });
  it("lists one folder for the flat layout and two for the nested layout", () => {
    expect(remotePeriodFolders({ keyPath: "/ssl/12.2026-06.2027/a.key", csrPath: "/ssl/12.2026-06.2027/a.csr" })).toEqual(["/ssl/12.2026-06.2027"]);
    expect(remotePeriodFolders({ keyPath: "/ssl.key/d/12.2026-06.2027/a.key", csrPath: "/ssl.csr/d/12.2026-06.2027/a.csr" }))
      .toEqual(["/ssl.key/d/12.2026-06.2027", "/ssl.csr/d/12.2026-06.2027"]);
  });
  it("builds no command without a current server scan", () => {
    expect(discardShellCommands({ keyPath: "/a/b.key", csrPath: "/a/b.csr" }, null)).toBe("");
  });
  it("resolves dot segments before comparing with live paths", () => {
    expect(samePathForm("/etc/ssl.key/ex/./p/../p/a.key")).toBe("/etc/ssl.key/ex/p/a.key");
    expect(discardShellCommands({ keyPath: "/etc/ssl.key/ex/p/a.key", csrPath: null }, livePaths(scan([vhost(certificate(10), { tls: { ...vhost(certificate(10)).tls, certificateKeyFiles: ["/etc/ssl.key/ex/./p/a.key"] } })])))).toBe("");
  });
  it("skips missing paths and never builds a command for the root folder", () => {
    expect(discardShellCommands({ keyPath: "/a.key", csrPath: null }, new Set())).toBe("rm -- '/a.key'");
    expect(discardShellCommands({ keyPath: null, csrPath: null }, new Set())).toBe("");
  });
  it("collects every configured file of all vhosts as live paths", () => {
    const tls = { ...vhost(certificate(10)).tls, certificateKeyFiles: ["/k//a.key"], certificateChainFiles: ["/c/chain.pem"], caCertificateFiles: ["/c/ca.pem"] };
    const live = livePaths(scan([vhost(certificate(10), { tls }), vhost(certificate(10, { path: "/other.crt" }))]));
    expect([...(live ?? [])].sort()).toEqual([certificate(10).path, "/c/ca.pem", "/c/chain.pem", "/k/a.key", "/other.crt", "/other.key"].sort());
    expect(splitLivePaths(["/k/a.key", "//k/a.key", "/k/b.key"], new Set(["/k/a.key"]))).toEqual({ free: ["/k/b.key"], live: ["/k/a.key", "//k/a.key"] });
    expect(splitLivePaths(["/k/a.key"], null)).toEqual({ free: ["/k/a.key"], live: [] });
  });
  it("leaves a live key of a prepared period and its folder out of the commands", () => {
    const remote = { keyPath: "/ssl.key/d/12.2026-06.2027/a.key", csrPath: "/ssl.csr/d/12.2026-06.2027/a.csr" };
    const result = discardPlan(remote, new Set(["/ssl.key/d/12.2026-06.2027/a.key"]));
    expect(result.live).toEqual(["/ssl.key/d/12.2026-06.2027/a.key"]);
    expect(result.commands.split("\n")).toEqual(["rm -- '/ssl.csr/d/12.2026-06.2027/a.csr'", "rmdir -- '/ssl.csr/d/12.2026-06.2027'"]);
    // Another live file below the folder also blocks its rmdir.
    expect(discardShellCommands(remote, new Set(["/ssl.csr/d/12.2026-06.2027/sub/x.pem"]))).not.toContain("rmdir -- '/ssl.csr/");
    expect(discardPlan(remote, new Set([remote.keyPath, remote.csrPath])).commands).toBe("");
  });
  it("treats a stale or missing snapshot as an unchecked server", () => {
    const snapshot = { key: "k1", scan: scan([vhost(certificate(10))]) };
    expect(snapshotLivePaths(undefined, "k1")).toBeNull();
    expect(snapshotLivePaths(snapshot, "k2")).toBeNull();
    expect(snapshotLivePaths(snapshot, undefined)).toBeNull();
    expect(snapshotLivePaths(snapshot, "k1")?.has(certificate(10).path)).toBe(true);
  });
});

describe("prepared renewals of a certificate", () => {
  it("is in its warn period at or below the server's warn days, expired included", () => {
    expect(inWarnPeriod(certificate(31), 30)).toBe(false);
    expect(inWarnPeriod(certificate(30), 30)).toBe(true);
    expect(inWarnPeriod(certificate(-1), 30)).toBe(true);
    expect(inWarnPeriod(certificate(45), undefined)).toBe(false);
    expect(inWarnPeriod(certificate(45), 60)).toBe(true);
  });
  it("matches open local server renewals of this server only", () => {
    const cert = certificate(10);
    expect(openRenewalEntries(cert, server, [entry()])).toHaveLength(1);
    expect(openRenewalEntries(cert, server, [entry({ certificate: {} as never })])).toHaveLength(0);
    expect(openRenewalEntries(cert, server, [entry({ renewal: renewalRecord({ mode: "local", period: null, keyOnServer: false }) })])).toHaveLength(0);
    expect(openRenewalEntries(cert, server, [entry({ renewal: renewalRecord({ serverId: "other" }) })])).toHaveLength(0);
    // Name fallback (record without a certificate path): no overlapping name, no match.
    expect(openRenewalEntries(cert, server, [entry({ csr: null, domain: "unrelated.example.test", renewal: renewalRecord({ certificatePath: "" }) })])).toHaveLength(0);
  });
  it("matches by connection id and certificate path, not by display name", () => {
    const cert = certificate(10);
    // Same display name, different connection: no match.
    expect(openRenewalEntries(cert, { ...server, id: "apache-2" }, [entry()])).toHaveLength(0);
    // Renamed connection: still the same id, still a match.
    const renamed: typeof server = { ...server, name: "renamed.example.test" };
    expect(openRenewalEntries(cert, renamed, [entry()])).toHaveLength(1);
    expect(openRenewalEntries(cert, server, [entry({ renewal: renewalRecord({ serverName: "old name" }) })])).toHaveLength(1);
    // Another certificate of this server with overlapping names: the recorded path decides.
    expect(openRenewalEntries(certificate(10, { path: "/etc/apache2/ssl.crt/other/example.test.crt" }), server, [entry()])).toHaveLength(0);
    // Without a recorded path the names decide.
    expect(openRenewalEntries(certificate(10, { path: "/elsewhere.crt" }), server, [entry({ renewal: renewalRecord({ certificatePath: "" }) })])).toHaveLength(1);
    expect(renewalStatus(cert, { ...server, id: "apache-2" }, [entry()])).toBeNull();
  });
  it("offers discarding only while the folder holds no certificate", () => {
    expect(canDiscardRenewal(entry())).toBe(true);
    expect(canDiscardRenewal(entry({ certificate: {} as never }))).toBe(false);
    expect(canDiscardRenewal(entry({ renewal: undefined }))).toBe(false);
  });
  it("reports periods from the scan and the local record, with the folder only when it exists", () => {
    const withServerPeriod = certificate(10, { preparedPeriods: [{ period: "12.2026-06.2027", keyPath: "/k", csrPath: "/c" }] });
    expect(renewalStatus(certificate(10), server, [])).toBeNull();
    expect(renewalStatus(withServerPeriod, server, [])).toEqual({ periods: ["12.2026-06.2027"], entry: null });
    const local = entry();
    expect(renewalStatus(withServerPeriod, server, [local])).toEqual({ periods: ["12.2026-06.2027"], entry: local });
    expect(renewalStatus(certificate(10), server, [local])).toEqual({ periods: ["12.2026-06.2027"], entry: local });
  });
});

describe("scan warnings", () => {
  const unreadable = { warnings: ["SERVER_CERTS_PREPARED_UNREADABLE", "SERVER_CERTS_FILE_MISSING"], certificateError: "SERVER_CERTS_FILE_MISSING" };
  it("hides the per-vhost unreadable notice only while the global key folder warning is shown", () => {
    const host = vhost(certificate(10), unreadable);
    expect(vhostWarningCodes(host, [])).toEqual(["SERVER_CERTS_PREPARED_UNREADABLE"]);
    expect(vhostWarningCodes(host, ["SERVER_CERTS_KEY_FOLDER_UNREADABLE"])).toEqual([]);
    expect(vhostWarningCodes(host, ["SERVER_CERTS_READ_LIMIT"])).toEqual(["SERVER_CERTS_PREPARED_UNREADABLE"]);
  });
});

describe("recorded server paths", () => {
  it("prefers the paths from the renewal record over the scan", () => {
    const recorded = { ...renewalRecord({ period: "01.2030-06.2030" }),
      keyPath: "/certs/keys/a.test/01.2030-06.2030/a.test.key", csrPath: "/certs/csrs/a.test/01.2030-06.2030/a.test.csr" } as const;
    const cert = { preparedPeriods: [{ period: "01.2030-06.2030", keyPath: "/elsewhere.key", csrPath: null }] };
    expect(preparedPaths(cert, { renewal: recorded })).toEqual({ keyPath: recorded.keyPath, csrPath: recorded.csrPath });
    expect(recordPaths({ renewal: { ...recorded, keyPath: null, csrPath: null } })).toBeNull();
  });
});

describe("incomplete scans", () => {
  it("knows no live paths when a vhost configuration was not read completely", () => {
    const unread = vhost(certificate(10), { tls: { ...vhost(certificate(10)).tls, certificateFiles: [], certificateKeyFiles: [] }, warnings: ["SERVER_CERTS_INVALID_CONFIG"] });
    expect(livePaths(scan([vhost(certificate(10)), unread]))).toBeNull();
    const macro = vhost(certificate(10), { tls: { ...vhost(certificate(10)).tls, unresolved: true } });
    expect(livePaths(scan([macro]))).toBeNull();
    expect(livePaths({ ...scan([vhost(certificate(10))]), skipped: 1 })).toBeNull();
    expect(livePaths({ ...scan([vhost(certificate(10))]), warnings: ["SERVER_CERTS_READ_LIMIT"] })).toBeNull();
    expect(livePaths(scan([vhost(certificate(10))]))).not.toBeNull();
  });
});

describe("inherited keys", () => {
  it("knows no live paths when a vhost has a certificate but no key directive", () => {
    const inherited = vhost(certificate(10), { tls: { ...vhost(certificate(10)).tls, certificateKeyFiles: [] } });
    expect(livePaths(scan([inherited]))).toBeNull();
  });
});

describe("inherited certificates", () => {
  it("knows no live paths when a vhost configures neither certificate nor key itself", () => {
    const bare = vhost(certificate(10), { tls: { ...vhost(certificate(10)).tls, certificateFiles: [], certificateKeyFiles: [] } });
    const bareTls = { ...bare, tls: { ...bare.tls, sslEngine: "on" } };
    expect(livePaths(scan([vhost(certificate(10)), bareTls]))).toBeNull();
    // An unparsable block looks like plain HTTP but may hide certificate files.
    expect(livePaths(scan([vhost(certificate(10)), { ...bare, tls: { ...bare.tls, sslEngine: null }, warnings: ["SERVER_CERTS_INVALID_CONFIG"] }]))).toBeNull();
    // A plain HTTP vhost (no SSLEngine, no certificate) uses no certificate files.
    expect(livePaths(scan([vhost(certificate(10)), { ...bare, tls: { ...bare.tls, sslEngine: null } }]))?.has(certificate(10).path)).toBe(true);
  });
});
