import { invoke, type Channel } from "@tauri-apps/api/core";
import { t } from "../i18n";
import { errorText } from "./backendError";
import { expiryListCell, formatDate, type HostMatch, type SubjectOrg } from "./certs";
import type { SavedSession } from "./sessions";
import type { SshPrompt } from "./ssh";

export interface ServerConnection {
  id: string;
  name: string;
  sessionId: string;
  sudo: boolean;
  schemeFolder?: string;
  layout?: "flat" | "nested";
  keyFolder?: string;
  csrFolder?: string;
  warnDays?: number;
}

export type SudoStatus = "off" | "notNeeded" | "nopasswd" | "password" | "passwordMissing" | "wrongPassword" | "denied" | "failed";
export type ScanStatus = "ok" | "apacheNotFound" | "dumpUnavailable";
type ExpiryState = "ok" | "warn" | "expired";

export type ChainStatus = { status: "present" | "viaCaFile"; count: number } | { status: "missing" | "unreadable" | "invalid" };
export type KeyStatus = { status: "match" | "missing" | "mismatch" | "encrypted" | "invalid" }
  | { status: "notReadable"; sudoNeeded: boolean };

export type PublicKeyInfo = { kind: "rsa"; bits: number } | { kind: "ec"; curve: string } | { kind: "ed25519" } | { kind: "unknown" };

/** Period folder newer than the certificate's period with a key and/or CSR but no certificate yet. */
export interface PreparedPeriod {
  period: string;
  keyPath: string | null;
  csrPath: string | null;
}

export interface CertificateSummary {
  /** SSLCertificateFile path as configured. */
  path: string;
  subjectCn: string | null;
  /** Subject O of the leaf; null when absent (e.g. DV certificates). */
  subjectOrg: string | null;
  publicKey: PublicKeyInfo;
  sans: string[];
  issuer: string;
  notBefore: number;
  notAfter: number;
  fingerprintSha256: string;
  daysLeft: number;
  /** Only filled for certificates inside the configured store layout. */
  preparedPeriods: PreparedPeriod[];
}

export interface VhostTls {
  serverName: string | null;
  aliases: string[];
  sslEngine: string | null;
  certificateFiles: string[];
  certificateKeyFiles: string[];
  certificateChainFiles: string[];
  caCertificateFiles: string[];
  macroUses: string[];
  conditional: boolean;
  unresolved: boolean;
}

export interface ScannedVhost {
  address: string;
  port: number;
  serverName: string;
  aliases: string[];
  file: string;
  line: number;
  isDefault: boolean;
  tls: VhostTls;
  certificates: CertificateSummary[];
  certificateError: string | null;
  chain: ChainStatus;
  key: KeyStatus;
  keys: KeyStatus[];
  sanCoversName: boolean;
  expiryState: ExpiryState | null;
  warnings: string[];
}

export type SchemeMonth = [year: number, month: number];
export interface RenewalTarget {
  certificatePath: string;
  fingerprintSha256: string;
}

export interface RenewalMonths {
  from: SchemeMonth;
  to: SchemeMonth;
}

export interface RenewalPlan {
  layout: "nested" | "flat" | "none";
  domainFolder: string | null;
  previousPeriod: string | null;
  period: RenewalMonths & { name: string; order: "monthFirst" | "yearFirst" };
  names: string[];
  orderOptions: string[];
  droppedNames: string[];
  subjectOrg: SubjectOrg;
  publicKey: string;
  suggestedKey: { kind: "rsa"; bits: number } | { kind: "ec"; curve: string };
  keyPath: string | null;
  csrPath: string | null;
  certFolder: string | null;
  previousFiles: { certificate: string; key: string | null; chain: string | null };
  create: { kind: "dir" | "file"; path: string; mode: number; uid: number | null; gid: number | null }[];
  openssl: { available: boolean; path: string | null; version: string | null };
  sudoStatus: SudoStatus;
  warnings: string[];
}

