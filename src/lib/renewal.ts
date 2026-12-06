import type { Channel } from "@tauri-apps/api/core";
import { t } from "../i18n";
import { errorCode, errorText } from "./backendError";
import {
  archiveStoreFolder, createLocalRenewal, importRenewalCertificate, organizationPayload, profileOrg, requestFieldError,
  sortProfiles, type RenewalImportResult, type KeyKind, type LocalRenewalResult, type OrgForm, type RenewalRecordDetails, type StoreEntry,
} from "./certs";
import type { CertOrgProfile } from "./settings";
import {
  defaultServerWarnDays, isTlsVhost, prepareServerRenewal, serverErrorText,
  type CertificateSummary, type PreparedRenewal, type RenewalExpect, type RenewalKey, type RenewalMonths, type RenewalPlan,
  type RenewalTarget, type SchemeMonth, type ServerConnection, type ServerScan,
} from "./servers";
import type { SshPrompt } from "./ssh";

// ---- Period ----

export const monthValue = ([year, month]: SchemeMonth) => `${year}-${String(month).padStart(2, "0")}`;

/** "YYYY-MM" (the value of a month input) as a month; anything else is null. */
export function parseMonth(value: string): SchemeMonth | null {
  const match = /^(\d{4})-(0[1-9]|1[0-2])$/.exec(value.trim());
  if (!match || Number(match[1]) < 1970) return null;
  return [Number(match[1]), Number(match[2])];
}

export const periodProblem = (from: SchemeMonth | null, to: SchemeMonth | null): "invalid" | "order" | null =>
  !from || !to ? "invalid" : from[0] * 12 + from[1] > to[0] * 12 + to[1] ? "order" : null;

/** Delay between the last edit of a month input and the re-plan on the server (no SSH call per keystroke). */
export const PERIOD_DEBOUNCE_MS = 400;

export type PeriodEdit =
  | { kind: "invalid" | "order" }
  /** The inputs show the period the loaded plan was built for: nothing to load. */
  | { kind: "same" }
  | { kind: "load"; period: RenewalMonths };

/** What an edit of the month inputs means for the plan: an error, no change, or a re-plan with this period. */
export function periodEdit(fromText: string, toText: string, planned: RenewalMonths | null): PeriodEdit {
  const from = parseMonth(fromText), to = parseMonth(toText);
  const problem = periodProblem(from, to);
  if (problem || !from || !to) return { kind: problem ?? "invalid" };
  if (planned && monthValue(planned.from) === monthValue(from) && monthValue(planned.to) === monthValue(to)) return { kind: "same" };
  return { kind: "load", period: { from, to } };
}

/** Error text of a period edit, or "". */
export const periodErrorText = (edit: PeriodEdit) =>
  edit.kind === "invalid" ? t("renewal.period.invalid") : edit.kind === "order" ? t("renewal.period.order") : "";

// ---- Passphrase (local mode) ----

/** State of the optional key passphrase; submit only with "off" or "ok". */
export function passphraseState(on: boolean, passphrase: string, repeat: string): "off" | "missing" | "mismatch" | "ok" {
  if (!on) return "off";
  if (!passphrase) return "missing";
  return passphrase === repeat ? "ok" : "mismatch";
}

// ---- Key and organisation choices ----

export interface RenewalKeyChoice { id: string; label: string; key: RenewalKey }
export const RENEWAL_KEY_CHOICES: readonly RenewalKeyChoice[] = [
  { id: "rsa-2048", label: "RSA 2048", key: { kind: "rsa", bits: 2048 } },
  { id: "rsa-3072", label: "RSA 3072", key: { kind: "rsa", bits: 3072 } },
  { id: "rsa-4096", label: "RSA 4096", key: { kind: "rsa", bits: 4096 } },
  { id: "ec-p256", label: "ECDSA P-256", key: { kind: "ec", curve: "P-256" } },
  { id: "ec-p384", label: "ECDSA P-384", key: { kind: "ec", curve: "P-384" } },
];
export const DEFAULT_RENEWAL_KEY = "rsa-3072";

