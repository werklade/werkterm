import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  archiveErrorText, archiveStoreFolder, listStoreArchive, restoreStoreFolder, deleteArchivedStoreFolder, storeRemoveInfo,
  addExtraName, commonName, createRequest, entryState, entryViewSource, exportErrorText, exportExtension, exportFileName, exportPassphraseProblem, exportWithOverwrite,
  createLatestGuard, finishAttempt, requestDomain, fetchChain, fetchHostError, folderStem, formatDateTime, handshakeText, joinPath, KEY_CHOICES, listStore, localDate, MAX_EXTRA_NAMES, openCertView, organizationPayload,
  parsePort, removeExtraName, requestFieldError, requestFolderName, requestNames, sortEntries, sourceLabel, statusBadge, unwatchStore, validateName, watchStore,
  buildOverview, createProject, defaultProfile, expiryListText, filterEntries, groupEntries, moveToProject, profileForProject, profileNameProblem, projectErrorText, setDefaultProfile, sortProfiles,
  summarize, summaryText, validateProjectName, listProjects, pathSeparator,
  assignmentKey, buildProfileFromSubject, dropAssignmentKeys, dropProfileAssignments, entryAssignmentKey, entrySubjectOrg, hasOrgData, matchingProfiles, movedLocation, moveAssignmentKey, orgMatches, orgSaveProblem, orgSummary,
  profileAssignment, renameAssignedProfile, resolveEntryProfile, setProfileAssignment,
  type CertView, type ExportInput, type RequestForm, type StoreEntry, type SubjectOrg,
} from "./certs";
import { defaultOverviewView } from "./certProject";
import type { CertOrgProfile } from "./settings";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);
beforeEach(() => invokeMock.mockReset());

const view: CertView = { kind: "certificates", certificates: [], csr: null, contains_private_key: false, skipped_blocks: 0, chain_ordered: true };

describe("statusBadge", () => {
  const base = { days_left: 100, days_until_valid: null, not_before: 1_700_000_000 };
  it("shows a valid certificate in green", () => {
    expect(statusBadge({ ...base, status: "valid" })).toEqual({ tone: "ok", text: "Gültig" });
  });
  it("shows an expiring certificate in yellow with the remaining days", () => {
    expect(statusBadge({ ...base, status: "expiring", days_left: 5 })).toEqual({ tone: "warn", text: "Läuft in 5 Tagen ab" });
    expect(statusBadge({ ...base, status: "expiring", days_left: 1 }).text).toBe("Läuft in 1 Tag ab");
  });
  it("shows an expired certificate in red with the days since expiry", () => {
    expect(statusBadge({ ...base, status: "expired", days_left: -3 })).toEqual({ tone: "bad", text: "Abgelaufen seit 3 Tagen" });
    expect(statusBadge({ ...base, status: "expired", days_left: -1 }).text).toBe("Abgelaufen seit 1 Tag");
  });
  it("shows a not yet valid certificate in yellow with its start date", () => {
    const badge = statusBadge({ ...base, status: "not_yet_valid", days_until_valid: 4 });
    expect(badge.tone).toBe("warn");
    expect(badge.text).toBe(`Gültig ab ${formatDateTime(1_700_000_000)}`);
  });
});

describe("commonName", () => {
  it("extracts the CN and falls back to the subject", () => {
    expect(commonName("C=DE, O=Org, CN=example.com")).toBe("example.com");
    expect(commonName(String.raw`CN=one\u{000A}\u{200B}, O=Example`)).toBe(String.raw`one\u{000A}\u{200B}`);
    expect(commonName(String.raw`CN=one\two,three, O=Example`)).toBe(String.raw`one\two,three`);
    expect(commonName("O=Only")).toBe("O=Only");
  });
});

describe("openCertView", () => {
  it("labels remote paths with the session title when available", () => {
    const source = { kind: "remote", id: 7, path: "/etc/a.pem" } as const;
    expect(sourceLabel({ ...source, sessionTitle: "Production" })).toBe("Production: /etc/a.pem");
    expect(sourceLabel(source)).toBe("/etc/a.pem");
  });
  it("passes the source specific arguments", async () => {
    invokeMock.mockResolvedValue(view);
    await openCertView({ kind: "file", path: "C:\\a.pem" });
    await openCertView({ kind: "remote", id: 7, path: "/etc/a.pem", sessionTitle: "Production" });
    await openCertView({ kind: "wsl", distro: "Ubuntu", path: "/etc/a.pem" });
    expect(invokeMock.mock.calls).toEqual([
      ["cert_view_file", { path: "C:\\a.pem", password: null }],
      ["cert_view_remote", { id: 7, path: "/etc/a.pem", password: null }],
      ["cert_view_wsl", { distro: "Ubuntu", path: "/etc/a.pem", password: null }],
    ]);
  });
  it("asks for the PKCS#12 password and retries with it", async () => {
    invokeMock.mockRejectedValueOnce("CERT_P12_PASSWORD_REQUIRED").mockRejectedValueOnce("CERT_P12_PASSWORD_WRONG").mockResolvedValueOnce(view);
    const source = { kind: "file", path: "/a.p12" } as const;
    expect(await openCertView(source)).toEqual({ kind: "password", wrong: false });
    expect(await openCertView(source, "bad")).toEqual({ kind: "password", wrong: true });
    expect(await openCertView(source, "good")).toEqual({ kind: "ok", view });
    expect(invokeMock.mock.calls.map(call => (call[1] as { password: string | null }).password)).toEqual([null, "bad", "good"]);
  });
  it("reports other errors as text", async () => {
    invokeMock.mockRejectedValueOnce("CERT_UNRECOGNISED");
    expect(await openCertView({ kind: "file", path: "/a.bin" })).toMatchObject({ kind: "error" });
  });
});

describe("joinPath", () => {
  it("uses the separator of the base path", () => {
    expect(joinPath("C:\\Certs\\example.com-2026-12-03", "a.crt")).toBe("C:\\Certs\\example.com-2026-12-03\\a.crt");
    expect(joinPath("/home/me/certs/example.com-2026-12-03", "a.crt")).toBe("/home/me/certs/example.com-2026-12-03/a.crt");
  });
  it("uses a backslash only for drive-letter and UNC paths", () => {
    expect(joinPath("\\\\server\\share\\certs", "a.crt")).toBe("\\\\server\\share\\certs\\a.crt");
    expect(joinPath("C:/certs", "a.crt")).toBe("C:/certs\\a.crt");
    expect(joinPath("/home/me/odd\\name", "a.crt")).toBe("/home/me/odd\\name/a.crt");
    expect(joinPath("relative/dir", "a.crt")).toBe("relative/dir/a.crt");
  });
  it("does not double a trailing separator", () => {
    expect(joinPath("C:\\Certs\\", "a.crt")).toBe("C:\\Certs\\a.crt");
    expect(joinPath("/", "a.crt")).toBe("/a.crt");
    expect(joinPath("/data//", "a.crt")).toBe("/data/a.crt");
  });
});

describe("names and validation", () => {
  it("accepts DNS names and rejects the rest", () => {
    for (const name of ["example.com", " Example.COM ", "a.b.c.example.org", "xn--bcher-kva.example", "localhost", "my_host.example.com"]) expect(validateName(name), name).toBeNull();
    expect(validateName("")).toBe("required");
    expect(validateName("   ")).toBe("required");
    expect(validateName("bücher.example")).toBe("punycode");
    for (const name of ["-a.com", "a-.com", "a..com", "example.com.", "ex ample.com", "*.example.com", "http://example.com", "a".repeat(64) + ".com"]) expect(validateName(name), name).toBe("invalid");
  });
  it("allows a leading wildcard only for extra names", () => {
    expect(validateName("*.example.com", true)).toBeNull();
    expect(validateName("*.*.example.com", true)).toBe("invalid");
    expect(validateName("*", true)).toBe("invalid");
  });
  it("adds trimmed lowercase names and ignores blanks, duplicates and anything over the limit", () => {
    let list = addExtraName([], "  WWW.Example.com ");
    expect(list).toEqual(["www.example.com"]);
    list = addExtraName(list, "   ");
    list = addExtraName(list, "www.EXAMPLE.com");
    expect(list).toHaveLength(1);
    let many: string[] = [];
    for (let index = 0; index < MAX_EXTRA_NAMES + 5; index++) many = addExtraName(many, `h${index}.example.com`);
    expect(many).toHaveLength(MAX_EXTRA_NAMES);
    expect(addExtraName(many, "more.example.com")).toHaveLength(MAX_EXTRA_NAMES);
  });
  it("removes by index", () => {
    expect(removeExtraName(["a", "b", "c"], 1)).toEqual(["a", "c"]);
  });
});

