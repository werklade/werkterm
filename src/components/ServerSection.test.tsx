import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "../i18n";
import en from "../i18n/en.json";
import de from "../i18n/de.json";
import { formatDate } from "../lib/certs";
import { getDesign } from "../lib/designs";
import {
  defaultServerSort, isTlsVhost, normalizeServerConnections, serverErrorText, serverExpiryLines, serverScanKey, sortServerVhosts, sudoStatusText,
  uncoveredNames, vhostChainProblem, vhostState,
  type ServerConnection, type ServerScan, type ScannedVhost, type SchemeDomainEntry, type SchemePeriodEntry, type SudoStatus,
} from "../lib/servers";
import type { SavedSession } from "../lib/sessions";
import { defaultSettings, interpretLoaded, localOnlyKeys, mergeSettings, normalizeSettings, serializeSettings } from "../lib/settings";
import { toolSettingsPatch, toolSnapshotFor, updateToolSettings } from "../lib/windowSync";
import { ServerSectionView } from "./ServerSection";

const noop = () => undefined;
const now = 1_800_000_000;
const day = 86400;
const connection: ServerConnection = {
  id: "apache-1", name: "apache.example.test", sessionId: "ssh-1", sudo: true, schemeFolder: "/etc/apache2/cer",
};
const host = (label: string, daysLeft: number, patch: Partial<ScannedVhost> = {}): ScannedVhost => {
  const name = `${label}.example.test`;
  return {
    address: "*", port: 443, serverName: name, aliases: [], file: "/etc/apache2/sites-enabled/secure.conf", line: 12, isDefault: false,
    tls: {
      serverName: null, aliases: [], sslEngine: "on", certificateFiles: ["/certs/leaf.pem"], certificateKeyFiles: ["/certs/key.pem"],
      certificateChainFiles: [], caCertificateFiles: [], macroUses: [], conditional: label === "protected", unresolved: label === "protected",
    },
    certificates: [{ path: "/certs/leaf.pem", subjectCn: name, subjectOrg: null, publicKey: { kind: "ec", curve: "P-256" }, sans: [`DNS:${name}`],
      issuer: "ca.example.test", notBefore: now - 90 * day, notAfter: now + daysLeft * day, fingerprintSha256: "ab".repeat(32), daysLeft,
      preparedPeriods: [] }],
    certificateError: null, chain: { status: "present", count: 2 }, key: { status: "match" }, keys: [{ status: "match" }],
    sanCoversName: true, expiryState: daysLeft < 0 ? "expired" : daysLeft <= 30 ? "warn" : "ok", warnings: [], ...patch,
  };
};
const scan: ServerScan = {
  serverId: connection.id, scannedAt: now, status: "ok", apacheFound: true, serverRoot: "/etc/apache2", sudoStatus: "passwordMissing",
  vhosts: [
    host("healthy", 90, { aliases: ["alias.example.test"] }), host("warning", 5), host("expired", -1),
    host("mismatch", 90, { key: { status: "mismatch" } }),
    host("protected", 90, { key: { status: "notReadable", sudoNeeded: true } }),
  ],
  folders: [
    { kind: "scheme", name: "unused.example.test-2025.10-2026.10", fqdn: "unused.example.test", from: [2025, 10], to: [2026, 10], used: false, linkTarget: null },
    { kind: "other", name: "eta.example.test-current", used: true, linkTarget: "eta.example.test-2026.11-2027.03" },
  ],
  domains: [],
  warnings: ["SERVER_CERTS_READ_LIMIT"], skipped: 0,
};

afterEach(() => setLanguage("de"));