export interface RenewalExpect {
  periodName: string;
  keyPath: string;
  csrPath: string;
  names: string[];
  create: string[];
}

export type RenewalKey = { kind: "rsa"; bits: 2048 | 3072 | 4096 } | { kind: "ec"; curve: "P-256" | "P-384" };

export interface RenewalPrepareOptions {
  target: RenewalTarget;
  period?: RenewalMonths;
  expect: RenewalExpect;
  key?: RenewalKey;
  subjectOrg?: string | null;
  store: { base: string; project?: string };
}

export interface PreparedRenewal {
  recordFolder: string;
  period: RenewalPlan["period"];
  keyPath: string;
  csrPath: string;
  csrPem: string;
  created: string[];
  warnings: string[];
}

export type SchemeFolderEntry = { name: string; used: boolean; linkTarget: string | null } & (
  | { kind: "scheme"; fqdn: string; from: SchemeMonth; to: SchemeMonth }
  | { kind: "other" }
);

type SchemePartStatus = "present" | "missing" | "unknown";

export interface SchemePeriodEntry {
  name: string;
  from: SchemeMonth;
  to: SchemeMonth;
  used: boolean;
  key: SchemePartStatus;
  csr: SchemePartStatus;
}

export interface SchemeDomainEntry {
  name: string;
  used: boolean;
  listed: boolean;
  periods: SchemePeriodEntry[];
  other: string[];
}

export interface StoreSuggestion {
  status: ScanStatus;
  sudoStatus: SudoStatus;
  layout: "nested" | "flat" | "none";
  schemeFolder: string | null;
  keyFolder: string | null;
  csrFolder: string | null;
  matched: number;
  total: number;
  reason: "noTlsVhosts" | "noPattern" | null;
  warnings: string[];
}

export interface ServerScan {
  serverId: string;
  scannedAt: number;
  status: ScanStatus;
  apacheFound: boolean;
  serverRoot: string | null;
  sudoStatus: SudoStatus;
  vhosts: ScannedVhost[];
  folders: SchemeFolderEntry[];
  domains: SchemeDomainEntry[];
  warnings: string[];
  skipped: number;
}