describe("requestNames and folder names", () => {
  it("builds the names per certificate type", () => {
    expect(requestNames("single", "Example.com ", true, [])).toEqual(["example.com", "www.example.com"]);
    expect(requestNames("single", "example.com", false, ["ignored.example.com"])).toEqual(["example.com"]);
    expect(requestNames("wildcard", "example.com", true, ["ignored.example.com"])).toEqual(["*.example.com", "example.com"]);
    expect(requestNames("multi", "example.com", true, ["Mail.example.com", "mail.example.com", "example.com", "*.shop.example.com"])).toEqual(["example.com", "mail.example.com", "*.shop.example.com"]);
    expect(requestNames("single", "  ", true, [])).toEqual([]);
  });
  it("adds no www to a domain that already starts with www.", () => {
    expect(requestNames("single", "www.example.com", true, [])).toEqual(["www.example.com"]);
    expect(requestNames("single", "wwwx.example.com", true, [])).toEqual(["wwwx.example.com", "www.wwwx.example.com"]);
  });
  it("strips a typed leading *. for wildcard requests only", () => {
    expect(requestDomain("wildcard", " *.Example.com ")).toBe("example.com");
    expect(requestDomain("single", "*.example.com")).toBe("*.example.com");
    expect(requestNames("wildcard", "*.example.com", true, [])).toEqual(["*.example.com", "example.com"]);
    expect(folderStem("wildcard", "*.example.com")).toBe("wildcard.example.com");
    expect(validateName(requestDomain("wildcard", "*.example.com"))).toBeNull();
    expect(validateName(requestDomain("single", "*.example.com"))).toBe("invalid");
  });
  it("keeps the whole request within the backend limit of 100 names", () => {
    expect(MAX_EXTRA_NAMES).toBe(99);
    const extras = Array.from({ length: MAX_EXTRA_NAMES }, (_, index) => `h${index}.example.com`);
    expect(requestNames("multi", "example.com", true, extras)).toHaveLength(100);
  });
  it("derives the folder stem and name", () => {
    expect(folderStem("single", " Example.com ")).toBe("example.com");
    expect(folderStem("multi", "example.com")).toBe("example.com");
    expect(folderStem("wildcard", "example.com")).toBe("wildcard.example.com");
    expect(requestFolderName("wildcard", "example.com", "2026-12-03")).toBe("wildcard.example.com-2026-12-03");
  });
  it("formats the local date with zero padding", () => {
    expect(localDate(new Date(2026, 0, 5, 23, 59))).toBe("2026-01-05");
    expect(localDate(new Date(2026, 11, 31, 0, 0))).toBe("2026-12-31");
  });
});

describe("organizationPayload", () => {
  it("omits blank fields and uppercases the country", () => {
    expect(organizationPayload({ organization: " Example GmbH ", locality: " ", state: "", country: " de " })).toEqual({ organization: "Example GmbH", country: "DE" });
  });
  it("is null when everything is blank", () => {
    expect(organizationPayload({ organization: " ", locality: "", state: "", country: "" })).toBeNull();
  });
});

describe("createRequest", () => {
  const form = (patch: Partial<RequestForm> = {}): RequestForm => ({
    baseDir: "/certs", kind: "multi", domain: " Example.com ", includeWww: true, extraNames: ["Mail.example.com"],
    org: { organization: "", locality: "", state: "", country: "" }, key: KEY_CHOICES[0], passphrase: "", ...patch,
  });
  const result = { folder: "/certs/example.com-2026-12-03", keyPath: "k", csrPath: "c", csrPem: "PEM", subject: "CN=example.com", names: ["example.com"], keyDescription: { algorithm: "RSA", bits: 3072, encrypted: false, publicKeyPem: "P", spkiSha256: "AA" } };
  it("sends the normalized request without a date and with null for blank organisation and passphrase", async () => {
    invokeMock.mockResolvedValue(result);
    expect(await createRequest(form())).toEqual({ kind: "ok", result });
    expect(invokeMock).toHaveBeenCalledWith("cert_request_create", { request: {
      baseDir: "/certs", kind: "multi", domain: "example.com", includeWww: true, extraNames: ["mail.example.com"],
      organization: null, key: { kind: "rsa", bits: 3072 }, passphrase: null, project: null,
    } });
    expect(Object.keys((invokeMock.mock.calls[0][1] as { request: object }).request)).not.toContain("date");
  });
  it("sends no extra names for other types, null bits for ECDSA and the passphrase when given", async () => {
    invokeMock.mockResolvedValue(result);
    const p384 = KEY_CHOICES.find(choice => choice.id === "p384")!;
    await createRequest(form({ kind: "wildcard", key: p384, passphrase: "secret", org: { organization: "Org", locality: "", state: "", country: "de" } }));
    expect(invokeMock).toHaveBeenCalledWith("cert_request_create", { request: expect.objectContaining({
      kind: "wildcard", extraNames: [], key: { kind: "p384", bits: null }, passphrase: "secret", organization: { organization: "Org", country: "DE" },
    }) });
  });
  it("maps invalid-input details to the matching field", async () => {
    invokeMock.mockRejectedValueOnce('CERT_INVALID_INPUT: {"detail":"domain"}')
      .mockRejectedValueOnce('CERT_INVALID_INPUT: {"detail":"punycode"}')
      .mockRejectedValueOnce('CERT_INVALID_INPUT: {"detail":"country"}')
      .mockRejectedValueOnce('CERT_INVALID_INPUT: {"detail":"base_dir"}')
      .mockRejectedValueOnce('CERT_INVALID_INPUT: {"detail":"key"}');
    expect(await createRequest(form())).toMatchObject({ kind: "field", target: "domain" });
    expect(await createRequest(form())).toMatchObject({ kind: "field", target: "domain", message: "Umlaut-Domains als xn--… eingeben." });
    expect(await createRequest(form())).toMatchObject({ kind: "field", target: "country" });
    expect(await createRequest(form())).toMatchObject({ kind: "field", target: "baseDir" });
    expect(await createRequest(form())).toMatchObject({ kind: "field", target: "key" });
  });
  it("points a sans error at the offending extra name", async () => {
    invokeMock.mockRejectedValueOnce('CERT_INVALID_INPUT: {"detail":"sans","args":{"index":"1"}}');
    expect(await createRequest(form({ extraNames: ["a.example.com", "b.example.com"] }))).toMatchObject({ kind: "field", target: "extra", index: 1, message: "Name b.example.com ist ungültig." });
    expect(requestFieldError('CERT_INVALID_INPUT: {"detail":"sans"}', ["a"])).toMatchObject({ target: "extra", index: undefined });
  });
  it("sends a wildcard domain without a typed *.", async () => {
    invokeMock.mockResolvedValue(result);
    await createRequest(form({ kind: "wildcard", domain: "*.Example.com" }));
    expect(invokeMock).toHaveBeenCalledWith("cert_request_create", { request: expect.objectContaining({ kind: "wildcard", domain: "example.com" }) });
  });
  it("maps organisation details and the passphrase to their fields", async () => {
    for (const detail of ["organization", "locality", "state", "passphrase"]) invokeMock.mockRejectedValueOnce(`CERT_INVALID_INPUT: {"detail":"${detail}"}`);
    expect(await createRequest(form())).toMatchObject({ kind: "field", target: "organization", message: "Wert ist ungültig: höchstens 64 Zeichen, keine Steuerzeichen." });
    expect(await createRequest(form())).toMatchObject({ kind: "field", target: "locality" });
    expect(await createRequest(form())).toMatchObject({ kind: "field", target: "state" });
    expect(await createRequest(form())).toMatchObject({ kind: "field", target: "passphrase", message: "Passphrase ist ungültig." });
  });
  it("keeps other failures as a general error", async () => {
    invokeMock.mockRejectedValueOnce('CERT_INVALID_INPUT: {"detail":"folder_exhausted"}').mockRejectedValueOnce("CERT_FAILED").mockRejectedValueOnce('CERT_INVALID_INPUT: {"detail":"future"}');
    expect(await createRequest(form())).toEqual({ kind: "error", message: "Für diese Domain und dieses Datum gibt es schon zu viele Ordner." });
    expect(await createRequest(form())).toMatchObject({ kind: "error" });
    expect(await createRequest(form())).toMatchObject({ kind: "error" });
  });
});

describe("certificate store commands", () => {
  it("passes the base folder", async () => {
    invokeMock.mockResolvedValue({ entries: [], truncated: false, projects: [] });
    await listStore("/certs");
    await watchStore("/certs");
    await unwatchStore();
    expect(invokeMock.mock.calls).toEqual([["cert_store_list", { baseDir: "/certs" }], ["cert_store_watch", { baseDir: "/certs" }], ["cert_store_unwatch"]]);
  });
  it("never lets unwatch overtake a slower watch", async () => {
    const order: string[] = [];
    let releaseWatch: () => void = () => undefined;
    invokeMock.mockImplementation(async (command: string) => {
      order.push(`start:${command}`);
      if (command === "cert_store_watch") await new Promise<void>(resolve => { releaseWatch = resolve; });
      order.push(`end:${command}`);
    });
    const watching = watchStore("/certs");
    const unwatching = unwatchStore();
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(order).toEqual(["start:cert_store_watch"]);
    releaseWatch();
    await Promise.all([watching, unwatching]);
    expect(order).toEqual(["start:cert_store_watch", "end:cert_store_watch", "start:cert_store_unwatch", "end:cert_store_unwatch"]);
  });
  it("still runs unwatch after a failed watch", async () => {
    invokeMock.mockRejectedValueOnce("CERT_FAILED").mockResolvedValueOnce(undefined);
    const watching = watchStore("/certs");
    const unwatching = unwatchStore();
    await expect(watching).rejects.toBe("CERT_FAILED");
    await unwatching;
    expect(invokeMock.mock.calls.map(call => call[0])).toEqual(["cert_store_watch", "cert_store_unwatch"]);
  });
});