describe("server settings", () => {
  it("normalizes defaults and rejects malformed or duplicate entries", () => {
    const input = [
      null, [], { ...connection, id: "bad id" }, { ...connection, id: "a".repeat(65) }, { ...connection, name: " " },
      { ...connection, name: "a".repeat(201) }, { ...connection, sessionId: "" }, { ...connection, sudo: "true" },
      { ...connection, warnDays: 0 }, { ...connection, warnDays: 366 }, { ...connection, warnDays: 1.5 },
      { ...connection, schemeFolder: "etc/apache2" }, { ...connection, schemeFolder: "/etc/\n" },
      { ...connection, name: ` ${connection.name} `, password: "example-secret" }, connection,
    ];
    expect(normalizeServerConnections(input)).toEqual([{ ...connection, warnDays: 30 }]);
    expect(normalizeServerConnections([{
      ...connection, id: "a".repeat(64), name: "a".repeat(200), schemeFolder: undefined, warnDays: 365,
    }])).toEqual([{ ...connection, id: "a".repeat(64), name: "a".repeat(200), schemeFolder: undefined, warnDays: 365 }]);
    expect(defaultSettings.serverConnections).toEqual([]);
    expect(normalizeSettings({ serverConnections: input }).serverConnections).toEqual([{ ...connection, warnDays: 30 }]);
    expect(normalizeSettings({ serverConnections: "invalid" }).serverConnections).toEqual([]);
  });

  it("keeps connections local when loading and merging settings", () => {
    const mine = normalizeSettings({ serverConnections: [connection] });
    const theirs = normalizeSettings({ serverConnections: [{ ...connection, id: "remote" }] });
    expect(localOnlyKeys).toContain("serverConnections");
    expect(JSON.parse(serializeSettings(mine))).not.toHaveProperty("serverConnections");
    expect(interpretLoaded(JSON.stringify(theirs), JSON.stringify(mine))).toMatchObject({
      ok: true, settings: { serverConnections: mine.serverConnections },
    });
    expect(mergeSettings(defaultSettings, mine, theirs).serverConnections).toEqual(mine.serverConnections);
  });

  it("keeps validated nested roots and normalizes other layouts to the legacy flat shape", () => {
    const nested = { ...connection, layout: "nested", keyFolder: "/etc/apache2/ssl.key", csrFolder: "/etc/apache2/ssl.csr" };
    expect(normalizeServerConnections([nested])).toStrictEqual([{ ...nested, warnDays: 30 }]);
    expect(normalizeServerConnections([{ ...nested, keyFolder: null, csrFolder: undefined }])).toStrictEqual([
      { ...connection, layout: "nested", warnDays: 30 },
    ]);
    for (const schemeFolder of [undefined, null]) {
      expect(normalizeServerConnections([{ ...nested, schemeFolder }])).toStrictEqual([
        { id: connection.id, name: connection.name, sessionId: connection.sessionId, sudo: connection.sudo, warnDays: 30 },
      ]);
    }
    for (const layout of [undefined, "flat", "other", null]) {
      expect(normalizeServerConnections([{ ...nested, layout, keyFolder: "relative" }])).toStrictEqual([{ ...connection, warnDays: 30 }]);
    }
    for (const field of ["keyFolder", "csrFolder"]) {
      for (const path of ["relative", "/etc/\n", "/etc/\u202e", `/${"a".repeat(4096)}`, 1]) {
        expect(normalizeServerConnections([{ ...nested, [field]: path }])).toEqual([]);
      }
    }
  });

  it("includes connections in tool snapshots and normalized settings patches", () => {
    const nested = { ...connection, layout: "nested" as const, keyFolder: "/etc/apache2/ssl.key", csrFolder: "/etc/apache2/ssl.csr" };
    const settings = normalizeSettings({ serverConnections: [nested] });
    const design = getDesign(settings.design);
    expect(toolSnapshotFor("certificates", settings, design, [], [], []).settings).toMatchObject({
      serverConnections: settings.serverConnections,
    });
    expect(toolSettingsPatch(settings, normalizeSettings(settings))).toEqual({});
    expect(updateToolSettings(defaultSettings, {}, () => ({ serverConnections: [nested] }))).toEqual({
      patch: { serverConnections: settings.serverConnections }, pending: { serverConnections: settings.serverConnections },
    });
  });
});