export const defaultServerWarnDays = 30;
export const validServerName = (name: string) => !!name.trim() && [...name].length <= 200 && !/\p{Cc}/u.test(name);
export const validServerWarnDays = (days: number) => Number.isInteger(days) && days >= 1 && days <= 365;
export const validServerFolder = (path: string) => path.startsWith("/") && new TextEncoder().encode(path).length <= 4096
  && !/[\p{Cc}\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/u.test(path);

const validOptionalFolder = (path: unknown): path is string | undefined =>
  path === undefined || (typeof path === "string" && validServerFolder(path));

export function normalizeServerConnections(input: unknown): ServerConnection[] {
  if (!Array.isArray(input)) return [];
  const result: ServerConnection[] = [];
  const seen = new Set<string>();
  for (const entry of input) {
    if (!entry || typeof entry !== "object" || Array.isArray(entry)) continue;
    const config = entry as Record<string, unknown>;
    const { id, name, sessionId, sudo, schemeFolder: rawSchemeFolder, warnDays = defaultServerWarnDays } = config;
    const schemeFolder = config.layout === "nested" ? rawSchemeFolder ?? undefined : rawSchemeFolder;
    const nested = config.layout === "nested" && schemeFolder !== undefined;
    const keyFolder = nested ? config.keyFolder ?? undefined : undefined;
    const csrFolder = nested ? config.csrFolder ?? undefined : undefined;
    if (typeof id !== "string" || !/^[A-Za-z0-9_-]{1,64}$/.test(id) || seen.has(id)
      || typeof name !== "string" || !validServerName(name)
      || typeof sessionId !== "string" || !sessionId.trim() || /\p{Cc}/u.test(sessionId)
      || typeof sudo !== "boolean" || typeof warnDays !== "number" || !validServerWarnDays(warnDays)
      || !validOptionalFolder(schemeFolder) || !validOptionalFolder(keyFolder) || !validOptionalFolder(csrFolder)) continue;
    result.push({
      id, name: name.trim(), sessionId, sudo, warnDays,
      ...(schemeFolder === undefined ? {} : { schemeFolder }),
      ...(nested ? { layout: "nested" } : {}),
      ...(keyFolder === undefined ? {} : { keyFolder }),
      ...(csrFolder === undefined ? {} : { csrFolder }),
    });
    seen.add(id);
  }
  return result;
}

export function serverScanKey(connection: ServerConnection, revision: number, sessions: readonly SavedSession[]): string {
  const route = [];
  const seen = new Set<string>();
  let id: string | null | undefined = connection.sessionId;
  while (id && !seen.has(id)) {
    seen.add(id);
    const session = sessions.find(item => item.id === id);
    if (!session) break;
    const { kind, host, port, user, auth, sshOptions, jumpSessionId } = session;
    route.push([id, kind, host, port, user, auth.type, auth.type === "keyFile" ? auth.path : null, sshOptions, jumpSessionId ?? null]);
    id = jumpSessionId;
  }
  return JSON.stringify([connection, revision, route]);
}

export const serverScan = (server: ServerConnection, onPrompt: Channel<SshPrompt>) =>
  invoke<ServerScan>("server_certs_scan", { server, onPrompt });
export const planServerRenewal = (
  server: ServerConnection,
  onPrompt: Channel<SshPrompt>,
  target: RenewalTarget,
  period?: RenewalMonths,
) => invoke<RenewalPlan>("server_certs_renewal_plan", { server, onPrompt, target, period });

export const prepareServerRenewal = (
  server: ServerConnection,
  onPrompt: Channel<SshPrompt>,
  options: RenewalPrepareOptions,
) => invoke<PreparedRenewal>("server_certs_renewal_prepare", { ...options, server, onPrompt });

// ---- Install an imported renewal (server/renewal/install.rs, install/reload.rs, verify.rs) ----

/** New file or folder: path, permission bits and owner as the plan will create them. */
export interface InstallEntry { path: string; mode: number; uid: number; gid: number }
/** One changed config line; `after` null removes the line. */
export interface InstallEdit { line: number; vhost: string; directive: string; before: string; after: string | null }
export interface InstallConfigChange { file: string; sha256: string; edits: InstallEdit[] }
export interface InstallSymlinkChange { link: string; currentTarget: string; newTarget: string }
export interface InstallChecks { keyMatchesCertificate: boolean; namesMissing: string[]; notYetValid: boolean; expired: boolean }
/** vhost name and port the served certificate can be checked at. */
export interface InstallCheckTarget { serverName: string; port: number }

export interface InstallPlan {
  certificate: InstallEntry;
  chain: InstallEntry | null;
  createFolders: InstallEntry[];
  configChanges: InstallConfigChange[];
  symlinkChanges: InstallSymlinkChange[];
  backupDir: string;
  checks: InstallChecks;
  checkTargets: InstallCheckTarget[];
  /** Codes: the four SERVER_CERTS_INSTALL_* check results plus CLIENT_CA_KEPT, OLD_PERIOD_STILL_REFERENCED, LINK_SHARED_OUTSIDE_APACHE. */
  warnings: string[];
  sha256: string;
}

export interface InstallConfigtest { syntaxOk: boolean; output: string; warning?: string }
export interface InstallResult {
  backupDir: string;
  certificatePath: string;
  chainPath: string | null;
  changedFiles: string[];
  changedLinks: string[];
  configtest: InstallConfigtest;
  keyCheck: { ok: boolean };
  revertCommands: string[];
}
export interface ReloadResult { method: "systemctl" | "graceful"; configtest: InstallConfigtest; active: boolean }
export interface VerifyServed {
  served: boolean;
  expectedSha256: string;
  servedSha256: string | null;
  servedSerial: string | null;
  expectedSerial: string;
  hostMatch: HostMatch;
  handshakeError: string | null;
}

/** Arguments the install commands share; `certificatePem` is the leaf alone, `chainPem` the intermediates. */
export interface InstallOptions {
  target: RenewalTarget;
  period: RenewalMonths;
  keyPath: string;
  csrPath: string;
  certificatePem: string;
  chainPem: string | null;
  bundle: boolean;
}

export const installServerPlan = (server: ServerConnection, onPrompt: Channel<SshPrompt>, options: InstallOptions) =>
  invoke<InstallPlan>("server_certs_install_plan", { ...options, server, onPrompt });
export const installServerCertificate = (server: ServerConnection, onPrompt: Channel<SshPrompt>, options: InstallOptions, expect: InstallPlan) =>
  invoke<InstallResult>("server_certs_install", { ...options, expect, server, onPrompt });
export const reloadServerApache = (server: ServerConnection, onPrompt: Channel<SshPrompt>, backupDir: string) =>
  invoke<ReloadResult>("server_certs_reload", { server, onPrompt, backupDir });
/** TLS handshake from this machine to the saved SSH session's host; only on an explicit click. */
export const verifyServedCertificate = (sessionId: string, serverName: string, port: number, certificatePem: string) =>
  invoke<VerifyServed>("server_certs_verify_served", { sessionId, serverName, port, certificatePem });

/** Per-vhost warnings; the per-vhost "prepared renewal unreadable" repeats the global key folder warning and is hidden then. */
export function vhostWarningCodes(vhost: ScannedVhost, scanWarnings: readonly string[]): string[] {
  const hideUnreadable = scanWarnings.includes("SERVER_CERTS_KEY_FOLDER_UNREADABLE");
  return vhost.warnings.filter(code => code !== vhost.certificateError
    && !(hideUnreadable && code === "SERVER_CERTS_PREPARED_UNREADABLE"));
}

export const detectServerStore = (
  server: Required<Pick<ServerConnection, "id" | "name" | "sessionId" | "sudo" | "warnDays">>,
  onPrompt: Channel<SshPrompt>,
  run: number,
) => invoke<StoreSuggestion>("server_certs_detect_store", { server, onPrompt, run });
export const cancelServerDetect = (id: string, run: number) => invoke<void>("server_certs_cancel_detect", { id, run });
export const serverDisconnect = (id: string) => invoke<void>("server_certs_disconnect", { id });
export const serverDisconnectAll = () => invoke<void>("server_certs_disconnect_all");
export const serverSetPassword = (id: string, sessionId: string, password: string) =>
  invoke<void>("server_certs_set_password", { id, sessionId, password });
export const serverHasPassword = (id: string, sessionId: string) =>
  invoke<boolean>("server_certs_has_password", { id, sessionId });
export const serverDeletePassword = (id: string) => invoke<void>("server_certs_delete_password", { id });

export const serverErrorText = errorText;
export const sudoStatusText = (status: SudoStatus) => t(`server.sudo.${status}`);

/** Single line without NUL or line breaks, as sudo reads it from one prompt line. */
export const validServerPassword = (password: string) => password !== "" && !/[\r\n\0]/.test(password);

/** `apachectl -S` lists plain-HTTP vhosts too; only vhosts with TLS settings belong in the certificate list. */
export const isTlsVhost = (vhost: ScannedVhost) => vhost.certificateError !== null || vhost.tls.certificateFiles.length > 0
  || vhost.tls.sslEngine?.toLowerCase() === "on";
export const hiddenNonTlsCount = (scan: ServerScan) => scan.vhosts.filter(vhost => !isTlsVhost(vhost)).length;

export function vhostState(vhost: ScannedVhost): ExpiryState | "problem" {
  const badKey = ({ status }: KeyStatus) => status === "mismatch" || status === "invalid"
    || (status === "missing" && vhost.certificates.length > 0);
  if (badKey(vhost.key) || vhost.keys.some(badKey) || vhost.chain.status === "missing" || vhost.chain.status === "invalid"
    || !vhost.sanCoversName || vhost.certificateError !== null) return "problem";
  return vhost.expiryState ?? "ok";
}

const stateLabel = { ok: "cert.state.valid", warn: "cert.state.expiring", expired: "cert.state.expired", problem: "server.state.problem" } as const;
export const vhostStateText = (state: ReturnType<typeof vhostState>) => t(stateLabel[state]);
export const vhostName = (vhost: ScannedVhost) => vhost.tls.serverName ?? vhost.serverName;
export const vhostAliases = (vhost: ScannedVhost) => [...new Set([...(vhost.tls.serverName ? [vhost.serverName] : []),
  ...vhost.aliases, ...vhost.tls.aliases])].filter(name => name !== vhostName(vhost));

/** Problems other than expiry; the expiry badge covers that separately. */
export function vhostKeyProblem(vhost: ScannedVhost): boolean {
  const badKey = ({ status }: KeyStatus) => status === "mismatch" || status === "invalid"
    || (status === "missing" && vhost.certificates.length > 0);
  return badKey(vhost.key) || vhost.keys.some(badKey);
}

export const vhostChainProblem = (vhost: ScannedVhost) => vhost.chain.status === "missing" || vhost.chain.status === "invalid";

export function vhostHasProblem(vhost: ScannedVhost): boolean {
  return vhostKeyProblem(vhost) || vhostChainProblem(vhost) || !vhost.sanCoversName || vhost.certificateError !== null;
}

/** Expiry of the vhost's certificates; null when there is nothing to judge. */
export const vhostExpiry = (vhost: ScannedVhost): ExpiryState | null =>
  vhost.expiryState ?? (vhost.certificates.length > 0 ? "ok" : null);

export const vhostNeedsAction = (vhost: ScannedVhost) => vhostHasProblem(vhost) || (vhostExpiry(vhost) ?? "ok") !== "ok";

export const expiryStateText = (state: ExpiryState) => t(stateLabel[state]);

/** Mirrors `apache_hostname` in the backend: drops scheme, brackets and a numeric port. */
function hostOnly(name: string): string {
  const rest = name.includes("://") ? name.slice(name.indexOf("://") + 3) : name;
  const bracket = /^\[([^\]]*)\]/.exec(rest);
  if (bracket) return bracket[1];
  const colon = rest.indexOf(":");
  if (colon >= 0 && /^\d{1,5}$/.test(rest.slice(colon + 1)) && Number(rest.slice(colon + 1)) <= 65535) return rest.slice(0, colon);
  return rest;
}