describe("latest-answer guard", () => {
  it("accepts only the newest request and drops answers after invalidate", () => {
    const guard = createLatestGuard();
    const first = guard.next();
    const second = guard.next();
    expect(guard.isCurrent(first)).toBe(false);
    expect(guard.isCurrent(second)).toBe(true);
    guard.invalidate();
    expect(guard.isCurrent(second)).toBe(false);
  });
  it("ignores the list of an old folder that arrives after a folder change", async () => {
    // Mirrors CertificateOverview: load() takes a number, the folder change invalidates, only current answers are applied.
    const guard = createLatestGuard();
    let shown: string | null = null;
    let release: (value: string) => void = () => undefined;
    const load = async (answer: Promise<string>) => { const id = guard.next(); const value = await answer; if (guard.isCurrent(id)) shown = value; };
    const slow = load(new Promise<string>(resolve => { release = resolve; }));
    guard.invalidate();
    release("old folder");
    await slow;
    expect(shown).toBeNull();
    await load(Promise.resolve("new folder"));
    expect(shown).toBe("new folder");
  });
});

describe("finishAttempt", () => {
  it("clears secrets after success, failure and a thrown error", async () => {
    const clear = vi.fn();
    expect(await finishAttempt(async () => "ok", clear)).toBe("ok");
    await expect(finishAttempt(async () => { throw new Error("boom"); }, clear)).rejects.toThrow("boom");
    expect(clear).toHaveBeenCalledTimes(2);
  });
  it("clears only after the attempt finished", async () => {
    const events: string[] = [];
    await finishAttempt(async () => { events.push("run"); }, () => events.push("clear"));
    expect(events).toEqual(["run", "clear"]);
  });
  it("hands the passphrase to the backend before it is cleared", async () => {
    invokeMock.mockResolvedValue({});
    let passphrase = "secret";
    await finishAttempt(() => createRequest({ baseDir: "/c", kind: "single", domain: "example.com", includeWww: true, extraNames: [], org: { organization: "", locality: "", state: "", country: "" }, key: KEY_CHOICES[0], passphrase }), () => { passphrase = ""; });
    expect(passphrase).toBe("");
    expect(invokeMock).toHaveBeenCalledWith("cert_request_create", { request: expect.objectContaining({ passphrase: "secret" }) });
  });
});

const NOW = 1_800_000_000;
const DAY = 86400;
const entry = (patch: Partial<StoreEntry> & { notAfter?: number; matches?: boolean | null } = {}): StoreEntry => {
  const { notAfter, matches, ...rest } = patch;
  return {
    folderName: "example.com-2026-12-03", path: "/certs/example.com-2026-12-03", domain: "example.com", created: "2026-12-03", project: null,
    csr: { file: "example.com.csr", names: ["example.com"], keyDescription: "RSA 3072" }, key: { file: "example.com.key", encrypted: false },
    certificate: notAfter === undefined ? null : { file: "example.com.crt", subject: "CN=example.com", issuer: "CN=CA", notAfter, notBefore: notAfter - 365 * DAY, names: ["example.com"], selfSigned: "no", matchesRequest: matches ?? true },
    errors: [], ...rest,
  };
};

describe("entryState", () => {
  it("classifies each state", () => {
    expect(entryState(entry(), NOW)).toMatchObject({ kind: "pending", tone: "neutral" });
    expect(entryState(entry({ csr: null, key: null }), NOW).kind).toBe("empty");
    expect(entryState(entry({ notAfter: NOW + 90 * DAY }), NOW)).toEqual({ kind: "valid", tone: "ok", daysLeft: 90 });
    expect(entryState(entry({ notAfter: NOW + 10 * DAY }), NOW)).toMatchObject({ kind: "expiring", tone: "warn", daysLeft: 10 });
    expect(entryState(entry({ notAfter: NOW - 2 * DAY }), NOW)).toMatchObject({ kind: "expired", tone: "bad", daysLeft: -2 });
    expect(entryState(entry({ notAfter: NOW + 90 * DAY, matches: false }), NOW)).toMatchObject({ kind: "mismatch", tone: "bad" });
    expect(entryState(entry({ notAfter: NOW + 90 * DAY, csr: null, matches: null }), NOW)).toMatchObject({ kind: "certOnly", tone: "ok" });
  });
  it("marks a certificate whose validity has not started as not yet valid", () => {
    const future = entry({ notAfter: NOW + 400 * DAY });
    future.certificate!.notBefore = NOW + DAY;
    expect(entryState(future, NOW)).toMatchObject({ kind: "notYetValid", tone: "warn" });
    expect(entryState({ ...future, certificate: { ...future.certificate!, notBefore: NOW } }, NOW).kind).toBe("valid");
    expect(entryState({ ...future, certificate: { ...future.certificate!, matchesRequest: false } }, NOW).kind).toBe("mismatch");
  });
  it("reports a certificate that ends within the day with zero whole days left", () => {
    expect(entryState(entry({ notAfter: NOW + 3600 }), NOW)).toMatchObject({ kind: "expiring", daysLeft: 0 });
  });
  it("treats exactly 30 days as expiring and 31 as valid", () => {
    expect(entryState(entry({ notAfter: NOW + 30 * DAY }), NOW).kind).toBe("expiring");
    expect(entryState(entry({ notAfter: NOW + 31 * DAY }), NOW).kind).toBe("valid");
  });
  it("lets problems win over certificate-only", () => {
    expect(entryState(entry({ notAfter: NOW - DAY, csr: null }), NOW).kind).toBe("expired");
    expect(entryState(entry({ notAfter: NOW + 5 * DAY, csr: null }), NOW).kind).toBe("expiring");
  });
});

const attention = { key: "attention", direction: "asc" } as const;
describe("sortEntries", () => {
  it("orders problems first, then by expiry, then pending (newest first)", () => {
    const list = [
      entry({ folderName: "pending-old", domain: "p1", created: "2026-01-01" }),
      entry({ folderName: "valid-late", domain: "v2", notAfter: NOW + 200 * DAY }),
      entry({ folderName: "expiring", domain: "e", notAfter: NOW + 5 * DAY }),
      entry({ folderName: "pending-new", domain: "p2", created: "2026-12-01" }),
      entry({ folderName: "valid-soon", domain: "v1", notAfter: NOW + 60 * DAY }),
      entry({ folderName: "mismatch", domain: "m", notAfter: NOW + 100 * DAY, matches: false }),
      entry({ folderName: "expired", domain: "x", notAfter: NOW - 3 * DAY }),
    ];
    expect(sortEntries(list, attention, NOW).map(item => item.folderName)).toEqual(["expired", "mismatch", "expiring", "valid-soon", "valid-late", "pending-new", "pending-old"]);
    expect(sortEntries(list, { key: "attention", direction: "desc" }, NOW).map(item => item.folderName)).toEqual(["pending-old", "pending-new", "valid-late", "valid-soon", "expiring", "mismatch", "expired"]);
  });
  it("does not change the input", () => {
    const list = [entry({ folderName: "b", notAfter: NOW + 90 * DAY }), entry({ folderName: "a", notAfter: NOW + 1 * DAY })];
    sortEntries(list, attention, NOW);
    expect(list.map(item => item.folderName)).toEqual(["b", "a"]);
  });
  describe("by key", () => {
    const list = [
      entry({ folderName: "late", domain: "b.example", notAfter: NOW + 60 * DAY, created: "2026-03-01" }),
      entry({ folderName: "soon", domain: "a.example", notAfter: NOW + 10 * DAY, created: "2026-05-01" }),
      entry({ folderName: "pending", domain: "c.example", created: "2026-12-01" }),
      entry({ folderName: "undated", domain: "d.example", created: null }),
    ];
    list[0].certificate!.notBefore = NOW - 100 * DAY;
    list[1].certificate!.notBefore = NOW - 200 * DAY;
    const names = (key: "expiry" | "issued" | "requested" | "domain", direction: "asc" | "desc") => sortEntries(list, { key, direction }, NOW).map(item => item.folderName);
    it("sorts by expiry with entries without certificate always last", () => {
      expect(names("expiry", "asc")).toEqual(["soon", "late", "pending", "undated"]);
      expect(names("expiry", "desc")).toEqual(["late", "soon", "pending", "undated"]);
    });
    it("sorts by issue date with entries without certificate always last", () => {
      expect(names("issued", "asc")).toEqual(["soon", "late", "pending", "undated"]);
      expect(names("issued", "desc")).toEqual(["late", "soon", "pending", "undated"]);
    });
    it("sorts by request date with missing dates always last", () => {
      expect(names("requested", "asc")).toEqual(["late", "soon", "pending", "undated"]);
      expect(names("requested", "desc")).toEqual(["pending", "soon", "late", "undated"]);
    });
    it("sorts by domain", () => {
      expect(names("domain", "asc")).toEqual(["soon", "late", "pending", "undated"]);
      expect(names("domain", "desc")).toEqual(["undated", "pending", "late", "soon"]);
    });
    it("breaks ties by domain", () => {
      const tied = [entry({ folderName: "z", domain: "z.example", notAfter: NOW + DAY }), entry({ folderName: "y", domain: "y.example", notAfter: NOW + DAY })];
      expect(sortEntries(tied, { key: "expiry", direction: "desc" }, NOW).map(item => item.folderName)).toEqual(["y", "z"]);
    });
  });
});

