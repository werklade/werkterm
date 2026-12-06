// Shared test data for the renewal tests; not imported by production code.
import type { RenewalImportResult, StoreEntry } from "./certs";
import type { CertificateSummary, RenewalPlan, ScannedVhost, ServerConnection, ServerScan } from "./servers";

export const now = 1_800_000_000;
export const day = 86400;
export const certificatePath = "/etc/apache2/ssl.crt/example.test/01.2026-06.2026/example.test.crt";

export const server: ServerConnection = {
  id: "apache-1", name: "apache.example.test", sessionId: "ssh-1", sudo: false, layout: "nested",
  schemeFolder: "/etc/apache2/ssl.crt", keyFolder: "/etc/apache2/ssl.key", csrFolder: "/etc/apache2/ssl.csr", warnDays: 30,
};

const keyPath = "/etc/apache2/ssl.key/example.test/12.2026-06.2027/example.test.key";
const csrPath = "/etc/apache2/ssl.csr/example.test/12.2026-06.2027/example.test.csr";

export const plan = (patch: Partial<RenewalPlan> = {}): RenewalPlan => ({
  layout: "nested", domainFolder: "/etc/apache2/ssl.crt/example.test", previousPeriod: "01.2026-06.2026",
  period: { from: [2026, 12], to: [2027, 6], name: "12.2026-06.2027", order: "monthFirst" },
  names: ["example.test"], orderOptions: ["www.example.test"], droppedNames: [],
  subjectOrg: { organization: "", locality: "", state: "", country: "" },
  publicKey: "RSA 3072", suggestedKey: { kind: "rsa", bits: 3072 }, keyPath, csrPath,
  certFolder: "/etc/apache2/ssl.crt/example.test/12.2026-06.2027",
  previousFiles: { certificate: "/etc/apache2/ssl.crt/example.test/01.2026-06.2026/example.test.crt", key: null, chain: null },
  create: [
    { kind: "dir", path: "/etc/apache2/ssl.key/example.test/12.2026-06.2027", mode: 0o700, uid: 0, gid: 0 },
    { kind: "dir", path: "/etc/apache2/ssl.csr/example.test/12.2026-06.2027", mode: 0o755, uid: 0, gid: 0 },
  ],
  openssl: { available: true, path: "/usr/bin/openssl", version: "OpenSSL 3.0.2" }, sudoStatus: "notNeeded", warnings: [], ...patch,
});

export const certificate = (daysLeft: number, patch: Partial<CertificateSummary> = {}): CertificateSummary => ({
  path: certificatePath, subjectCn: "example.test", subjectOrg: null,
  publicKey: { kind: "rsa", bits: 3072 }, sans: ["DNS:example.test", "DNS:www.example.test"], issuer: "ca.example.test",
  notBefore: now - 90 * day, notAfter: now + daysLeft * day, fingerprintSha256: "ab".repeat(32), daysLeft, preparedPeriods: [], ...patch,
});

export const vhost = (cert: CertificateSummary, patch: Partial<ScannedVhost> = {}): ScannedVhost => ({
  address: "*", port: 443, serverName: "example.test", aliases: [], file: "/etc/apache2/sites-enabled/secure.conf", line: 12, isDefault: false,
  tls: {
    serverName: null, aliases: [], sslEngine: "on", certificateFiles: [cert.path], certificateKeyFiles: [cert.path.replace(/\.crt$/, ".key")], certificateChainFiles: [],
    caCertificateFiles: [], macroUses: [], conditional: false, unresolved: false,
  },
  certificates: [cert], certificateError: null, chain: { status: "present", count: 2 }, key: { status: "match" }, keys: [{ status: "match" }],
  sanCoversName: true, expiryState: cert.daysLeft < 0 ? "expired" : cert.daysLeft <= 30 ? "warn" : "ok", warnings: [], ...patch,
});

export const scan = (vhosts: ScannedVhost[], warnings: string[] = []): ServerScan => ({
  serverId: server.id, scannedAt: now, status: "ok", apacheFound: true, serverRoot: "/etc/apache2", sudoStatus: "notNeeded",
  vhosts, folders: [], domains: [], warnings, skipped: 0,
});

type Renewal = NonNullable<StoreEntry["renewal"]>;
/** Renewal record of the overview list: server mode for `server` and the fixture certificate unless patched. */
export const renewalRecord = (patch: Partial<Renewal> = {}): Renewal => ({
  mode: "server", serverId: server.id, serverName: server.name, certificatePath, period: "12.2026-06.2027", keyOnServer: true,
  keyPath: null, csrPath: null, ...patch,
});

export const entry = (patch: Partial<StoreEntry> = {}): StoreEntry => ({
  folderName: "example.test-2026-12-06", path: "/certs/example.test-2026-12-06", domain: "example.test", created: "2026-12-06", project: null,
  csr: { file: "example.test.csr", names: ["example.test"], keyDescription: "RSA 3072" }, key: null, certificate: null, errors: [],
  renewal: renewalRecord(), ...patch,
});

export const importResult = (patch: Partial<RenewalImportResult> = {}): RenewalImportResult => ({
  leaf: {
    subject: "CN=example.test", issuer: "CN=Example Issuing CA", sha256: "11".repeat(32), sans: ["DNS:example.test", "DNS:www.example.test"],
    notBefore: now - day, notAfter: now + 90 * day,
  },
  chain: [{ subject: "CN=Example Issuing CA", issuer: "CN=Example Root", sha256: "22".repeat(32) }],
  excludedRoots: [{ subject: "CN=Example Root", sha256: "33".repeat(32) }], duplicates: 0, ignored: [], ignoredMore: 0, written: null, warnings: [], ...patch,
});