const dnsValid = (value: string, wildcard: boolean) => {
  if (value.length > 253) return false;
  let domain = value;
  if (value.startsWith("*.")) {
    domain = value.slice(2);
    if (!wildcard || !domain.includes(".")) return false;
  }
  return domain.split(".").every(label => /^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$/.test(label));
};

/** Mirrors `san_covers` in the backend: exact match, or `*.rest` covering exactly one leftmost label. */
function sanCovers(san: string, rawName: string): boolean {
  const name = hostOnly(rawName);
  if (/^(\d{1,3}\.){3}\d{1,3}$/.test(name) || name.includes(":")) return san.startsWith("IP:") && san.slice(3).toLowerCase() === name.toLowerCase();
  if (!san.startsWith("DNS:")) return false;
  const pattern = san.slice(4).replace(/\.$/, "");
  const host = name.replace(/\.$/, "");
  if (/[*?]/.test(name)) return host.toLowerCase() === pattern.toLowerCase();
  if (!dnsValid(pattern, true)) return false;
  if (pattern.startsWith("*.")) {
    const dot = host.indexOf(".");
    return dot > 0 && pattern.slice(2).toLowerCase() === host.slice(dot + 1).toLowerCase();
  }
  return pattern.toLowerCase() === host.toLowerCase();
}