describe("filterEntries", () => {
  const list = [
    entry({ folderName: "ok-2026", domain: "shop.example.com", notAfter: NOW + 90 * DAY, project: "Kunde A" }),
    entry({ folderName: "old-2025", domain: "blog.example.org", notAfter: NOW - 2 * DAY }),
    entry({ folderName: "soon-2026", domain: "mail.example.net", notAfter: NOW + 5 * DAY }),
    entry({ folderName: "bad-2026", domain: "vpn.example.net", notAfter: NOW + 90 * DAY, matches: false }),
    entry({ folderName: "fresh-2026", domain: "new.example.net" }),
  ];
  const folders = (query: string, onlyProblems = false) => filterEntries(list, { query, onlyProblems }, NOW).map(item => item.folderName);
  it("keeps everything without a query", () => {
    expect(folders("")).toHaveLength(5);
    expect(folders("   ")).toHaveLength(5);
  });
  it("matches domain, certificate names, folder name and project case-insensitively", () => {
    expect(folders("SHOP")).toEqual(["ok-2026"]);
    expect(folders(".ORG")).toEqual(["old-2025"]);
    expect(folders("old-2025")).toEqual(["old-2025"]);
    expect(folders("kunde a")).toEqual(["ok-2026"]);
    expect(folders("nothing")).toEqual([]);
    const named = entry({ folderName: "n", domain: "x.example", csr: { file: "a", names: ["extra.example"], keyDescription: "" } });
    expect(filterEntries([named], { query: "EXTRA", onlyProblems: false }, NOW)).toHaveLength(1);
  });
  it("keeps only expired, expiring, mismatching and not yet valid entries with onlyProblems", () => {
    expect(folders("", true)).toEqual(["old-2025", "soon-2026", "bad-2026"]);
    const future = entry({ folderName: "future", notAfter: NOW + 400 * DAY });
    future.certificate!.notBefore = NOW + DAY;
    expect(filterEntries([future], { query: "", onlyProblems: true }, NOW)).toHaveLength(1);
    expect(folders("example.net", true)).toEqual(["soon-2026", "bad-2026"]);
  });
});

describe("groupEntries", () => {
  const ts = (year: number, month: number, day: number) => Date.UTC(year, month - 1, day, 12) / 1000;
  const NOW2 = ts(2026, 12, 3);
  const keys = (groups: { key: string }[]) => groups.map(group => group.key);
  it("returns one unlabelled group without grouping, and nothing for no entries", () => {
    const list = [entry({ folderName: "a" }), entry({ folderName: "b" })];
    expect(groupEntries(list, "none", NOW2, "de-DE")).toEqual([{ key: "all", label: "", entries: list }]);
    expect(groupEntries([], "none", NOW2, "de-DE")).toEqual([]);
    expect(groupEntries([], "state", NOW2, "de-DE")).toEqual([]);
  });
  it("groups by project: named projects alphabetically, then no project; known empty projects appear", () => {
    const list = [
      entry({ folderName: "1", project: "Zeta" }), entry({ folderName: "2", project: "alpha" }), entry({ folderName: "3" }), entry({ folderName: "4", project: "Zeta" }),
    ];
    const groups = groupEntries(list, "project", NOW2, "de-DE", ["Empty"]);
    expect(groups.map(group => group.label)).toEqual(["alpha", "Empty", "Zeta", "Ohne Projekt"]);
    expect(groups.map(group => group.entries.map(item => item.folderName))).toEqual([["2"], [], ["1", "4"], ["3"]]);
  });
  it("groups by expiry month: expired first, months ascending with locale labels, then without certificate", () => {
    const list = [
      entry({ folderName: "mar", notAfter: ts(2027, 3, 15) }), entry({ folderName: "pending" }), entry({ folderName: "jan1", notAfter: ts(2027, 1, 15) }),
      entry({ folderName: "gone", notAfter: ts(2026, 11, 15) }), entry({ folderName: "jan2", notAfter: ts(2027, 1, 20) }), entry({ folderName: "dec", notAfter: ts(2026, 12, 20) }),
    ];
    const groups = groupEntries(list, "expiryMonth", NOW2, "de-DE");
    expect(groups.map(group => group.label)).toEqual(["Abgelaufen", "Dezember 2026", "Januar 2027", "März 2027", "Ohne Zertifikat"]);
    expect(groups[2].entries.map(item => item.folderName)).toEqual(["jan1", "jan2"]);
    expect(groupEntries(list, "expiryMonth", NOW2, "en-US")[2].label).toBe("January 2027");
  });
  it("groups by state in order of severity", () => {
    const list = [
      entry({ folderName: "pending" }), entry({ folderName: "valid", notAfter: NOW2 + 90 * DAY }), entry({ folderName: "soon", notAfter: NOW2 + 5 * DAY }),
      entry({ folderName: "expired", notAfter: NOW2 - DAY }), entry({ folderName: "bad", notAfter: NOW2 + 90 * DAY, matches: false }),
    ];
    const groups = groupEntries(list, "state", NOW2, "de-DE");
    expect(keys(groups)).toEqual(["state:expired", "state:mismatch", "state:expiring", "state:valid", "state:pending"]);
    expect(groups.map(group => group.label)).toEqual(["Abgelaufen", "Passt nicht zum Schlüssel", "Läuft bald ab", "Gültig", "Antrag offen"]);
  });
});

describe("summarize and summaryText", () => {
  it("counts states; valid includes certificate-only, not yet valid and empty folders are not counted", () => {
    const future = entry({ folderName: "f", notAfter: NOW + 400 * DAY });
    future.certificate!.notBefore = NOW + DAY;
    const list = [
      entry({ notAfter: NOW - DAY }), entry({ notAfter: NOW + 5 * DAY }), entry({ notAfter: NOW + 90 * DAY }), entry({ notAfter: NOW + 90 * DAY, csr: null, matches: null }),
      entry({}), entry({ notAfter: NOW + 90 * DAY, matches: false }), entry({ csr: null, key: null }), future,
    ];
    expect(summarize(list, NOW)).toEqual({ expired: 1, expiring: 1, valid: 2, pending: 1, mismatch: 1 });
    expect(summarize([], NOW)).toEqual({ expired: 0, expiring: 0, valid: 0, pending: 0, mismatch: 0 });
  });
  it("joins only the non-zero parts", () => {
    expect(summaryText({ expired: 2, expiring: 3, valid: 12, pending: 1, mismatch: 0 })).toBe("2 abgelaufen · 3 laufen in 30 Tagen ab · 12 gültig · 1 Antrag offen");
    expect(summaryText({ expired: 0, expiring: 1, valid: 0, pending: 2, mismatch: 1 })).toBe("1 passt nicht zum Schlüssel · 1 läuft in 30 Tagen ab · 2 Anträge offen");
    expect(summaryText({ expired: 0, expiring: 0, valid: 0, pending: 0, mismatch: 0 })).toBe("");
  });
});

describe("expiryListText", () => {
  it("writes a tab-separated header and one line per entry", () => {
    const list = [entry({ domain: "a.example", project: "Kunde A", notAfter: NOW + 90 * DAY }), entry({ domain: "b\t.example\n", notAfter: NOW - DAY }), entry({ domain: "c.example" })];
    const lines = expiryListText(list, NOW, "de-DE").split("\n");
    expect(lines).toEqual([
      "Domain\tProjekt\tGültig bis\tZustand",
      `a.example\tKunde A\t${new Date((NOW + 90 * DAY) * 1000).toLocaleDateString("de-DE")}\tGültig`,
      `b .example \t\t${new Date((NOW - DAY) * 1000).toLocaleDateString("de-DE")}\tAbgelaufen`,
      "c.example\t\t\tAntrag offen",
    ]);
    expect(expiryListText([], NOW, "de-DE")).toBe("Domain\tProjekt\tGültig bis\tZustand");
  });
});