describe("vhost expiry state", () => {
  it.each([
    [90, "ok"], [5, "warn"], [-1, "expired"],
  ] as const)("maps %s days left to %s", (days, expected) => {
    expect(vhostState(host("expiry", days))).toBe(expected);
  });

  it.each<Partial<ScannedVhost>>([
    { key: { status: "mismatch" } }, { key: { status: "invalid" } }, { keys: [{ status: "mismatch" }] },
    { chain: { status: "missing" } }, { chain: { status: "invalid" } },
    { key: { status: "missing" } }, { keys: [{ status: "missing" }] },
    { sanCoversName: false }, { certificateError: "SERVER_CERTS_INVALID_CERTIFICATE" },
  ])("returns problem for %j", patch => {
    expect(vhostState(host("problem", -1, patch))).toBe("problem");
  });

  it("produces spreadsheet rows with server names, dates, and current expiry state", () => {
    setLanguage("en");
    const vhost = host("expiry", 7);
    const later = { ...vhost.certificates[0], notAfter: now + 90 * day };
    const fixture = { ...scan, vhosts: [{ ...vhost, serverName: "=expiry.example.test", certificates: [vhost.certificates[0], later] }] };
    expect(serverExpiryLines(fixture, now, connection.name, 5)).toEqual([
      ["'=expiry.example.test", "Server: apache.example.test", formatDate(now + 7 * day), "Valid"].join("\t"),
      ["'=expiry.example.test", "Server: apache.example.test", formatDate(now + 90 * day), "Valid"].join("\t"),
    ]);
    expect(serverExpiryLines(fixture, now + 3 * day, connection.name, 5)[0]).toMatch(/\tExpires soon$/);
    expect(serverExpiryLines(fixture, now + 8 * day, connection.name, 5)[0]).toMatch(/\tExpired$/);
    expect(serverExpiryLines({ ...scan, vhosts: [host("mismatch", 90, { key: { status: "mismatch" } })] }, now)[0]).toMatch(/\tProblem$/);
    expect(serverExpiryLines({ ...scan, vhosts: [] }, now)).toEqual([]);
  });
});

describe.each([["de", de], ["en", en]] as const)("server scan texts (%s)", (language, messages) => {
  it("maps all Rust server errors and sudo statuses", () => {
    setLanguage(language);
    const codes = [
      "INVALID_CONFIG", "UNAVAILABLE", "SESSION_MISSING", "TIMEOUT", "DISCONNECTED", "EXEC_FAILED", "TOO_LARGE", "FILE_MISSING",
      "FILE_DENIED", "READ_FAILED", "INVALID_PATH", "READ_LIMIT", "INVALID_CERTIFICATE", "DUMP_UNAVAILABLE", "DUMP_FAILED", "TOO_MANY", "UNTERMINATED",
      "KEY_FOLDER_UNREADABLE", "CSR_FOLDER_UNREADABLE", "KEY_FOLDER_MISSING", "CSR_FOLDER_MISSING",
    ] as const;
    for (const suffix of codes) {
      expect(serverErrorText(`SERVER_CERTS_${suffix}`)).toBe(messages[`error.SERVER_CERTS_${suffix}`]);
    }
    const statuses: SudoStatus[] = ["off", "notNeeded", "nopasswd", "password", "passwordMissing", "wrongPassword", "denied", "failed"];
    for (const status of statuses) expect(sudoStatusText(status)).toBe(messages[`server.sudo.${status}`]);
  });
});

const renderSection = (query = "", onlyProblems = false, snapshot = scan, server = connection) => renderToStaticMarkup(
  <ServerSectionView connection={server} state={{ kind: "data", scan: snapshot }} query={query} onlyProblems={onlyProblems}
    onRefresh={noop} onEdit={noop} />,
);