/** Names of the vhost that at least one of its certificates does not cover; empty without certificates. */
export function uncoveredNames(vhost: ScannedVhost): string[] {
  if (vhost.certificates.length === 0) return [];
  const seen = new Set<string>();
  const names: string[] = [];
  for (const raw of [vhostName(vhost), ...vhost.aliases, ...vhost.tls.aliases]) {
    const name = hostOnly(raw.trim());
    if (!name || seen.has(name.toLowerCase())) continue;
    seen.add(name.toLowerCase());
    names.push(name);
  }
  return names.filter(name => !vhost.certificates.every(cert => cert.sans.some(san => sanCovers(san, name))));
}

export function filterServerVhosts(scan: ServerScan, query: string, onlyProblems: boolean): ScannedVhost[] {
  const search = query.trim().toLowerCase();
  return scan.vhosts.filter(vhost => {
    if (!isTlsVhost(vhost)) return false;
    if (onlyProblems && !vhostNeedsAction(vhost)) return false;
    return !search || [vhostName(vhost), ...vhostAliases(vhost), vhost.file, String(vhost.port),
      ...vhost.certificates.flatMap(cert => [cert.subjectCn, cert.issuer, ...cert.sans])]
      .some(value => value?.toLowerCase().includes(search));
  });
}

export const SERVER_SORT_MODES = ["urgency", "expiry", "name"] as const;
export type ServerSortMode = typeof SERVER_SORT_MODES[number];
export const defaultServerSort: ServerSortMode = "urgency";