describe("expiry month ordering and spreadsheet safety", () => {
  it("sorts a year beyond 9999 after 9999", () => {
    const far = new Date(2026, 0, 15).getTime() / 1000;
    const huge = new Date(2026, 0, 15); huge.setFullYear(10000);
    const late = new Date(2026, 0, 15); late.setFullYear(9999, 11, 15);
    const list = [entry({ folderName: "huge", notAfter: huge.getTime() / 1000 }), entry({ folderName: "late", notAfter: late.getTime() / 1000 }), entry({ folderName: "near", notAfter: far + 400 * DAY })];
    const groups = groupEntries(list, "expiryMonth", far, "en-US");
    expect(groups.map(group => group.entries[0].folderName)).toEqual(["near", "late", "huge"]);
  });
  it("prefixes cells that start with a formula character", () => {
    const list = [entry({ domain: "=cmd|x", project: "+1" }), entry({ domain: "@a", project: "-b" }), entry({ domain: "\tx", project: "ok" })];
    const lines = expiryListText(list, NOW, "de-DE").split("\n").slice(1);
    expect(lines[0].startsWith("'=cmd|x\t'+1\t")).toBe(true);
    expect(lines[1].startsWith("'@a\t'-b\t")).toBe(true);
    expect(lines[2].startsWith("' x\tok\t")).toBe(true);
  });
});

describe("path separator and project list", () => {
  it("uses a backslash only for drive-letter and UNC bases", () => {
    expect(pathSeparator("C:\\certs")).toBe("\\");
    expect(pathSeparator("\\\\server\\share")).toBe("\\");
    expect(pathSeparator("/home/me/certs")).toBe("/");
  });
  it("asks the backend for project names only", async () => {
    invokeMock.mockResolvedValue(["A", "B"]);
    expect(await listProjects("/certs")).toEqual(["A", "B"]);
    expect(invokeMock).toHaveBeenCalledWith("cert_store_projects", { baseDir: "/certs" });
  });
  it("maps the new backend details", () => {
    expect(projectErrorText('CERT_INVALID_INPUT: {"detail":"project_missing"}', "move")).toBe("Projekt nicht gefunden.");
    expect(projectErrorText('CERT_FAILED: {"detail":"noreplace_unsupported"}', "move")).toBe("Verschieben ohne Überschreiben wird von diesem System nicht unterstützt.");
    expect(projectErrorText('CERT_INVALID_INPUT: {"detail":"folder"}', "move")).toBe("Nur Antragsordner mit Antragsdateien lassen sich hierhin verschieben.");
    expect(requestFieldError('CERT_INVALID_INPUT: {"detail":"project_missing"}')).toMatchObject({ target: "project", message: "Projekt nicht gefunden." });
  });
});

describe("buildOverview", () => {
  const list = [
    entry({ folderName: "a", domain: "a.example", project: "P1", notAfter: NOW + 90 * DAY }), entry({ folderName: "b", domain: "b.example", project: "P1", notAfter: NOW - DAY }), entry({ folderName: "c", domain: "c.example" }),
  ];
  it("filters, sorts and groups, with visible following the group order", () => {
    const model = buildOverview(list, { ...defaultOverviewView, group: "project" }, "", NOW, ["P1", "Leer"], "de-DE");
    expect(model.groups.map(group => group.label)).toEqual(["Leer", "P1", "Ohne Projekt"]);
    expect(model.visible.map(item => item.folderName)).toEqual(["b", "a", "c"]);
  });
  it("hides empty projects while filtering", () => {
    const model = buildOverview(list, { ...defaultOverviewView, group: "project", onlyProblems: true }, "", NOW, ["Leer"], "de-DE");
    expect(model.groups.map(group => group.label)).toEqual(["P1"]);
    expect(buildOverview(list, defaultOverviewView, "zzz", NOW, [], "de-DE")).toEqual({ groups: [], visible: [] });
  });
});

describe("validateProjectName", () => {
  it("accepts ordinary names, also with blanks, umlauts and a leading dot", () => {
    for (const name of ["Kunde A", "Projekt Ä", "2026", ".hidden", "a.b", "COM0", "CONSOLE", "a".repeat(64), "  Kunde  "]) expect(validateProjectName(name)).toBeNull();
  });
  it("requires a name", () => {
    expect(validateProjectName("")).toBe("required");
    expect(validateProjectName("   ")).toBe("required");
  });
  it("limits the length to 64 characters", () => {
    expect(validateProjectName("a".repeat(65))).toBe("length");
  });
  it("refuses path characters and control characters", () => {
    for (const character of ["/", "\\", ":", "*", "?", "\"", "<", ">", "|"]) expect(validateProjectName(`a${character}b`)).toBe("chars");
    expect(validateProjectName("a\u0001b")).toBe("chars");
    expect(validateProjectName("a\nb")).toBe("chars");
  });
  it("refuses a trailing dot", () => {
    expect(validateProjectName("name.")).toBe("dot");
    expect(validateProjectName("..")).toBe("dot");
  });
  it("refuses reserved device names in any case and with an extension", () => {
    for (const name of ["CON", "nul", "Prn", "AUX", "COM1", "com9", "LPT1", "lpt9", "con.txt", "NUL.tar.gz"]) expect(validateProjectName(name)).toBe("reserved");
  });
});

describe("project commands", () => {
  it("creates a project with the trimmed name and moves with the absolute folder", async () => {
    invokeMock.mockResolvedValueOnce("/certs/Kunde A").mockResolvedValueOnce("/certs/Kunde A/x").mockResolvedValueOnce("/certs/x");
    expect(await createProject("/certs", " Kunde A ")).toBe("/certs/Kunde A");
    expect(await moveToProject("/certs", "/certs/x", "Kunde A")).toBe("/certs/Kunde A/x");
    expect(await moveToProject("/certs", "/certs/Kunde A/x", null)).toBe("/certs/x");
    expect(invokeMock.mock.calls).toEqual([
      ["cert_store_create_project", { baseDir: "/certs", name: "Kunde A" }],
      ["cert_store_move", { baseDir: "/certs", folder: "/certs/x", project: "Kunde A" }],
      ["cert_store_move", { baseDir: "/certs", folder: "/certs/Kunde A/x", project: null }],
    ]);
  });
  it("sends the project with a request", async () => {
    invokeMock.mockResolvedValue({});
    await createRequest({ baseDir: "/c", kind: "single", domain: "example.com", includeWww: true, extraNames: [], org: { organization: "", locality: "", state: "", country: "" }, key: KEY_CHOICES[0], passphrase: "", project: " Kunde A " });
    expect(invokeMock).toHaveBeenCalledWith("cert_request_create", { request: expect.objectContaining({ project: "Kunde A" }) });
  });
  it("maps backend errors to readable texts", () => {
    expect(projectErrorText('EXISTS: {"args":{"name":"Kunde A"}}', "create")).toBe("Dieses Projekt gibt es schon.");
    expect(projectErrorText('EXISTS: {"args":{"name":"x"}}', "move")).toBe("Am Ziel gibt es bereits einen Ordner mit diesem Namen.");
    expect(projectErrorText('CERT_INVALID_INPUT: {"detail":"same_place"}', "move")).toBe("Der Ordner liegt schon dort.");
    expect(projectErrorText('CERT_INVALID_INPUT: {"detail":"project"}', "create")).toBe("Der Projektname ist ungültig.");
  });
  it("maps a project detail of a request to the project field", () => {
    expect(requestFieldError('CERT_INVALID_INPUT: {"detail":"project"}')).toMatchObject({ target: "project" });
  });
});

describe("organisation profile helpers", () => {
  const profile = (name: string, patch: Partial<CertOrgProfile> = {}): CertOrgProfile => ({ name, organization: "", locality: "", state: "", country: "", ...patch });
  it("sorts alphabetically without regard to case", () => {
    expect(sortProfiles([profile("beta"), profile("Alpha"), profile("Ärger"), profile("alpha2")]).map(item => item.name)).toEqual(["Alpha", "alpha2", "Ärger", "beta"]);
  });
  it("keeps at most one default", () => {
    const list = [profile("a", { isDefault: true }), profile("b"), profile("c", { isDefault: true })];
    expect(defaultProfile(list)?.name).toBe("a");
    const next = setDefaultProfile(list, "b");
    expect(next.filter(item => item.isDefault).map(item => item.name)).toEqual(["b"]);
    expect(setDefaultProfile(list, null).some(item => "isDefault" in item)).toBe(false);
    expect(list[0].isDefault).toBe(true);
  });
  it("finds the profile linked to a project by exact name, alphabetically among several", () => {
    const list = [profile("z", { project: "Kunde A" }), profile("b", { project: "kunde a" }), profile("c", { project: "Other" }), profile("a", { project: "Kunde A" })];
    expect(profileForProject(list, "Kunde A")?.name).toBe("a");
    expect(profileForProject(list, "kunde a")?.name).toBe("b");
    expect(profileForProject(list, "KUNDE A")).toBeUndefined();
    expect(profileForProject(list, "Unknown")).toBeUndefined();
    expect(profileForProject(list, "")).toBeUndefined();
  });
  it("checks names for presence and case-insensitive uniqueness", () => {
    const list = [profile("Firma"), profile("Privat")];
    expect(profileNameProblem("  ", list)).toBe("required");
    expect(profileNameProblem("firma", list)).toBe("duplicate");
    expect(profileNameProblem("firma", list, "Firma")).toBeNull();
    expect(profileNameProblem("FIRMA", list, "Privat")).toBe("duplicate");
    expect(profileNameProblem("Neu", list, "Privat")).toBeNull();
  });
});