/** The plan's suggestion as a choice id; unsupported sizes or curves fall back to RSA 3072. */
export function suggestedKeyId(plan: Pick<RenewalPlan, "suggestedKey">): string {
  const { suggestedKey } = plan;
  const found = RENEWAL_KEY_CHOICES.find(({ key }) => key.kind === suggestedKey.kind
    && (key.kind === "rsa" ? suggestedKey.kind === "rsa" && key.bits === suggestedKey.bits
      : suggestedKey.kind === "ec" && key.curve === suggestedKey.curve));
  return found?.id ?? DEFAULT_RENEWAL_KEY;
}
export const renewalKey = (id: string): RenewalKey =>
  (RENEWAL_KEY_CHOICES.find(choice => choice.id === id) ?? RENEWAL_KEY_CHOICES.find(choice => choice.id === DEFAULT_RENEWAL_KEY)!).key;

/** Key in the shape of the local request command. */
export const localKey = (key: RenewalKey): { kind: KeyKind; bits: 2048 | 3072 | 4096 | null } =>
  key.kind === "rsa" ? { kind: "rsa", bits: key.bits } : { kind: key.curve === "P-384" ? "p384" : "p256", bits: null };

export interface OrgOption { id: string; label: string; org: OrgForm | null }
export const NO_ORG = "none";
export const CERT_ORG = "certificate";

/** "Kein Profil", the organisation of the old certificate (when it has one) and the saved profiles with an organisation. */
export function orgOptions(subject: OrgForm, profiles: readonly CertOrgProfile[]): OrgOption[] {
  const options: OrgOption[] = [{ id: NO_ORG, label: t("cert.req.profile.none"), org: null }];
  if (subject.organization.trim()) options.push({ id: CERT_ORG, label: t("renewal.org.certificate", { name: subject.organization.trim() }), org: subject });
  for (const profile of sortProfiles(profiles)) {
    if (profile.organization.trim()) options.push({ id: `profile:${profile.name}`, label: profile.name, org: profileOrg(profile) });
  }
  return options;
}
/** DV certificates (no subject O) start on "Kein Profil", all others on their own organisation. */
export const defaultOrgId = (subject: OrgForm) => subject.organization.trim() ? CERT_ORG : NO_ORG;

// Same set as the backend (server/renewal/prepare.rs is_format_char): invisible format and bidi characters.
const FORMAT_CHARS = /[\u00AD\u061C\u180E\u200B-\u200F\u202A-\u202E\u2060-\u2064\u2066-\u206F\uFEFF\uFFF9-\uFFFB]/u;

/**
 * Backend limit for the O of a server request: non-empty after trimming, up to 64 characters,
 * no control or format characters, quotes or backslashes. null (no organisation) is valid.
 */