describe("nested certificate store", () => {
  const domain = (name: string, patch: Partial<SchemeDomainEntry> = {}): SchemeDomainEntry => ({
    name: `${name}.example.test`, used: false, listed: true, periods: [], other: [], ...patch,
  });
  const current: SchemePeriodEntry = { name: "08.2026-08.2027", from: [2026, 8], to: [2027, 8], used: true, key: "missing", csr: "unknown" };
  const older: SchemePeriodEntry = { name: "2025.07-2026.07", from: [2025, 7], to: [2026, 7], used: false, key: "present", csr: "missing" };
  const domains = [
    domain("alpha-unreadable", { listed: false }),
    domain("zeta-used", { used: true, periods: [{ ...current, key: "present" }, older] }),
    domain("beta-unused", { periods: [older] }),
    domain("gamma-used", { used: true, other: ["CA"], periods: [current, older, {
      ...older, name: "2024.06-2025.06", from: [2024, 6], to: [2025, 6], csr: "present",
    }] }),
  ];
  const renderStore = (query = "", onlyProblems = false, warnings: string[] = []) => renderSection(query, onlyProblems,
    { ...scan, vhosts: [], domains, warnings }, { ...connection, layout: "nested" });
  const names = (html: string) => [...html.matchAll(/<strong>([\w.-]+\.example\.test)<\/strong>/g)].map(match => match[1]);

  it("renders totals and domains by usage then name, with older periods collapsed", () => {
    setLanguage("en");
    const html = renderStore();
    expect(names(html)).toEqual(["gamma-used", "zeta-used", "alpha-unreadable", "beta-unused"].map(name => `${name}.example.test`));
    expect(html).toContain("<h4>Certificate store</h4>");
    expect(html).toContain("4 domains, 2 in use, 6 periods");
    expect(html).toContain("08/2026 – 08/2027");
    expect(html).toContain('<small class="cert-muted">in use</small>');
    expect(html).toMatch(/<details><summary[^>]*>2 older periods<\/summary>.*07\/2025 – 07\/2026.*CSR folder missing.*<\/details>/);
    expect(html).toContain('cert-badge-warn">Key folder missing');
    expect(html).toMatch(/beta-unused\.example\.test.*07\/2025 – 07\/2026.*Not used by any vhost/);
    expect(html).toContain("Other: CA");
    expect(html).toContain("Folder not readable");
    expect(html).not.toContain("unknown");
    expect(html).not.toContain("Points to");
  });

  it("shows the scan warning without a folder notice when the read limit is reached", () => {
    setLanguage("en");
    const html = renderStore("", false, ["SERVER_CERTS_READ_LIMIT"]);
    expect(names(html)).toContain("alpha-unreadable.example.test");
    expect(html).toContain(en["error.SERVER_CERTS_READ_LIMIT"]);
    expect(html).not.toContain("Folder not readable");
  });

  it("searches domain names and restricts problems to domains with missing folders in used periods", () => {
    expect(names(renderStore("  USED.EXAMPLE.TEST "))).toEqual(["gamma-used", "zeta-used", "beta-unused"].map(name => `${name}.example.test`));
    expect(names(renderStore("CA"))).toEqual([]);
    expect(names(renderStore("", true))).toEqual(["gamma-used.example.test"]);
    expect(names(renderStore("zeta", true))).toEqual([]);
  });
});

it.each([["en", en], ["de", de]] as const)("shows a CA-file chain without a problem in %s", (language, messages) => {
  setLanguage(language);
  const vhost = host("ca-file", 90, { chain: { status: "viaCaFile", count: 2 } });
  expect(vhostChainProblem(vhost)).toBe(false);
  expect(vhostState(vhost)).toBe("ok");
  const html = renderSection("", false, { ...scan, vhosts: [vhost] });
  expect(html).toContain(messages["server.chain.viaCaFile"].replace("{count}", "2"));
  expect(html).toContain(`<small class="cert-muted">${messages["server.chain.viaCaFile.hint"]}</small>`);
  expect(html).not.toContain("cert-field-bad");
  expect(html).not.toContain(`>${messages["server.state.problem"]}</span>`);
});

it("renders scan diagnostics, certificate expiry, and scheme folders", () => {
  setLanguage("en");
  const html = renderSection();
  for (const value of [
    "Apache found", "sudo requires a password", "Set sudo password", "alias.example.test", "secure.conf:12", "ca.example.test",
    "cert-badge-ok", "cert-badge-warn", "cert-badge-bad", "5 days left", "Expired", "Does not match the certificate",
    "Not readable, sudo needed", "In &lt;IfModule&gt;", "Uses macros or variables, not evaluated", "Not used by any vhost",
    "2025-10–2026-10", "Points to eta.example.test-2026.11-2027.03", "Other entry", "Server scan reached its read limit",
  ]) expect(html).toContain(value);
  expect(renderSection("", false, { ...scan, sudoStatus: "wrongPassword" })).toContain("Set sudo password");
  expect(renderSection("", false, { ...scan, sudoStatus: "off" })).not.toContain("Set sudo password");
});