/** Earliest notAfter of the vhost's certificates; Infinity without any. */
const earliestExpiry = (vhost: ScannedVhost) => vhost.certificates.length > 0
  ? Math.min(...vhost.certificates.map(cert => cert.notAfter)) : Infinity;

/** 1 = expired or expiring, 2 = valid with a problem, 3 = valid without problems. */
const urgencyTier = (vhost: ScannedVhost) => {
  const expiry = vhostExpiry(vhost);
  return expiry === "expired" || expiry === "warn" ? 1 : vhostHasProblem(vhost) ? 2 : 3;
};

/** Returns a sorted copy; vhosts without a date come last, ties fall back to the name. */
export function sortServerVhosts(vhosts: readonly ScannedVhost[], mode: ServerSortMode = defaultServerSort): ScannedVhost[] {
  const byName = (a: ScannedVhost, b: ScannedVhost) => vhostName(a).localeCompare(vhostName(b));
  const byDate = (a: ScannedVhost, b: ScannedVhost) => {
    const x = earliestExpiry(a), y = earliestExpiry(b);
    return x === y ? 0 : x < y ? -1 : 1;
  };
  const compare = mode === "name" ? byName
    : mode === "expiry" ? (a: ScannedVhost, b: ScannedVhost) => byDate(a, b) || byName(a, b)
      : (a: ScannedVhost, b: ScannedVhost) => urgencyTier(a) - urgencyTier(b) || byDate(a, b) || byName(a, b);
  return [...vhosts].sort(compare);
}

/** Rows for the overview's tab-separated clipboard list. */
export function serverExpiryLines(scan: ServerScan, now: number, serverName = scan.serverId, warnDays = defaultServerWarnDays): string[] {
  return scan.vhosts.flatMap(vhost => vhost.certificates.map(cert => {
    const remaining = cert.notAfter - now;
    const state = vhostState(vhost) === "problem" ? "problem" : remaining < 0 ? "expired" : remaining <= warnDays * 86400 ? "warn" : "ok";
    return [expiryListCell(vhostName(vhost)), expiryListCell(t("server.section", { name: serverName })),
      formatDate(cert.notAfter), vhostStateText(state)].join("\t");
  }));
}