describe("profile matching", () => {
  const org = (patch: Partial<SubjectOrg> = {}): SubjectOrg => ({ organization: "Muster GmbH", locality: "Berlin", state: "Berlin", country: "DE", ...patch });
  const profile = (name: string, patch: Partial<CertOrgProfile> = {}): CertOrgProfile => ({ name, ...org(), ...patch });
  const empty = { organization: "", locality: "", state: "", country: "" };

  it("knows when a subject has organisation data", () => {
    expect(hasOrgData(org())).toBe(true);
    expect(hasOrgData({ ...empty, country: "DE" })).toBe(true);
    expect(hasOrgData(empty)).toBe(false);
    expect(hasOrgData({ organization: "  ", locality: " ", state: "\t", country: " " })).toBe(false);
    expect(hasOrgData(undefined)).toBe(false);
    expect(hasOrgData(null)).toBe(false);
  });
  it("ignores case and surrounding or repeated whitespace", () => {
    expect(orgMatches({ organization: "  MUSTER   gmbh ", locality: "berlin", state: "BERLIN ", country: " de " }, profile("p"))).toBe(true);
    expect(orgMatches(org({ organization: "Muster\tGmbH" }), profile("p"))).toBe(true);
  });
  it("compares Unicode in normalised form", () => {
    expect(orgMatches(org({ organization: "Müller AG" }), profile("p", { organization: "Müller AG" }))).toBe(true);
    expect(orgMatches(org({ organization: "Müller AG" }), profile("p", { organization: "Müller AG" }))).toBe(true);
  });
  it("needs all four values to be equal", () => {
    for (const other of [org({ organization: "Other" }), org({ locality: "Other" }), org({ state: "Other" }), org({ country: "AT" })]) expect(orgMatches(other, profile("p"))).toBe(false);
    expect(orgMatches(org({ organization: "Muster" }), profile("p"))).toBe(false);
  });
  it("lets an empty profile value match only an empty or missing subject value", () => {
    const noState = profile("p", { state: "" });
    expect(orgMatches(org({ state: "" }), noState)).toBe(true);
    expect(orgMatches({ organization: "Muster GmbH", locality: "Berlin", country: "DE" }, noState)).toBe(true);
    expect(orgMatches(org(), noState)).toBe(false);
    expect(orgMatches(org({ state: "" }), profile("p"))).toBe(false);
  });
  it("never matches a subject without any data, not even an empty profile", () => {
    expect(orgMatches(empty, profile("p", empty))).toBe(false);
    expect(orgMatches(undefined, profile("p", empty))).toBe(false);
    expect(matchingProfiles(empty, [profile("p", empty)])).toEqual([]);
  });
  it("treats commas and other punctuation inside a value as part of the value", () => {
    const value = "Muster, Meier & Söhne (Berlin), GmbH";
    expect(orgMatches(org({ organization: value }), profile("p", { organization: value }))).toBe(true);
    expect(orgMatches(org({ organization: value }), profile("p", { organization: "Muster" }))).toBe(false);
  });

  describe("order of several matches", () => {
    const list = [profile("b"), profile("A"), profile("Default", { isDefault: true }), profile("Linked", { project: "Kunde A" }), profile("Other project", { project: "Kunde B" }), profile("Different", { organization: "Else" })];
    it("puts the profile of the project first, then the default, then by name", () => {
      expect(matchingProfiles(org(), list, "Kunde A").map(item => item.name)).toEqual(["Linked", "Default", "A", "b", "Other project"]);
    });
    it("ignores the project link without a project or with another one", () => {
      expect(matchingProfiles(org(), list).map(item => item.name)).toEqual(["Default", "A", "b", "Linked", "Other project"]);
      expect(matchingProfiles(org(), list, null).map(item => item.name)[0]).toBe("Default");
      expect(matchingProfiles(org(), list, "Kunde C").map(item => item.name)[0]).toBe("Default");
    });
    it("uses the name only among equal ranks and leaves the input untouched", () => {
      const plain = [profile("b"), profile("A")];
      expect(matchingProfiles(org(), plain).map(item => item.name)).toEqual(["A", "b"]);
      expect(plain.map(item => item.name)).toEqual(["b", "A"]);
    });
  });

  describe("resolveEntryProfile", () => {
    const list = [profile("Zeta"), profile("Alpha"), profile("Else", { organization: "Else" })];
    it("shows the first match and counts the others", () => {
      expect(resolveEntryProfile(org(), list, null, undefined)).toEqual({ kind: "auto", profile: list[1], more: 1 });
      expect(resolveEntryProfile(org(), [list[2], list[1]], null, undefined)).toEqual({ kind: "auto", profile: list[1], more: 0 });
    });
    it("prefers the stored choice", () => {
      expect(resolveEntryProfile(org(), list, null, "Zeta")).toEqual({ kind: "manual", profile: list[0] });
      expect(resolveEntryProfile(org({ organization: "Nobody" }), list, null, "Else")).toEqual({ kind: "manual", profile: list[2] });
      expect(resolveEntryProfile(undefined, list, null, "Zeta")).toEqual({ kind: "manual", profile: list[0] });
    });
    it("reports an explicit no-profile choice, with or without data", () => {
      expect(resolveEntryProfile(org(), list, null, "")).toEqual({ kind: "manualNone" });
      expect(resolveEntryProfile(undefined, list, null, "")).toEqual({ kind: "manualNone" });
    });
    it("ignores a stored name that no longer exists", () => {
      expect(resolveEntryProfile(org(), list, null, "Deleted")).toEqual({ kind: "auto", profile: list[1], more: 1 });
      expect(resolveEntryProfile(org({ organization: "Nobody" }), list, null, "Deleted")).toEqual({ kind: "unmatched", canSave: true });
      expect(resolveEntryProfile(empty, list, null, "Deleted")).toEqual({ kind: "noData" });
    });
    it("offers saving when nothing matches and reports missing data", () => {
      expect(resolveEntryProfile(org({ organization: "Nobody" }), list, null, undefined)).toEqual({ kind: "unmatched", canSave: true });
      expect(resolveEntryProfile(org(), [], null, undefined)).toEqual({ kind: "unmatched", canSave: true });
      expect(resolveEntryProfile(empty, list, null, undefined)).toEqual({ kind: "noData" });
      expect(resolveEntryProfile(undefined, list, "Kunde A", undefined)).toEqual({ kind: "noData" });
    });
    it("lets the project of the entry decide between matches", () => {
      const linked = [profile("Alpha"), profile("Zeta", { project: "Kunde A" })];
      expect(resolveEntryProfile(org(), linked, "Kunde A", undefined)).toMatchObject({ kind: "auto", profile: { name: "Zeta" }, more: 1 });
      expect(resolveEntryProfile(org(), linked, null, undefined)).toMatchObject({ kind: "auto", profile: { name: "Alpha" } });
    });
  });

  describe("entry data", () => {
    const csr = (subjectOrg?: SubjectOrg) => ({ file: "a.csr", names: [], keyDescription: "RSA 3072", ...(subjectOrg ? { subjectOrg } : {}) });
    const certificate = (subjectOrg?: SubjectOrg) => ({ file: "a.crt", subject: "CN=a", issuer: "CN=CA", notAfter: 2, notBefore: 1, names: [], selfSigned: "no" as const, matchesRequest: true, ...(subjectOrg ? { subjectOrg } : {}) });
    it("takes the CSR data if it has any, else the certificate's", () => {
      expect(entrySubjectOrg({ csr: csr(org()), certificate: certificate(org({ organization: "Issued" })) })).toEqual(org());
      expect(entrySubjectOrg({ csr: csr(empty), certificate: certificate(org({ organization: "Issued" })) })?.organization).toBe("Issued");
      expect(entrySubjectOrg({ csr: csr(), certificate: certificate(org({ organization: "Issued" })) })?.organization).toBe("Issued");
      expect(entrySubjectOrg({ csr: null, certificate: certificate(org({ organization: "Issued" })) })?.organization).toBe("Issued");
      expect(entrySubjectOrg({ csr: csr(org()), certificate: null })).toEqual(org());
    });
    it("has no data without CSR and certificate or when neither carries any", () => {
      expect(entrySubjectOrg({ csr: null, certificate: null })).toBeUndefined();
      expect(hasOrgData(entrySubjectOrg({ csr: csr(), certificate: certificate() }))).toBe(false);
    });
    it("builds the assignment key from project and folder", () => {
      expect(entryAssignmentKey({ project: null, folderName: "example.com-2026-12-03" })).toBe("example.com-2026-12-03");
      expect(entryAssignmentKey({ project: "Kunde A", folderName: "example.com-2026-12-03" })).toBe("Kunde A/example.com-2026-12-03");
      expect(assignmentKey(null, "x")).toBe("x");
      expect(assignmentKey("P", "x")).toBe("P/x");
    });
  });

  describe("assignment helpers", () => {
    const stored = { "Kunde A/x": "Firma", y: "", z: "Firma" };
    it("sets, clears and keeps the empty value", () => {
      expect(setProfileAssignment(stored, "n", "Other")).toEqual({ ...stored, n: "Other" });
      expect(setProfileAssignment(stored, "y", "Firma")).toEqual({ ...stored, y: "Firma" });
      expect(setProfileAssignment({}, "n", "")).toEqual({ n: "" });
      expect(setProfileAssignment(stored, "z", undefined)).toEqual({ "Kunde A/x": "Firma", y: "" });
      expect(stored).toEqual({ "Kunde A/x": "Firma", y: "", z: "Firma" });
    });
    it("reads only own keys", () => {
      expect(profileAssignment(stored, "y")).toBe("");
      expect(profileAssignment(stored, "missing")).toBeUndefined();
      expect(profileAssignment(stored, "constructor")).toBeUndefined();
      expect(profileAssignment(stored, "toString")).toBeUndefined();
    });
    it("renames a profile in all assignments", () => {
      expect(renameAssignedProfile(stored, "Firma", "Muster")).toEqual({ "Kunde A/x": "Muster", y: "", z: "Muster" });
      expect(renameAssignedProfile(stored, "Same", "Same")).toBe(stored);
      expect(renameAssignedProfile(stored, "Unknown", "Muster")).toEqual(stored);
    });
    it("drops the assignments of a deleted profile but keeps explicit no-profile choices", () => {
      expect(dropProfileAssignments(stored, "Firma")).toEqual({ y: "" });
      expect(dropProfileAssignments(stored, "Unknown")).toEqual(stored);
    });
    it("drops the choices of archived entries and leaves the input alone", () => {
      expect(dropAssignmentKeys(stored, ["Kunde A/x", "unknown"])).toEqual({ y: "", z: "Firma" });
      expect(dropAssignmentKeys(stored, [])).toEqual(stored);
      expect(stored).toEqual({ "Kunde A/x": "Firma", y: "", z: "Firma" });
    });
    it("moves a choice to the key of the new project", () => {
      expect(moveAssignmentKey(stored, "Kunde A/x", "Kunde B/x")).toEqual({ y: "", z: "Firma", "Kunde B/x": "Firma" });
      expect(moveAssignmentKey(stored, "y", "Kunde A/y")).toEqual({ "Kunde A/x": "Firma", z: "Firma", "Kunde A/y": "" });
      expect(moveAssignmentKey(stored, "missing", "other")).toEqual(stored);
      expect(moveAssignmentKey(stored, "y", "y")).toBe(stored);
    });
    it("drops a stale choice under the new key, also when the old key has none", () => {
      expect(moveAssignmentKey(stored, "missing", "z")).toEqual({ "Kunde A/x": "Firma", y: "" });
      expect(moveAssignmentKey(stored, "y", "z")).toEqual({ "Kunde A/x": "Firma", z: "" });
      expect(stored).toEqual({ "Kunde A/x": "Firma", y: "", z: "Firma" });
    });
    it("puts a set key at the end so the newest choices stay when the limit cuts", () => {
      const ordered = { a: "1", b: "2", c: "3" };
      expect(Object.keys(setProfileAssignment(ordered, "a", "9"))).toEqual(["b", "c", "a"]);
      expect(Object.keys(setProfileAssignment(ordered, "d", "9"))).toEqual(["a", "b", "c", "d"]);
    });
    describe("keys that are names of Object members", () => {
      const own = (key: string, value: string) => Object.fromEntries([[key, value]]) as Record<string, string>;
      it("sets and clears __proto__ and constructor as plain keys", () => {
        for (const key of ["__proto__", "constructor", "toString"]) {
          const set = setProfileAssignment({ other: "X" }, key, "Firma");
          expect(Object.getPrototypeOf(set)).toBe(Object.prototype);
          expect(Object.keys(set).sort()).toEqual([key, "other"].sort());
          expect(profileAssignment(set, key)).toBe("Firma");
          const cleared = setProfileAssignment(set, key, undefined);
          expect(Object.keys(cleared)).toEqual(["other"]);
          expect(profileAssignment(cleared, key)).toBeUndefined();
        }
      });
      it("moves from and to such keys", () => {
        const toProto = moveAssignmentKey({ a: "Firma", b: "X" }, "a", "__proto__");
        expect(Object.getPrototypeOf(toProto)).toBe(Object.prototype);
        expect(Object.keys(toProto).sort()).toEqual(["__proto__", "b"]);
        expect(profileAssignment(toProto, "__proto__")).toBe("Firma");
        const fromProto = moveAssignmentKey({ ...own("__proto__", "Firma"), b: "X" }, "__proto__", "a");
        expect(Object.keys(fromProto).sort()).toEqual(["a", "b"]);
        expect(fromProto.a).toBe("Firma");
        // A prototype member is not a stored choice.
        expect(Object.keys(moveAssignmentKey({ b: "X" }, "constructor", "a"))).toEqual(["b"]);
        expect(Object.keys(moveAssignmentKey({ b: "X" }, "toString", "b"))).toEqual([]);
      });
      it("drops such keys without touching the prototype", () => {
        const dropped = dropAssignmentKeys({ ...own("__proto__", "Firma"), constructor: "Firma", b: "X" }, ["__proto__", "constructor"]);
        expect(Object.keys(dropped)).toEqual(["b"]);
        expect(Object.getPrototypeOf(dropped)).toBe(Object.prototype);
        expect(Object.keys(dropAssignmentKeys({ b: "X" }, ["__proto__", "constructor"]))).toEqual(["b"]);
      });
    });
  });

  describe("location after a move", () => {
    it("reads the project from the returned path", () => {
      expect(movedLocation("/certs", "/certs/Kunde B/x-2026-12-03", "Kunde B", "x-2026-12-03")).toEqual({ project: "Kunde B", folderName: "x-2026-12-03" });
      expect(movedLocation("C:\\certs", "C:\\certs\\Kunde B\\x-2026-12-03", "Kunde B", "x-2026-12-03")).toEqual({ project: "Kunde B", folderName: "x-2026-12-03" });
    });
    it("takes the folder name the backend reports", () => {
      expect(movedLocation("/certs", "/certs/Kunde B/x-2026-12-03-2/", "Kunde B", "x-2026-12-03").folderName).toBe("x-2026-12-03-2");
    });
    it("has no project after a move into the main folder", () => {
      expect(movedLocation("/certs", "/certs/x-2026-12-03", null, "x-2026-12-03")).toEqual({ project: null, folderName: "x-2026-12-03" });
    });
    it("falls back to the requested place without a usable path", () => {
      expect(movedLocation("/certs", undefined, "Kunde B", "x")).toEqual({ project: "Kunde B", folderName: "x" });
      expect(movedLocation("/certs", "", null, "x")).toEqual({ project: null, folderName: "x" });
      expect(movedLocation("/certs", "x", "Kunde B", "x")).toEqual({ project: "Kunde B", folderName: "x" });
    });
  });

  describe("taking data over as a profile", () => {
    it("lists the non-empty values in order", () => {
      expect(orgSummary(org())).toBe("Muster GmbH · Berlin · Berlin · DE");
      expect(orgSummary({ organization: " Muster ", locality: "", state: "", country: "DE" })).toBe("Muster · DE");
      expect(orgSummary(empty)).toBe("");
      expect(orgSummary(undefined)).toBe("");
    });
    it("builds a trimmed profile with an upper-case country", () => {
      expect(buildProfileFromSubject(" Muster ", org({ organization: " Muster GmbH ", country: "de" }), [], 50)).toEqual({ ok: true, profile: { name: "Muster", ...org({ organization: "Muster GmbH" }) } });
      const long = buildProfileFromSubject("x".repeat(80), org(), [], 50);
      expect(long.ok && long.profile.name).toHaveLength(64);
    });
    it("tells why data cannot become a profile, and does not offer saving then", () => {
      expect(orgSaveProblem(org())).toBeNull();
      expect(orgSaveProblem(org({ country: "" }))).toBeNull();
      expect(orgSaveProblem(org({ country: "DEU" }))).toBe("country");
      expect(orgSaveProblem(org({ state: "x".repeat(65) }))).toBe("length");
      expect(orgSaveProblem(org({ country: "DEU", state: "x".repeat(65) }))).toBe("country");
      expect(resolveEntryProfile(org({ organization: "Nobody" }), [], null, undefined)).toEqual({ kind: "unmatched", canSave: true });
      expect(resolveEntryProfile(org({ country: "DEU" }), [], null, undefined)).toEqual({ kind: "unmatched", canSave: false });
      expect(resolveEntryProfile(org({ locality: "x".repeat(65) }), [], null, undefined)).toEqual({ kind: "unmatched", canSave: false });
    });
    it("refuses organisation, locality or state longer than 64 characters after trimming", () => {
      const long = "x".repeat(65);
      for (const patch of [{ organization: long }, { locality: long }, { state: long }, { organization: ` ${long} ` }]) {
        expect(buildProfileFromSubject("New", org(patch), [], 50)).toEqual({ ok: false, problem: "length" });
      }
      expect(buildProfileFromSubject("New", org({ organization: ` ${"x".repeat(64)} ` }), [], 50)).toMatchObject({ ok: true });
      expect(buildProfileFromSubject("New", org({ state: "x".repeat(64) }), [], 50)).toMatchObject({ ok: true });
    });
    it("reports a missing or duplicate name, a bad country and the profile limit", () => {
      expect(buildProfileFromSubject("  ", org(), [], 50)).toEqual({ ok: false, problem: "required" });
      expect(buildProfileFromSubject("muster", org(), [profile("Muster")], 50)).toEqual({ ok: false, problem: "duplicate" });
      expect(buildProfileFromSubject("New", org({ country: "DEU" }), [], 50)).toEqual({ ok: false, problem: "country" });
      expect(buildProfileFromSubject("New", org(), [profile("A"), profile("B")], 2)).toEqual({ ok: false, problem: "limit" });
      expect(buildProfileFromSubject("New", org({ country: "" }), [], 50)).toMatchObject({ ok: true });
    });
  });
});