it("changes the scan identity when an SSH target or a jump host changes", () => {
  const target: SavedSession = {
    id: connection.sessionId, name: "target.example.test", host: "target.example.test", kind: "ssh",
    folder: "", user: "ops", port: 22, auth: { type: "keyFile", path: "/keys/target" }, source: null,
    jumpSessionId: "jump-1",
  };
  const jump = { ...target, id: "jump-1", host: "jump.example.test", jumpSessionId: "jump-2" };
  const outerJump = { ...jump, id: "jump-2", host: "outer.example.test", jumpSessionId: null };
  const original = serverScanKey(connection, 0, [target, jump, outerJump]);
  for (const patch of [
    { host: "edited.example.test" }, { port: 2222 }, { user: "admin" }, { jumpSessionId: null },
    { auth: { type: "keyFile", path: "/keys/replacement" } }, { auth: { type: "ask" } },
  ] satisfies Partial<SavedSession>[]) {
    expect(serverScanKey(connection, 0, [{ ...target, ...patch }, jump, outerJump])).not.toBe(original);
  }
  expect(serverScanKey(connection, 0, [target, jump, { ...outerJump, user: "admin" }])).not.toBe(original);
  expect(serverScanKey(connection, 0, [outerJump, jump, { ...target, name: "renamed.example.test" }])).toBe(original);
});

it("filters vhosts by alias and problem state", () => {
  setLanguage("en");
  expect(renderSection(" ALIAS.example.test ")).toContain("healthy.example.test");
  expect(renderSection(" ALIAS.example.test ")).not.toContain("warning.example.test");
  expect(renderSection("", true)).not.toContain("healthy.example.test");
  expect(renderSection("", true)).toContain("warning.example.test");
  expect(renderSection("", true)).toContain("expired.example.test");
  expect(renderSection("", true)).toContain("mismatch.example.test");
  expect(renderSection("alias.example.test", true)).toContain("No matching virtual hosts");
});

describe("problem fields", () => {
  const marked = (vhost: ScannedVhost) => {
    setLanguage("en");
    const html = renderSection("", false, { ...scan, vhosts: [vhost] });
    return [...html.matchAll(/<div class="cert-field cert-field-bad"><dt>([^<]*)<\/dt>/g)].map(match => match[1]);
  };
  it.each<[string, ScannedVhost, string[]]>([
    ["nothing on a healthy vhost", host("a", 90), []],
    ["name coverage", host("b", 90, { sanCoversName: false }), [en["server.nameCoverage"]]],
    ["the chain", host("c", 90, { chain: { status: "invalid" } }), [en["server.chain"]]],
    ["the key", host("d", 90, { key: { status: "mismatch" }, keys: [{ status: "mismatch" }] }), [en["server.key"]]],
    ["nothing for an unreadable key", host("e", 90, { key: { status: "notReadable", sudoNeeded: true }, keys: [] }), []],
  ])("marks %s", (_label, vhost, expected) => {
    expect(marked(vhost)).toEqual(expected);
  });
});