export function validRenewalOrg(value: string | null): boolean {
  if (value === null) return true;
  const trimmed = value.trim();
  return trimmed !== "" && [...trimmed].length <= 64 && !/[\p{Cc}"\\]/u.test(value) && !FORMAT_CHARS.test(value);
}
/** Organisation sent to the server; an empty one is null (the backend rejects ""). */
export const serverOrganization = (org: OrgForm | null): string | null => org?.organization.trim() || null;

// ---- Plan ----

const OPENSSL_MISSING = "SERVER_CERTS_RENEWAL_OPENSSL_MISSING";
const BLOCKING_WARNINGS = ["SERVER_CERTS_WRITE_UNSAFE_PATH", "SERVER_CERTS_RENEWAL_PERIOD_EXISTS", OPENSSL_MISSING];

/** Plan warnings (error codes) that make a server preparation impossible. */
export function planBlockers(plan: RenewalPlan): string[] {
  const codes = plan.warnings.filter(code => BLOCKING_WARNINGS.includes(code));
  if (!plan.openssl.available && !codes.includes(OPENSSL_MISSING)) codes.push(OPENSSL_MISSING);
  return [...new Set(codes)];
}
export const planNotes = (plan: RenewalPlan): string[] =>
  [...new Set(plan.warnings.filter(code => !BLOCKING_WARNINGS.includes(code)))];

const PERIOD_EXISTS = "SERVER_CERTS_RENEWAL_PERIOD_EXISTS";

/** Text of one blocking plan warning; an existing period that the scan found as prepared gets the specific hint. */
export function blockerText(code: string, plan: Pick<RenewalPlan, "period">, preparedPeriods: readonly string[] = []): string {
  return code === PERIOD_EXISTS && preparedPeriods.includes(plan.period.name) ? t("renewal.block.prepared") : serverErrorText(code);
}

/** Why the server preparation cannot start, or null. Local mode (no recognised store layout) is not covered. */
export function serverPrepareBlock(plan: RenewalPlan, preparedPeriods: readonly string[] = []): string | null {
  if (plan.layout === "none") return t("renewal.block.layout");
  const [first] = planBlockers(plan);
  if (first) return blockerText(first, plan, preparedPeriods);
  if (!plan.keyPath || !plan.csrPath) return t("renewal.block.targets");
  return null;
}

export function expectFromPlan(plan: RenewalPlan): RenewalExpect | null {
  if (!plan.keyPath || !plan.csrPath) return null;
  return { periodName: plan.period.name, keyPath: plan.keyPath, csrPath: plan.csrPath, names: plan.names, create: plan.create.map(entry => entry.path) };
}

export const certTarget = (cert: Pick<CertificateSummary, "path" | "fingerprintSha256">): RenewalTarget =>
  ({ certificatePath: cert.path, fingerprintSha256: cert.fingerprintSha256 });

// ---- Prepare (server and local mode) ----

/** What the success view shows, for both modes. */
export interface PreparedView {
  mode: "server" | "local";
  recordFolder: string;
  csrPem: string;
  csrPath: string;
  keyPath: string;
  period: string | null;
  warnings: string[];
}

export type PrepareOutcome =
  | { kind: "ok"; view: PreparedView }
  | { kind: "changed"; message: string }
  | { kind: "error"; message: string };

export async function runServerPrepare(args: {
  server: ServerConnection; onPrompt: Channel<SshPrompt>; plan: RenewalPlan; target: RenewalTarget;
  key: RenewalKey; organization: string | null; storeBase: string; project?: string;
}): Promise<PrepareOutcome> {
  const { server, onPrompt, plan, target, key, organization, storeBase, project } = args;
  const expect = expectFromPlan(plan);
  if (!expect) return { kind: "error", message: t("renewal.block.targets") };
  try {
    const result: PreparedRenewal = await prepareServerRenewal(server, onPrompt, {
      target, period: { from: plan.period.from, to: plan.period.to }, expect, key, subjectOrg: organization,
      store: project ? { base: storeBase, project } : { base: storeBase },
    });
    return { kind: "ok", view: {
      mode: "server", recordFolder: result.recordFolder, csrPem: result.csrPem, csrPath: result.csrPath, keyPath: result.keyPath,
      period: result.period.name, warnings: result.warnings,
    } };
  } catch (reason) {
    const message = serverErrorText(reason);
    return errorCode(reason) === "SERVER_CERTS_RENEWAL_CHANGED" ? { kind: "changed", message } : { kind: "error", message };
  }
}

/** Record of a local renewal: no server paths, the key is created on this machine. */
export function localRecordDetails(server: Pick<ServerConnection, "id" | "name">, target: RenewalTarget, plan: Pick<RenewalPlan, "names" | "orderOptions">): RenewalRecordDetails {
  return {
    serverId: server.id, serverName: server.name, certificatePath: target.certificatePath, previousFingerprintSha256: target.fingerprintSha256,
    layout: "none", domainFolder: null, period: null,
    remote: { keyPath: null, csrPath: null, certFolder: null, previousFiles: { certificate: null, key: null, chain: null } },
    names: plan.names, orderOptions: plan.orderOptions,
  };
}

export async function runLocalRenewal(args: {
  server: ServerConnection; plan: RenewalPlan; target: RenewalTarget; key: RenewalKey; org: OrgForm | null; passphrase: string; baseDir: string;
  create?: typeof createLocalRenewal;
}): Promise<PrepareOutcome> {
  const { server, plan, target, key, org, passphrase, baseDir, create = createLocalRenewal } = args;
  try {
    const result: LocalRenewalResult = await create({
      baseDir, project: null, names: plan.names, organization: org ? organizationPayload(org) : null, key: localKey(key),
      passphrase: passphrase === "" ? null : passphrase, renewal: localRecordDetails(server, target, plan),
    });
    return { kind: "ok", view: {
      mode: "local", recordFolder: result.folder, csrPem: result.csrPem, csrPath: result.csrPath, keyPath: result.keyPath, period: null, warnings: [],
    } };
  } catch (reason) {
    const field = requestFieldError(reason);
    return { kind: "error", message: field ? field.message : errorText(reason) };
  }
}

// ---- Import ----

const dnsName = (value: string) => value.replace(/^DNS:/i, "").replace(/\.$/, "").toLowerCase();

/** Names in the certificate that the request did not contain (info only, not a warning). */
export function extraCertificateNames(sans: readonly string[], expected: readonly string[] | undefined): string[] {
  if (!expected?.length) return [];
  const known = new Set(expected.map(dnsName));
  return sans.filter(san => !known.has(dnsName(san))).map(san => san.replace(/^DNS:/i, ""));
}

export type ImportOutcome =
  | { kind: "ok"; result: RenewalImportResult }
  | { kind: "exists" }
  | { kind: "error"; message: string };

export async function runImport(args: {
  folder: string; sources: string[]; expectedNames?: string[]; write: boolean; overwrite?: boolean;
  run?: typeof importRenewalCertificate;
}): Promise<ImportOutcome> {
  const { folder, sources, expectedNames, write, overwrite = false, run = importRenewalCertificate } = args;
  try {
    const result = await run({ folder, sources, ...(expectedNames?.length ? { expectedNames } : {}), write, overwrite });
    return { kind: "ok", result };
  } catch (reason) {
    if (errorCode(reason) === "CERT_IMPORT_EXISTS") return { kind: "exists" };
    return { kind: "error", message: errorText(reason) };
  }
}

// ---- Discard ----

/** Server paths of a prepared renewal as the record stores them. */
export interface RenewalRemotePaths { keyPath: string | null; csrPath: string | null }

/** Parent folder of a POSIX path; null for paths without a folder part. */
export function posixDirname(path: string): string | null {
  const trimmed = path.replace(/\/+$/, "");
  const index = trimmed.lastIndexOf("/");
  if (index < 0) return null;
  return index === 0 ? "/" : trimmed.slice(0, index);
}

/** Single-quoted POSIX shell word; a quote inside becomes '\\''. */
export const shellQuote = (value: string) => `'${value.replace(/'/g, `'\\''`)}'`;

/** Distinct period folders of key and CSR (nested layout: two folders, flat: one). */
export function remotePeriodFolders(remote: RenewalRemotePaths): string[] {
  const folders = [remote.keyPath, remote.csrPath].flatMap(path => {
    const folder = path ? posixDirname(path) : null;
    return folder && folder !== "/" ? [folder] : [];
  });
  return [...new Set(folders)];
}

/** Lexical normalisation for comparing server paths: duplicate slashes, "." and ".." resolve (symlinks stay invisible here). */
export function samePathForm(path: string): string {
  const absolute = path.startsWith("/");
  const parts: string[] = [];
  for (const part of path.split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") {
      if (parts.length && parts[parts.length - 1] !== "..") parts.pop();
      else if (!absolute) parts.push(part);
      continue;
    }
    parts.push(part);
  }
  return (absolute ? "/" : "") + parts.join("/");
}

/** Scan warnings that mean the Apache configuration was not seen completely. */
const INCOMPLETE_SCAN = new Set(["SERVER_CERTS_DUMP_UNAVAILABLE", "SERVER_CERTS_DUMP_FAILED", "SERVER_CERTS_READ_LIMIT"]);

/**
 * Every certificate, key, chain and CA file path any scanned vhost configures (normalised, see samePathForm).
 * Null when the configuration was not seen completely (unreadable or unparsable vhost, unexpanded macro or
 * include, vhost without its own certificate or key directive, skipped vhosts, failed dump): then nothing is known to be unused.
 */
export function livePaths(scan: Pick<ServerScan, "vhosts"> & Partial<Pick<ServerScan, "status" | "skipped" | "warnings">>): Set<string> | null {
  if ((scan.status !== undefined && scan.status !== "ok") || (scan.skipped ?? 0) > 0
    || (scan.warnings ?? []).some(code => INCOMPLETE_SCAN.has(code))) return null;
  const live = new Set<string>();
  for (const vhost of scan.vhosts) {
    const tls = vhost.tls;
    // Without its own certificate or key directive (or unread) a TLS vhost may use files from the main
    // configuration, which the scan does not list. Plain HTTP vhosts use no certificate files.
    const inherited = isTlsVhost(vhost) && (tls.certificateFiles.length === 0 || tls.certificateKeyFiles.length === 0);
    // An unread or unparsable block has empty TLS fields and would otherwise pass as plain HTTP.
    const unread = tls.certificateFiles.length === 0 && (!!vhost.certificateError || vhost.warnings.length > 0);
    if (tls.unresolved || inherited || unread) return null;
  }
  for (const vhost of scan.vhosts) {
    const tls = vhost.tls;
    for (const path of [...tls.certificateFiles, ...tls.certificateKeyFiles, ...tls.certificateChainFiles, ...tls.caCertificateFiles]) {
      if (path) live.add(samePathForm(path));
    }
  }
  return live;
}

/** Live paths of a server snapshot; null when there is none or it belongs to an older scan key (server not checked). */
export function snapshotLivePaths(snapshot: { key: string; scan: ServerScan } | undefined, currentKey: string | undefined): Set<string> | null {
  return snapshot && currentKey !== undefined && snapshot.key === currentKey ? livePaths(snapshot.scan) : null;
}

/** Splits server paths into those safe to list in commands and those Apache uses live (input order, no duplicates). */
export function splitLivePaths(paths: readonly string[], live: ReadonlySet<string> | null): { free: string[]; live: string[] } {
  const unique = [...new Set(paths)];
  if (!live) return { free: unique, live: [] };
  return {
    free: unique.filter(path => !live.has(samePathForm(path))),
    live: unique.filter(path => live.has(samePathForm(path))),
  };
}

/** True when a live path sits in this folder or below it. */
const holdsLivePath = (folder: string, live: ReadonlySet<string>) => {
  const prefix = samePathForm(folder).replace(/\/+$/, "") + "/";
  for (const path of live) if (path.startsWith(prefix)) return true;
  return false;
};

export interface DiscardPlan {
  /** Files that get an rm command. */
  files: string[];
  /** Folders that get an rmdir command. */
  folders: string[];
  /** Files Apache uses live: shown with a warning, never in a command. */
  live: string[];
  commands: string;
}

/**
 * Shell commands the user runs on the server themselves; Werkterm removes nothing there.
 * With `live` (from a server scan), files Apache uses and folders holding such a file get no command.
 */
export function discardPlan(remote: RenewalRemotePaths | readonly RenewalRemotePaths[], live: ReadonlySet<string> | null = null): DiscardPlan {
  const list: readonly RenewalRemotePaths[] = Array.isArray(remote) ? remote : [remote as RenewalRemotePaths];
  // Without a current server scan nothing is known about live use: show paths, but no commands.
  if (!live) return { files: [], folders: [], live: [], commands: "" };
  const split = splitLivePaths(list.flatMap(item => [item.keyPath, item.csrPath].filter((path): path is string => !!path)), live);
  const folders = [...new Set(list.flatMap(remotePeriodFolders))].filter(folder => !live || !holdsLivePath(folder, live));
  return {
    files: split.free, folders, live: split.live,
    commands: [...split.free.map(path => `rm -- ${shellQuote(path)}`), ...folders.map(folder => `rmdir -- ${shellQuote(folder)}`)].join("\n"),
  };
}

export function discardShellCommands(remote: RenewalRemotePaths, live: ReadonlySet<string> | null = null): string {
  return discardPlan(remote, live).commands;
}

export interface DiscardResult { archivedTo: string }

/** Archives the local record folder (restorable). Never touches the server. */
export async function runDiscard(args: { recordFolder: string; baseDir: string }): Promise<DiscardResult> {
  return { archivedTo: await archiveStoreFolder(args.baseDir, args.recordFolder) };
}

// ---- Which certificates have a prepared renewal ----

/** Certificate in its warn period or expired: the prepare button is shown prominently. */
export const inWarnPeriod = (cert: Pick<CertificateSummary, "daysLeft">, warnDays: number | undefined) =>
  cert.daysLeft <= (warnDays ?? defaultServerWarnDays);

const certNames = (cert: CertificateSummary) => new Set([
  ...cert.sans.filter(san => /^DNS:/i.test(san)).map(dnsName), ...(cert.subjectCn ? [cert.subjectCn.toLowerCase()] : []),
]);

/**
 * Local request folders of a server renewal of this connection (by id, not display name) that have no certificate yet.
 * The recorded certificate path must match; only records without one fall back to overlapping names.
 */
export function openRenewalEntries(cert: CertificateSummary, connection: Pick<ServerConnection, "id">, entries: readonly StoreEntry[]): StoreEntry[] {
  return matchingRecords(cert, connection, entries).filter(entry => !entry.certificate);
}

/** Server records of this connection that belong to the certificate (by recorded path, else by names); installed ones are done and left out. */
function matchingRecords(cert: CertificateSummary, connection: Pick<ServerConnection, "id">, entries: readonly StoreEntry[]): StoreEntry[] {
  const names = certNames(cert);
  return entries.filter(entry => {
    const renewal = entry.renewal;
    if (renewal?.mode !== "server" || renewal.serverId !== connection.id || renewal.installed) return false;
    if (renewal.certificatePath) return renewal.certificatePath === cert.path;
    return [...(entry.csr?.names ?? []), entry.domain].some(name => names.has(dnsName(name)));
  });
}

/**
 * The records the row works with: open requests and imported certificates not yet installed.
 * A record whose period the server shows as prepared comes first, so status, import, discard and install all use the same one.
 */
export function renewalRecords(cert: CertificateSummary, connection: Pick<ServerConnection, "id">, entries: readonly StoreEntry[]): StoreEntry[] {
  const records = matchingRecords(cert, connection, entries);
  const serverPeriods = cert.preparedPeriods.map(item => item.period);
  const onServer = (entry: StoreEntry) => !!entry.renewal?.period && serverPeriods.includes(entry.renewal.period);
  return [...records.filter(onServer), ...records.filter(entry => !onServer(entry))];
}

export interface RenewalStatus {
  /** Period names, newest data first: local records, then periods the scan found on the server. */
  periods: string[];
  /** Local folder to import into or discard; null when the scan found a period but no local record exists. */
  entry: StoreEntry | null;
}

export function renewalStatus(cert: CertificateSummary, connection: Pick<ServerConnection, "id">, entries: readonly StoreEntry[]): RenewalStatus | null {
  const serverPeriods = cert.preparedPeriods.map(item => item.period);
  const entry = renewalRecords(cert, connection, entries)[0] ?? null;
  const periods = [...new Set([...(entry?.renewal?.period ? [entry.renewal.period] : []), ...serverPeriods])];
  return periods.length || entry ? { periods, entry } : null;
}

/** Server paths recorded when the renewal was prepared; null when the record has none. */
export function recordPaths(entry: Pick<StoreEntry, "renewal">): RenewalRemotePaths | null {
  const renewal = entry.renewal;
  return renewal && (renewal.keyPath || renewal.csrPath) ? { keyPath: renewal.keyPath, csrPath: renewal.csrPath } : null;
}

/** Key and CSR paths of the prepared period: from the local record, else as the server scan found them. */
export function preparedPaths(cert: Pick<CertificateSummary, "preparedPeriods">, entry: Pick<StoreEntry, "renewal">): RenewalRemotePaths | null {
  const recorded = recordPaths(entry);
  if (recorded) return recorded;
  const period = entry.renewal?.period;
  const found = period ? cert.preparedPeriods.find(item => item.period === period) : undefined;
  return found ? { keyPath: found.keyPath, csrPath: found.csrPath } : null;
}

/** A renewal can be discarded only while its folder holds no certificate; afterwards the server key may be in use. */
export const canDiscardRenewal = (entry: Pick<StoreEntry, "renewal" | "certificate">) => !!entry.renewal && !entry.certificate && !entry.renewal.installed;

// ---- Server records live in their server section ----

/**
 * Splits the store entries: a server-mode renewal whose server connection still exists belongs to that server's section (byServer),
 * everything else (local mode, no renewal, deleted server connection) stays in the local list. Input order is kept.
 */
export function splitServerRecords(entries: readonly StoreEntry[], connectionIds: Iterable<string>): { local: StoreEntry[]; byServer: Map<string, StoreEntry[]> } {
  const known = new Set(connectionIds);
  const local: StoreEntry[] = [];
  const byServer = new Map<string, StoreEntry[]>();
  for (const entry of entries) {
    const renewal = entry.renewal;
    if (renewal?.mode === "server" && known.has(renewal.serverId)) {
      const list = byServer.get(renewal.serverId) ?? [];
      list.push(entry);
      byServer.set(renewal.serverId, list);
    } else local.push(entry);
  }
  return { local, byServer };
}

/**
 * Records of this server that no certificate row shows. A row shows the first of renewalRecords for its certificate
 * (status, import, discard and install all use that one); everything else - installed records, records without a matching
 * certificate, further records of the same certificate - is returned. Without certificate rows (scan loading, failed, not loaded) all records.
 */
export function recordsWithoutRow(certs: readonly CertificateSummary[], connection: Pick<ServerConnection, "id">, records: readonly StoreEntry[]): StoreEntry[] {
  const shown = new Set<string>();
  for (const cert of certs) {
    const first = renewalRecords(cert, connection, records)[0];
    if (first) shown.add(first.path);
  }
  return records.filter(entry => entry.renewal?.mode === "server" && entry.renewal.serverId === connection.id && !shown.has(entry.path));
}