describe("entryViewSource", () => {
  it("opens the certificate, else the request, with the path separator of the entry", () => {
    expect(entryViewSource(entry({ notAfter: NOW + DAY }))).toEqual({ kind: "file", path: "/certs/example.com-2026-12-03/example.com.crt" });
    expect(entryViewSource(entry({ path: "C:\\certs\\example.com-2026-12-03" }))).toEqual({ kind: "file", path: "C:\\certs\\example.com-2026-12-03\\example.com.csr" });
    expect(entryViewSource(entry({ csr: null }))).toBeNull();
  });
});

describe("export", () => {
  it("names files per format", () => {
    expect(exportFileName("example.com", "pem")).toBe("example.com.pem");
    expect(exportFileName("example.com", "pem_chain")).toBe("example.com-fullchain.pem");
    expect(exportFileName("example.com", "der")).toBe("example.com.cer");
    expect(exportFileName("example.com", "p7b_pem")).toBe("example.com.p7b");
    expect(exportFileName("example.com", "p7b_der")).toBe("example.com.p7b");
    expect(exportFileName("example.com", "pfx")).toBe("example.com.pfx");
    expect(exportFileName("*.example.com", "pem")).toBe("_.example.com.pem");
    expect(exportFileName("", "pem")).toBe("certificate.pem");
  });
  it("uses the matching dialog extension", () => {
    expect(["pem", "pem_chain", "der", "p7b_pem", "p7b_der", "pfx"].map(format => exportExtension(format as never))).toEqual(["pem", "pem", "cer", "p7b", "p7b", "pfx"]);
  });
  const input: Omit<ExportInput, "overwrite"> = { folder: "/certs/e", certFile: "e.crt", format: "pfx", target: "/out/e.pfx", keyPassphrase: null, pfxPassword: "pw" };
  const done = { path: "/out/e.pfx", format: "pfx", certificates: 2 };
  it("sends the input object and null for missing secrets", async () => {
    invokeMock.mockResolvedValue(done);
    expect(await exportWithOverwrite(input, async () => true)).toEqual(done);
    expect(invokeMock.mock.calls).toEqual([["cert_store_export", { input: { ...input, overwrite: false } }]]);
  });
  it.each([true, false])("asks on EXISTS and honours confirmation %s", async answer => {
    invokeMock.mockRejectedValueOnce('EXISTS: {"args":{"name":"e.pfx"}}').mockResolvedValueOnce(done);
    const confirm = vi.fn(async () => {
      expect(invokeMock.mock.calls).toHaveLength(1);
      return answer;
    });
    expect(await exportWithOverwrite(input, confirm)).toEqual(answer ? done : null);
    expect(confirm).toHaveBeenCalledTimes(1);
    expect(invokeMock.mock.calls.map(call => (call[1] as { input: ExportInput }).input.overwrite)).toEqual(answer ? [false, true] : [false]);
  });
  it("rethrows other errors", async () => {
    invokeMock.mockRejectedValueOnce("CERT_FAILED");
    await expect(exportWithOverwrite(input, async () => true)).rejects.toBe("CERT_FAILED");
  });
  it("recognises passphrase problems and texts the invalid-input details", () => {
    expect(exportPassphraseProblem("PASSPHRASE_REQUIRED")).toBe("required");
    expect(exportPassphraseProblem("CERT_KEY_PASSPHRASE_WRONG")).toBe("wrong");
    expect(exportPassphraseProblem("CERT_FAILED")).toBeNull();
    expect(exportErrorText('CERT_INVALID_INPUT: {"detail":"no_key"}')).toBe("Im Ordner liegt keine Schlüsseldatei.");
    expect(exportErrorText('CERT_INVALID_INPUT: {"detail":"key_mismatch"}')).toContain("passt nicht");
    expect(exportErrorText('CERT_INVALID_INPUT: {"detail":"pfx_unsupported"}')).toContain("PKCS#12");
    expect(exportErrorText("CERT_FAILED")).toBe("Vorgang fehlgeschlagen");
  });
});