describe("expiry and problem badges", () => {
  const badges = (vhost: ScannedVhost) => {
    const html = renderSection("", false, { ...scan, vhosts: [vhost] });
    return [...html.matchAll(/<span class="cert-badge cert-badge-(\w+)">([^<]*)<\/span>/g)].map(match => `${match[1]}:${match[2]}`);
  };
  it.each<[string, ScannedVhost, string[]]>([
    ["expired without problem", host("a", -3), ["bad:Expired"]],
    ["warning plus missing alias", host("b", 9, { sanCoversName: false }), ["warn:Expires soon", "bad:Problem"]],
    ["valid plus missing chain", host("c", 90, { chain: { status: "missing" } }), ["ok:Valid", "bad:Problem"]],
    ["valid without problem", host("d", 90), ["ok:Valid"]],
    ["certificate error without certificates", host("e", 90, { certificates: [], expiryState: null, certificateError: "SERVER_CERTS_FILE_MISSING" }),
      ["bad:Problem"]],
  ])("shows %s", (_label, vhost, expected) => {
    setLanguage("en");
    expect(badges(vhost)).toEqual(expected);
  });

  it("keeps the problem filter for expiry or problems", () => {
    setLanguage("en");
    // Match the heading: a bare name like "d.example.test" also occurs inside the scheme folder "unused.example.test".
    const only = (vhost: ScannedVhost) => renderSection("", true, { ...scan, vhosts: [vhost] }).includes(`<h4>${vhost.serverName}</h4>`);
    expect(only(host("a", -3))).toBe(true);
    expect(only(host("b", 9))).toBe(true);
    expect(only(host("c", 90, { chain: { status: "invalid" } }))).toBe(true);
    expect(only(host("d", 90))).toBe(false);
  });

  it("lists the names a certificate does not cover", () => {
    setLanguage("en");
    const vhost = host("alpha", 90, { sanCoversName: false, aliases: ["www.alpha.example.test"] });
    expect(renderSection("", false, { ...scan, vhosts: [vhost] })).toContain("Not covered: www.alpha.example.test");
    setLanguage("de");
    expect(renderSection("", false, { ...scan, vhosts: [vhost] })).toContain("Nicht abgedeckt: www.alpha.example.test");
    setLanguage("en");
    expect(renderSection("", false, { ...scan, vhosts: [host("alpha", 90)] })).toContain("Certificate covers the names");
  });
});

describe("sortServerVhosts", () => {
  const names = (vhosts: ScannedVhost[]) => vhosts.map(vhost => vhost.serverName.replace(".example.test", ""));
  const noDate = (label: string) => host(label, 90, { certificates: [], expiryState: null, certificateError: "SERVER_CERTS_FILE_MISSING" });
  const mixed = [
    host("ok-late", 200), host("problem-b", 90, { chain: { status: "missing" } }), host("expired", -1), host("ok-early", 60),
    host("warn", 5), host("problem-a", 90, { sanCoversName: false }), host("ok-tie-b", 120), host("ok-tie-a", 120),
  ];

  it("defaults to urgency: expired or expiring, then problems, then valid, each by date and name", () => {
    const order = ["expired", "warn", "problem-a", "problem-b", "ok-early", "ok-tie-a", "ok-tie-b", "ok-late"];
    expect(names(sortServerVhosts(mixed))).toEqual(order);
    expect(names(sortServerVhosts(mixed, "urgency"))).toEqual(order);
    expect(defaultServerSort).toBe("urgency");
  });
  it("puts vhosts without a date last within their tier and keeps the input untouched", () => {
    const input = [noDate("nodate"), host("problem", 90, { chain: { status: "invalid" } }), host("fine", 90)];
    expect(names(sortServerVhosts(input))).toEqual(["problem", "nodate", "fine"]);
    expect(names(input)).toEqual(["nodate", "problem", "fine"]);
  });
  it("sorts by earliest certificate date in expiry mode", () => {
    const base = host("multi", 90);
    const multi = { ...base, certificates: [{ ...base.certificates[0], notAfter: now + 90 * day }, { ...base.certificates[0], notAfter: now + 3 * day }] };
    expect(names(sortServerVhosts([...mixed, noDate("nodate"), multi], "expiry"))).toEqual(
      ["expired", "multi", "warn", "ok-early", "problem-a", "problem-b", "ok-tie-a", "ok-tie-b", "ok-late", "nodate"].map(name => name));
  });
  it("sorts by name in name mode, using the TLS name when present", () => {
    const tls = host("zzz", 90, { tls: { ...host("zzz", 90).tls, serverName: "aaa.example.test" } });
    expect(names(sortServerVhosts([host("b", 1), host("c", -1), tls, host("a", 90)], "name"))).toEqual(["a", "zzz", "b", "c"]);
  });
  it("renders the list in urgency order with a labelled select", () => {
    setLanguage("en");
    const html = renderSection("", false, { ...scan, vhosts: mixed });
    const positions = ["expired", "warn", "problem-a", "problem-b", "ok-early", "ok-tie-a", "ok-tie-b", "ok-late"]
      .map(label => html.indexOf(`<h4>${label}.example.test</h4>`));
    expect(positions.every(position => position >= 0)).toBe(true);
    expect(positions).toEqual([...positions].sort((a, b) => a - b));
    expect(html).toMatch(/<label[^>]*>Sort<select[^>]*>/);
    expect(html).toContain("Urgency");
    expect(renderSection("", false, { ...scan, vhosts: [host("only", 90)] })).not.toContain("<select");
  });
});

describe("uncoveredNames", () => {
  const withSans = (sans: string[][], patch: Partial<ScannedVhost> = {}) => {
    const base = host("alpha", 90, patch);
    return { ...base, certificates: sans.map(list => ({ ...base.certificates[0], sans: list })) };
  };
  it("returns nothing for covered names and without certificates", () => {
    expect(uncoveredNames(withSans([["DNS:alpha.example.test"]]))).toEqual([]);
    expect(uncoveredNames({ ...host("alpha", 90), certificates: [], aliases: ["x.example.test"] })).toEqual([]);
  });
  it("matches wildcards on exactly one leftmost label, case-insensitively", () => {
    const sans = [["DNS:*.EXAMPLE.test"]];
    const vhost = withSans(sans, { serverName: "Alpha.example.test", aliases: ["a.b.example.test", "example.test", "www.example.test"] });
    expect(uncoveredNames(vhost)).toEqual(["a.b.example.test", "example.test"]);
  });
  it("treats wildcard names as covered only by the identical SAN", () => {
    const vhost = withSans([["DNS:*.example.test"]], { serverName: "*.example.test", aliases: ["*.sub.example.test"] });
    expect(uncoveredNames(vhost)).toEqual(["*.sub.example.test"]);
  });
  it("requires every certificate to cover the name", () => {
    const vhost = withSans([["DNS:alpha.example.test", "DNS:www.alpha.example.test"], ["DNS:alpha.example.test"]],
      { aliases: ["www.alpha.example.test"] });
    expect(uncoveredNames(vhost)).toEqual(["www.alpha.example.test"]);
  });
  it("deduplicates names, prefers the TLS name and strips ports", () => {
    const vhost = withSans([["DNS:alpha.example.test"]], {
      serverName: "legacy.example.test", aliases: ["WWW.example.test", "alpha.example.test:443"],
      tls: { ...host("alpha", 90).tls, serverName: "alpha.example.test:443", aliases: ["www.example.test"] },
    });
    expect(uncoveredNames(vhost)).toEqual(["WWW.example.test"]);
  });
});

it("hides vhosts without TLS from list and problem filter and counts them", () => {
  setLanguage("en");
  const plain = host("redirect", 90, {
    port: 80, certificates: [], chain: { status: "missing" }, key: { status: "missing" }, keys: [], sanCoversName: false, expiryState: null,
    tls: { ...host("redirect", 90).tls, sslEngine: null, certificateFiles: [], certificateKeyFiles: [] },
  });
  expect(isTlsVhost(plain)).toBe(false);
  expect(isTlsVhost({ ...plain, tls: { ...plain.tls, sslEngine: "On" } })).toBe(true);
  expect(isTlsVhost({ ...plain, certificateError: "SERVER_CERTS_FILE_MISSING" })).toBe(true);
  const fixture = { ...scan, vhosts: [...scan.vhosts, plain, { ...plain, serverName: "second.example.test" }] };
  for (const onlyProblems of [false, true]) {
    const html = renderSection("", onlyProblems, fixture);
    expect(html).not.toContain("redirect.example.test");
    expect(html).toContain("2 vhosts without TLS hidden");
  }
  expect(renderSection("", false, { ...scan, vhosts: [scan.vhosts[0], plain] })).toContain("1 vhost without TLS hidden");
  expect(renderSection("", false)).not.toContain("without TLS hidden");
});