describe("server check", () => {
  it("translates handshake codes and backend TLS details and keeps unknown details", () => {
    expect(handshakeText("CERT_FETCH_TIMEOUT")).toBe("Zeitüberschreitung beim Abruf");
    expect(handshakeText("InvalidCertificate")).toBe("Zertifikat ungültig");
    expect(handshakeText("UnexpectedEof")).toBe("Verbindung vorzeitig beendet");
    expect(handshakeText("UnknownDetail")).toBe("UnknownDetail");
  });
  it("maps only the supported invalid-input details to host field messages", () => {
    expect(fetchHostError('CERT_INVALID_INPUT: {"detail":"punycode"}')).toBe("Umlaut-Domains als xn--… eingeben");
    expect(fetchHostError('CERT_INVALID_INPUT: {"detail":"zone"}')).toBe("Zonen-IDs (%…) werden nicht unterstützt");
    expect(fetchHostError('CERT_INVALID_INPUT: {"detail":"other"}')).toBeUndefined();
    expect(fetchHostError('CERT_FETCH_TIMEOUT: {"detail":"zone"}')).toBeUndefined();
  });
  it("validates ports", () => {
    expect([parsePort("443"), parsePort(" 8443 "), parsePort("0"), parsePort("65536"), parsePort("12a"), parsePort("")]).toEqual([443, 8443, null, null, null, null]);
  });
  it("sends the SNI name only when given", async () => {
    invokeMock.mockResolvedValue({});
    await fetchChain(" example.com ", 443, "  ");
    await fetchChain("192.0.2.1", 8443, "www.example.com");
    expect(invokeMock.mock.calls).toEqual([
      ["cert_fetch_chain", { host: "example.com", port: 443, serverName: null }],
      ["cert_fetch_chain", { host: "192.0.2.1", port: 8443, serverName: "www.example.com" }],
    ]);
  });
});

describe("archive commands", () => {
  it("passes the exact Tauri command and arguments and returns its payload", async () => {
    const baseDir = "/store";
    const path = "/store/one";
    const list = { archived: true, entries: [], truncated: false, projects: [] };
    const info = { requests: 1, keys: 1, certificates: 0, unknown: 0, validCertificates: [] };
    const archived = "/store/_archive/one";
    invokeMock.mockResolvedValueOnce(archived).mockResolvedValueOnce(list).mockResolvedValueOnce(info)
      .mockResolvedValueOnce(path).mockResolvedValueOnce(undefined);
    expect(await archiveStoreFolder(baseDir, path)).toBe(archived);
    expect(await listStoreArchive(baseDir)).toEqual(list);
    expect(await storeRemoveInfo(baseDir, archived)).toEqual(info);
    expect(await restoreStoreFolder(baseDir, archived)).toBe(path);
    expect(await deleteArchivedStoreFolder(baseDir, archived)).toBeUndefined();
    expect(invokeMock.mock.calls).toEqual([
      ["cert_store_archive", { baseDir, path }],
      ["cert_store_archive_list", { baseDir }],
      ["cert_store_remove_info", { baseDir, path: archived }],
      ["cert_store_restore", { baseDir, path: archived }],
      ["cert_store_delete_archived", { baseDir, path: archived }],
    ]);
  });

  it("translates the archive limits and the reserved project name", () => {
    expect(archiveErrorText('CERT_INVALID_INPUT: {"detail":"too_large"}')).toContain("überschreitet");
    expect(archiveErrorText('CERT_INVALID_INPUT: {"detail":"folder_exhausted"}')).toContain("Ordnername");
    expect(projectErrorText('CERT_INVALID_INPUT: {"detail":"reserved"}', "create")).toContain("reserviert");
    expect(validateProjectName(" _archive ")).toBe("reserved");
  });
});
