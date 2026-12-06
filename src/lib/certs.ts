import { invoke } from "@tauri-apps/api/core";
import { currentLocale, hasText, t, tp, type TextKey } from "../i18n";
import { errorCode, errorText, parseBackendError } from "./backendError";
import { isValidProjectName, normalizeProjectName, validateProjectName, PROJECT_NAME_MAX, type CertOverviewView, type GroupMode, type ProjectProblem, type SortDirection, type SortKey } from "./certProject";
import type { CertOrgProfile } from "./settings";

export { isValidProjectName, normalizeProjectName, validateProjectName, PROJECT_NAME_MAX, type GroupMode, type ProjectProblem, type SortDirection, type SortKey };

// Shapes of the backend structs in src-tauri/src/certs (view/fetch: snake_case on the wire; request and store: camelCase).
export type CertStatus = "valid" | "expiring" | "expired" | "not_yet_valid";
export type SelfSigned = "verified" | "name_only" | "no";

export interface CertInfo {
  parse_error: boolean;
  subject: string;
  issuer: string;
  serial: string;
  version: number;
  not_before: number;
  not_after: number;
  status: CertStatus;
  days_left: number;
  days_until_valid: number | null;
  sans: string[];
  sans_truncated: boolean;
  subject_key_id: string | null;
  authority_key_id: string | null;
  key_usage: string[];
  extended_key_usage: string[];
  is_ca: boolean;
  path_len: number | null;
  public_key: string;
  signature_algorithm: string;
  self_signed: SelfSigned;
  sha1: string;
  sha256: string;
  /** First O, L, ST and C of the subject (missing = ""). Optional: older fixtures and backends omit it. */
  subject_org?: SubjectOrg;
}
export interface CsrView { subject: string; sans: string[]; public_key: string; signature_algorithm: string; signature_valid: boolean; subject_org?: SubjectOrg }
export interface CertView { kind: "certificates" | "csr"; certificates: CertInfo[]; csr: CsrView | null; contains_private_key: boolean; skipped_blocks: number; chain_ordered: boolean }
export type HostMatch = "san" | "common_name_only" | "none";
export interface FetchResult {
  host: string; port: number; address: string;
  tls_version: string | null; cipher_suite: string | null; handshake_error: string | null;
  certificates: CertInfo[]; host_match: HostMatch; chain_ordered: boolean;
}

/** Where a certificate file is read from; set by the file browser's context menu. */
export type CertSource =
  | { kind: "file"; path: string }
  | { kind: "remote"; id: number; path: string; sessionTitle?: string }
  | { kind: "wsl"; distro: string; path: string };

export function sourceLabel(source: CertSource): string {
  const title = source.kind === "wsl" ? source.distro : source.kind === "remote" ? source.sessionTitle : undefined;
  return title ? `${title}: ${source.path}` : source.path;
}

// ---- Display helpers ----

export const formatDateTime = (seconds: number): string => new Date(seconds * 1000).toLocaleString(currentLocale());
export const formatDate = (seconds: number): string => new Date(seconds * 1000).toLocaleDateString(currentLocale());

export type Tone = "ok" | "warn" | "bad";
/** Badge text and tone for the validity status (expired is red, expiring and not yet valid are yellow). */
export function statusBadge(cert: Pick<CertInfo, "status" | "days_left" | "days_until_valid" | "not_before">): { tone: Tone; text: string } {
  switch (cert.status) {
    case "valid": return { tone: "ok", text: t("cert.status.valid") };
    case "expiring": return { tone: "warn", text: tp("cert.status.expiring", Math.max(0, cert.days_left)) };
    case "expired": return { tone: "bad", text: tp("cert.status.expired", Math.max(1, -cert.days_left)) };
    case "not_yet_valid": return { tone: "warn", text: t("cert.status.notYetValid", { date: formatDateTime(cert.not_before) }) };
  }
}

/** Extracts the common name from the backend's x509-parser display string. */
export function commonName(subject: string): string {
  const value = /(?:^|, )CN=(.*?)(?=, |$)/.exec(subject)?.[1];
  return value || subject;
}

export const hostMatchTone: Record<HostMatch, Tone> = { san: "ok", common_name_only: "warn", none: "bad" };

// ---- Viewing ----

export type ViewOutcome = { kind: "ok"; view: CertView } | { kind: "password"; wrong: boolean } | { kind: "error"; message: string };

/** Opens a certificate source; a PKCS#12 password prompt is a regular outcome, not an error. */
export async function openCertView(source: CertSource, password?: string): Promise<ViewOutcome> {
  const secret = password ?? null;
  try {
    const view = source.kind === "file" ? await invoke<CertView>("cert_view_file", { path: source.path, password: secret })
      : source.kind === "remote" ? await invoke<CertView>("cert_view_remote", { id: source.id, path: source.path, password: secret })
        : await invoke<CertView>("cert_view_wsl", { distro: source.distro, path: source.path, password: secret });
    return { kind: "ok", view };
  } catch (reason: unknown) {
    const code = errorCode(reason);
    if (code === "CERT_P12_PASSWORD_REQUIRED" || code === "CERT_P12_PASSWORD_WRONG") return { kind: "password", wrong: code === "CERT_P12_PASSWORD_WRONG" };
    return { kind: "error", message: errorText(reason) };
  }
}

// ---- Paths ----

/** Joins with the separator of the path's platform: backslash only for drive-letter and UNC paths (a POSIX path may contain backslashes in names). */
export function joinPath(base: string, name: string): string {
  return `${base.replace(/[\\/]+$/, "")}${pathSeparator(base)}${name}`;
}
/** Separator of the platform a path comes from: backslash for drive-letter and UNC paths, else slash. */
export const pathSeparator = (base: string): string => /^[A-Za-z]:[\\/]|^\\\\/.test(base) ? "\\" : "/";

// ---- Names ----

/** Backend limit is 100 names including the domain itself, so 99 extra names fit. */
export const MAX_EXTRA_NAMES = 99;
export type NameProblem = "required" | "punycode" | "invalid";
export const normalizeName = (value: string): string => value.trim().toLowerCase();

/** Client-side check of a DNS name; `allowWildcard` accepts a leading "*." (extra names of a multi-domain request). */
export function validateName(value: string, allowWildcard = false): NameProblem | null {
  const name = normalizeName(value);
  if (!name) return "required";
  if ([...name].some(character => character.charCodeAt(0) > 127)) return "punycode";
  const host = allowWildcard && name.startsWith("*.") ? name.slice(2) : name;
  if (host.length > 253) return "invalid";
  return host.split(".").every(label => /^[a-z0-9_]([a-z0-9_-]{0,61}[a-z0-9_])?$/.test(label)) ? null : "invalid";
}
export const nameProblemText = (problem: NameProblem): string =>
  problem === "required" ? t("cert.req.error.domainRequired") : problem === "punycode" ? t("cert.req.error.punycode") : t("cert.req.error.domainInvalid");

/** Appends an extra name; blanks, duplicates (case-insensitive) and anything beyond the limit leave the list unchanged. */
export function addExtraName(list: readonly string[], value: string): string[] {
  const name = normalizeName(value);
  if (!name || list.length >= MAX_EXTRA_NAMES || list.some(item => normalizeName(item) === name)) return [...list];
  return [...list, name];
}
export const removeExtraName = (list: readonly string[], index: number): string[] => list.filter((_, position) => position !== index);

// ---- Certificate request ----

export type RequestKind = "single" | "multi" | "wildcard";
export type KeyKind = "rsa" | "p256" | "p384";
export interface KeyChoice { id: string; kind: KeyKind; bits: 2048 | 3072 | 4096 | null; label: string; recommended?: boolean }
export const KEY_CHOICES: KeyChoice[] = [
  { id: "rsa-3072", kind: "rsa", bits: 3072, label: "RSA 3072", recommended: true },
  { id: "rsa-2048", kind: "rsa", bits: 2048, label: "RSA 2048" },
  { id: "rsa-4096", kind: "rsa", bits: 4096, label: "RSA 4096" },
  { id: "p256", kind: "p256", bits: null, label: "ECDSA P-256" },
  { id: "p384", kind: "p384", bits: null, label: "ECDSA P-384" },
];
export const DEFAULT_KEY_CHOICE = "rsa-3072";

export interface OrgForm { organization: string; locality: string; state: string; country: string }
export const emptyOrg = (): OrgForm => ({ organization: "", locality: "", state: "", country: "" });
/** Organisation part of a certificate or CSR subject (first O, L, ST, C; missing = ""); same shape as the request form. */
export type SubjectOrg = OrgForm;
export const isCountryCode = (value: string): boolean => value.trim() === "" || /^[A-Za-z]{2}$/.test(value.trim());

/** Backend organisation object: blank fields are omitted, all blank means null. */
export function organizationPayload(org: OrgForm): Partial<OrgForm> | null {
  const entries = (Object.keys(org) as (keyof OrgForm)[]).map(key => [key, key === "country" ? org[key].trim().toUpperCase() : org[key].trim()] as const).filter(([, value]) => value !== "");
  return entries.length ? Object.fromEntries(entries) as Partial<OrgForm> : null;
}

/** The domain as the request uses it: trimmed, lowercase; a wildcard request accepts a typed leading "*." and drops it. */
export function requestDomain(kind: RequestKind, domain: string): string {
  const base = normalizeName(domain);
  return kind === "wildcard" && base.startsWith("*.") ? base.slice(2) : base;
}

/** Names the request will contain, mirroring the backend: wildcard is "*.d" and "d"; no "www." added to a www domain; duplicates dropped case-insensitively. */
export function requestNames(kind: RequestKind, domain: string, includeWww: boolean, extraNames: readonly string[]): string[] {
  const base = requestDomain(kind, domain);
  if (!base) return [];
  const names = kind === "wildcard" ? [`*.${base}`, base]
    : kind === "single" ? (includeWww && !base.startsWith("www.") ? [base, `www.${base}`] : [base])
      : [base, ...extraNames.map(normalizeName)];
  const seen = new Set<string>();
  const result: string[] = [];
  for (const name of names) {
    if (!name || seen.has(name)) continue;
    seen.add(name); result.push(name);
  }
  return result;
}

/** Folder name stem: the domain, or "wildcard.<domain>" for a wildcard request. */
export const folderStem = (kind: RequestKind, domain: string): string => kind === "wildcard" ? `wildcard.${requestDomain(kind, domain)}` : requestDomain(kind, domain);
export const requestFolderName = (kind: RequestKind, domain: string, date: string): string => `${folderStem(kind, domain)}-${date}`;

/** Local date as YYYY-MM-DD; only for the folder-name preview (the backend computes the real date itself). */
export function localDate(now: Date = new Date()): string {
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

export interface RequestForm {
  baseDir: string; kind: RequestKind; domain: string; includeWww: boolean; extraNames: string[];
  org: OrgForm; key: KeyChoice; passphrase: string;
  /** Project folder inside the main folder; null or missing means directly in the main folder. */
  project?: string | null;
}
export interface KeyDescription { algorithm: string; bits: number; encrypted: boolean; publicKeyPem: string; spkiSha256: string }
export interface RequestResult { folder: string; keyPath: string; csrPath: string; csrPem: string; subject: string; names: string[]; keyDescription: KeyDescription }

export type RequestTarget = "domain" | "extra" | "country" | "key" | "baseDir" | "organization" | "locality" | "state" | "passphrase" | "project";
export type RequestOutcome =
  | { kind: "ok"; result: RequestResult }
  | { kind: "field"; target: RequestTarget; message: string; index?: number }
  | { kind: "error"; message: string };

/** Maps the detail of CERT_INVALID_INPUT from cert_request_create to the input it belongs to; other details stay a general error. */
export function requestFieldError(reason: unknown, extraNames: readonly string[] = []): Extract<RequestOutcome, { kind: "field" }> | null {
  const error = parseBackendError(reason);
  if (error?.code !== "CERT_INVALID_INPUT") return null;
  switch (error.detail) {
    case "domain": return { kind: "field", target: "domain", message: t("cert.req.error.domainInvalid") };
    case "punycode": return { kind: "field", target: "domain", message: t("cert.req.error.punycode") };
    case "country": return { kind: "field", target: "country", message: t("cert.req.error.country") };
    case "key": return { kind: "field", target: "key", message: t("cert.req.error.key") };
    case "base_dir": return { kind: "field", target: "baseDir", message: t("cert.req.error.baseDir") };
    case "organization": case "locality": case "state": return { kind: "field", target: error.detail as "organization" | "locality" | "state", message: t("cert.req.error.text") };
    case "passphrase": return { kind: "field", target: "passphrase", message: t("cert.req.error.passphrase") };
    case "project": return { kind: "field", target: "project", message: t("cert.project.error.invalid") };
    case "project_missing": return { kind: "field", target: "project", message: t("cert.project.error.missing") };
    case "sans": {
      const raw = error.args.index;
      const index = raw !== undefined && Number.isInteger(Number(raw)) ? Number(raw) : undefined;
      const name = index !== undefined ? extraNames[index] : undefined;
      return { kind: "field", target: "extra", index: name !== undefined ? index : undefined, message: name !== undefined ? t("cert.req.error.sansAt", { name }) : t("cert.req.error.sans") };
    }
    default: return null;
  }
}

export async function createRequest(form: RequestForm): Promise<RequestOutcome> {
  const extraNames = form.kind === "multi" ? form.extraNames.map(normalizeName) : [];
  try {
    const result = await invoke<RequestResult>("cert_request_create", { request: {
      baseDir: form.baseDir, kind: form.kind, domain: requestDomain(form.kind, form.domain), includeWww: form.includeWww, extraNames,
      organization: organizationPayload(form.org), key: { kind: form.key.kind, bits: form.key.bits },
      passphrase: form.passphrase === "" ? null : form.passphrase,
      project: form.project ? normalizeProjectName(form.project) : null,
    } });
    return { kind: "ok", result };
  } catch (reason: unknown) {
    const field = requestFieldError(reason, extraNames);
    if (field) return field;
    if (parseBackendError(reason)?.code === "CERT_INVALID_INPUT" && parseBackendError(reason)?.detail === "folder_exhausted") return { kind: "error", message: t("cert.req.error.folderExhausted") };
    return { kind: "error", message: errorText(reason) };
  }
}

// ---- Certificate store (main folder) ----

export interface StoreCsr { file: string; names: string[]; keyDescription: string; subjectOrg?: SubjectOrg }
export interface StoreKey { file: string; encrypted: boolean }
export interface StoreCertificate {
  file: string; subject: string; issuer: string; notAfter: number; notBefore: number; names: string[];
  selfSigned: SelfSigned; matchesRequest: boolean | null; sha256?: string; subjectOrg?: SubjectOrg;
}
export interface StoreEntry {
  renewal?: {
    mode: "server" | "local";
    /** Stable id of the server connection; the name is only for display. */
    serverId: string; serverName: string;
    /** Server path of the certificate the renewal replaces. */
    certificatePath: string;
    period: string | null; keyOnServer: boolean;
    /** Server paths of the prepared key and CSR from the renewal record. */
    keyPath: string | null; csrPath: string | null;
    /** Set once the certificate was installed on the server: the record is no open renewal any more. `at` is Unix seconds. */
    installed?: { at: number; serverId: string; certificatePath: string; backupDir: string };
  };
  folderName: string; path: string; domain: string; created: string | null;
  /** Project folder the entry lies in; null directly in the main folder. */
  project: string | null;
  csr: StoreCsr | null; key: StoreKey | null; certificate: StoreCertificate | null; errors: { file: string; code: string }[];
}
export interface StoreList { entries: StoreEntry[]; truncated: boolean; projects: string[] }
export interface StoreArchiveList extends StoreList { archived: true; root: string | null }

export const listStore = (baseDir: string) => invoke<StoreList>("cert_store_list", { baseDir });
export interface StoreRemoveInfo {
  requests: number;
  keys: number;
  certificates: number;
  unknown: number;
  validCertificates: { folder: string; notAfter: number; sha256: string }[];
}

export const archiveStoreFolder = (baseDir: string, path: string) => invoke<string>("cert_store_archive", { baseDir, path });
export const listStoreArchive = (baseDir: string) => invoke<StoreArchiveList>("cert_store_archive_list", { baseDir });
export const restoreStoreFolder = (baseDir: string, path: string) => invoke<string>("cert_store_restore", { baseDir, path });
export const deleteArchivedStoreFolder = (baseDir: string, path: string) => invoke<void>("cert_store_delete_archived", { baseDir, path });
export const storeRemoveInfo = (baseDir: string, path: string) => invoke<StoreRemoveInfo>("cert_store_remove_info", { baseDir, path });

// ---- Certificate renewal (record folder, import) ----

export interface RenewalRecordPeriod { name: string; from: [number, number]; to: [number, number] }
/** Details of `werkterm-renewal.json`; the backend rejects unknown fields and paths outside the recognised layout. */
export interface RenewalRecordDetails {
  serverId: string;
  serverName: string;
  certificatePath: string;
  previousFingerprintSha256: string;
  layout: "nested" | "flat" | "none";
  domainFolder: string | null;
  period: RenewalRecordPeriod | null;
  remote: {
    keyPath: string | null; csrPath: string | null; certFolder: string | null;
    previousFiles: { certificate: string | null; key: string | null; chain: string | null };
  };
  names: string[];
  orderOptions: string[];
}
export interface LocalRenewalRequest {
  baseDir: string;
  project: string | null;
  names: string[];
  organization: Partial<OrgForm> | null;
  key: { kind: KeyKind; bits: 2048 | 3072 | 4096 | null };
  /** Held in memory for the one call only; never stored or logged. */
  passphrase: string | null;
  renewal: RenewalRecordDetails;
}
export interface LocalRenewalResult extends RequestResult { recordFile: string }
export const createLocalRenewal = (request: LocalRenewalRequest) =>
  invoke<LocalRenewalResult>("cert_renewal_create_local", { request });

export type ImportWarning = "chain_incomplete" | "chain_expired" | "leaf_not_current" | "names_missing" | "older_leaf_ignored";
export interface ImportInput { folder: string; sources: string[]; expectedNames?: string[]; write: boolean; overwrite: boolean }
export interface ImportCertificate { subject: string; issuer: string; sha256: string }
export interface RenewalImportResult {
  leaf: ImportCertificate & { sans: string[]; notBefore: number; notAfter: number };
  chain: ImportCertificate[];
  excludedRoots: { subject: string; sha256: string }[];
  duplicates: number;
  ignored: { name: string; reason: string }[];
  ignoredMore: number;
  written: string | null;
  warnings: ImportWarning[];
}
export const importRenewalCertificate = (input: ImportInput) => invoke<RenewalImportResult>("cert_renewal_import", { input });
/** Imported certificate (leaf) and intermediate chain of a server-mode renewal record folder, as canonical PEM. */
export const loadRenewalInstallMaterial = (entry: Pick<StoreEntry, "path">) =>
  invoke<{ certificatePem: string; chainPem: string | null; certificateFile: string }>("cert_renewal_install_material", { folder: entry.path })
    .then(({ certificatePem, chainPem }) => ({ certificatePem, chainPem }));

export interface RenewalInstalledMark { serverId: string; certificatePath: string; backupDir: string }
/** Marks the local record folder as installed on the server (the backend adds the time). */
export const markRenewalInstalled = (folder: string, installed: RenewalInstalledMark) =>
  invoke<void>("cert_renewal_mark_installed", { folder, installed });

export function archiveErrorText(reason: unknown): string {
  const error = parseBackendError(reason);
  if (error?.code === "CERT_INVALID_INPUT") {
    if (error.detail === "base_dir") return t("cert.req.error.baseDir");
    if (error.detail === "too_large") return t("cert.archive.error.tooLarge");
    if (error.detail === "folder_exhausted") return t("cert.archive.error.folderExhausted");
    if (error.detail === "folder") return t("cert.archive.error.folder");
  }
  return projectErrorText(reason, "move");
}

/** Names of the project folders only (cheap; for the request form). Names are compared exactly, case-sensitively. */
export const listProjects = (baseDir: string) => invoke<string[]>("cert_store_projects", { baseDir });
/** Creates a project folder in the main folder and returns its absolute path. */
export const createProject = (baseDir: string, name: string) => invoke<string>("cert_store_create_project", { baseDir, name: normalizeProjectName(name) });
/** Moves an entry folder into a project (null: back into the main folder) and returns the new path. `folder` is the entry's absolute path. */
export const moveToProject = (baseDir: string, folder: string, project: string | null) => invoke<string>("cert_store_move", { baseDir, folder, project: project ? normalizeProjectName(project) : null });

export const projectProblemText = (problem: ProjectProblem): string =>
  problem === "length" ? t("cert.project.error.length", { max: PROJECT_NAME_MAX }) : t(`cert.project.error.${problem}` as TextKey);
/** Readable text of a failed project command; EXISTS means a project (create) or a folder in the target (move). */
export function projectErrorText(reason: unknown, context: "create" | "move"): string {
  const error = parseBackendError(reason);
  if (error?.code === "EXISTS") return t(context === "move" ? "cert.project.error.moveExists" : "cert.project.error.exists");
  if (error?.code === "CERT_INVALID_INPUT") {
    if (error.detail === "reserved") return t("cert.project.error.reserved");
    if (error.detail === "same_place") return t("cert.project.error.samePlace");
    if (error.detail === "project") return t("cert.project.error.invalid");
    if (error.detail === "project_missing") return t("cert.project.error.missing");
    if (error.detail === "folder") return t("cert.project.error.notRequest");
  }
  if (error?.code === "CERT_FAILED" && error.detail === "noreplace_unsupported") return t("cert.project.error.noReplace");
  return errorText(reason);
}
// watch and unwatch run strictly one after the other: a slow watch must not be overtaken by the unwatch of a closed dialog.
let watchQueue: Promise<unknown> = Promise.resolve();
function serialised<T>(task: () => Promise<T>): Promise<T> {
  const run = watchQueue.then(task, task);
  watchQueue = run.catch(() => undefined);
  return run;
}
export const watchStore = (baseDir: string) => serialised(() => invoke<void>("cert_store_watch", { baseDir }));
export const unwatchStore = () => serialised(() => invoke<void>("cert_store_unwatch"));
export const STORE_CHANGED_EVENT = "cert-store-changed";

/** Hands out request numbers so that only the newest answer is applied (stale answers of an old folder are dropped). */
export function createLatestGuard() {
  let current = 0;
  return { next: (): number => ++current, isCurrent: (id: number): boolean => id === current, invalidate: (): void => { current++; } };
}

/** Runs one attempt and always calls `clear` afterwards, so passwords never outlive it (success, failure or throw). */
export async function finishAttempt<T>(run: () => Promise<T>, clear: () => void): Promise<T> {
  try { return await run(); } finally { clear(); }
}

export const EXPIRING_DAYS = 30;
export type EntryStateKind = "pending" | "valid" | "expiring" | "expired" | "mismatch" | "notYetValid" | "certOnly" | "empty";
export interface EntryState { kind: EntryStateKind; tone: Tone | "neutral"; daysLeft: number | null }

/** Whole days until `notAfter` (negative once expired). */
export const daysUntil = (notAfter: number, nowSeconds: number): number => Math.floor((notAfter - nowSeconds) / 86400);

export function expiryState(notAfter: number, nowSeconds: number) {
  const daysLeft = daysUntil(notAfter, nowSeconds);
  if (notAfter < nowSeconds) return { kind: "expired", tone: "bad", daysLeft } as const;
  if (daysLeft <= EXPIRING_DAYS) return { kind: "expiring", tone: "warn", daysLeft } as const;
  return { kind: "valid", tone: "ok", daysLeft } as const;
}

/** Problems win over the plain states: expired, then key mismatch, then not yet valid, then expiring soon. */
export function entryState(entry: StoreEntry, nowSeconds: number): EntryState {
  const certificate = entry.certificate;
  if (!certificate) {
    return entry.csr || entry.key ? { kind: "pending", tone: "neutral", daysLeft: null } : { kind: "empty", tone: "neutral", daysLeft: null };
  }
  const expiry = expiryState(certificate.notAfter, nowSeconds);
  const { daysLeft } = expiry;
  if (expiry.kind === "expired") return expiry;
  if (certificate.matchesRequest === false) return { kind: "mismatch", tone: "bad", daysLeft };
  if (certificate.notBefore > nowSeconds) return { kind: "notYetValid", tone: "warn", daysLeft };
  if (expiry.kind === "expiring") return expiry;
  return { kind: entry.csr ? "valid" : "certOnly", tone: "ok", daysLeft };
}

const stateRank: Record<EntryStateKind, number> = { expired: 0, mismatch: 1, expiring: 2, notYetValid: 2, valid: 3, certOnly: 3, pending: 4, empty: 5 };

export interface SortSpec { key: SortKey; direction: SortDirection }
const byName = (a: StoreEntry, b: StoreEntry): number => a.domain.localeCompare(b.domain) || a.folderName.localeCompare(b.folderName);

/**
 * "attention": problems first, then by expiry date; open requests (newest first) and empty folders last (descending reverses all of it).
 * Other keys sort by that value; entries without it (no certificate, no date) always come last, whatever the direction. Ties go by domain.
 */
export function sortEntries(entries: readonly StoreEntry[], spec: SortSpec, nowSeconds: number): StoreEntry[] {
  const sign = spec.direction === "desc" ? -1 : 1;
  if (spec.key === "attention") {
    const keyed = entries.map(entry => ({ entry, rank: stateRank[entryState(entry, nowSeconds).kind] }));
    keyed.sort((a, b) => {
      if (a.rank !== b.rank) return sign * (a.rank - b.rank);
      const left = a.entry.certificate?.notAfter; const right = b.entry.certificate?.notAfter;
      if (left !== undefined && right !== undefined && left !== right) return sign * (left - right);
      if (left === undefined && right === undefined && a.entry.created !== b.entry.created) return sign * (b.entry.created ?? "").localeCompare(a.entry.created ?? "");
      return sign * byName(a.entry, b.entry);
    });
    return keyed.map(item => item.entry);
  }
  const value = (entry: StoreEntry): number | string | null =>
    spec.key === "expiry" ? entry.certificate?.notAfter ?? null
      : spec.key === "issued" ? entry.certificate?.notBefore ?? null
        : spec.key === "requested" ? entry.created : entry.domain;
  return [...entries].sort((a, b) => {
    const left = value(a); const right = value(b);
    if (left === null && right !== null) return 1;
    if (left !== null && right === null) return -1;
    if (left !== null && right !== null && left !== right) {
      return sign * (typeof left === "number" && typeof right === "number" ? left - right : String(left).localeCompare(String(right)));
    }
    return byName(a, b);
  });
}

const problemKinds: readonly EntryStateKind[] = ["expired", "expiring", "mismatch", "notYetValid"];
export const needsAttention = (state: EntryState): boolean => problemKinds.includes(state.kind);

/** Case-insensitive search in domain, names, folder name and project; `onlyProblems` keeps expired, expiring, mismatching and not yet valid entries. */
export function filterEntries(entries: readonly StoreEntry[], filter: { query: string; onlyProblems: boolean }, nowSeconds: number): StoreEntry[] {
  const query = filter.query.trim().toLowerCase();
  return entries.filter(entry => {
    if (filter.onlyProblems && !needsAttention(entryState(entry, nowSeconds))) return false;
    if (!query) return true;
    const haystack = [entry.domain, entry.folderName, entry.project ?? "", ...(entry.certificate?.names ?? []), ...(entry.csr?.names ?? [])];
    return haystack.some(text => text.toLowerCase().includes(query));
  });
}

export interface EntryGroup { key: string; label: string; entries: StoreEntry[] }
const stateOrder: readonly EntryStateKind[] = ["expired", "mismatch", "expiring", "notYetValid", "valid", "certOnly", "pending", "empty"];

/**
 * Splits entries into sections, keeping the given order inside each. "none" yields one unlabelled section.
 * project: named projects alphabetically (`knownProjects` appear even when empty), then "no project";
 * expiryMonth: expired first, then months ascending, then "no certificate"; state: by severity.
 */
export function groupEntries(entries: readonly StoreEntry[], mode: GroupMode, nowSeconds: number, locale: string = currentLocale(), knownProjects: readonly string[] = []): EntryGroup[] {
  if (mode === "none") return entries.length ? [{ key: "all", label: "", entries: [...entries] }] : [];
  const groups = new Map<string, EntryGroup & { order: string }>();
  const add = (key: string, label: string, order: string, entry?: StoreEntry) => {
    let group = groups.get(key);
    if (!group) { group = { key, label, entries: [], order }; groups.set(key, group); }
    if (entry) group.entries.push(entry);
  };
  if (mode === "project") {
    for (const name of knownProjects.filter(isValidProjectName)) add(`project:${name}`, name, "1");
    for (const entry of entries) {
      if (entry.project) add(`project:${entry.project}`, entry.project, "1", entry);
      else add("project-none", t("cert.project.none"), "2", entry);
    }
  } else if (mode === "expiryMonth") {
    const format = new Intl.DateTimeFormat(locale, { month: "long", year: "numeric" });
    for (const entry of entries) {
      const certificate = entry.certificate;
      if (!certificate) { add("month-none", t("cert.group.noCertificate"), "3", entry); continue; }
      if (entryState(entry, nowSeconds).kind === "expired") { add("month-expired", t("cert.state.expired"), "0", entry); continue; }
      const date = new Date(certificate.notAfter * 1000);
      // Six digits: year 10000 (local time) must still sort after 9999.
      const month = `${String(date.getFullYear()).padStart(6, "0")}-${String(date.getMonth() + 1).padStart(2, "0")}`;
      add(`month:${month}`, format.format(date), `1${month}`, entry);
    }
  } else {
    for (const entry of entries) {
      const kind = entryState(entry, nowSeconds).kind;
      add(`state:${kind}`, t(`cert.state.${kind}` as TextKey), String(stateOrder.indexOf(kind)).padStart(2, "0"), entry);
    }
  }
  const compare = (a: { order: string; label: string }, b: { order: string; label: string }): number =>
    mode === "project" && a.order === "1" && b.order === "1" ? a.label.localeCompare(b.label, locale, { sensitivity: "base" }) || a.label.localeCompare(b.label)
      : a.order < b.order ? -1 : a.order > b.order ? 1 : 0;
  return [...groups.values()].sort(compare).map(({ order: _order, ...group }) => group);
}

/** The overview model: filter, sort and group in one go. `visible` follows the order of the sections. */
export function buildOverview(entries: readonly StoreEntry[], view: CertOverviewView, query: string, nowSeconds: number, knownProjects: readonly string[], locale: string = currentLocale()): { groups: EntryGroup[]; visible: StoreEntry[] } {
  const filtering = query.trim() !== "" || view.onlyProblems;
  const sorted = sortEntries(filterEntries(entries, { query, onlyProblems: view.onlyProblems }, nowSeconds), { key: view.sort, direction: view.direction }, nowSeconds);
  // Empty projects only show while nothing is filtered.
  const groups = groupEntries(sorted, view.group, nowSeconds, locale, filtering ? [] : knownProjects);
  return { groups, visible: groups.flatMap(group => group.entries) };
}

export interface EntrySummary { expired: number; expiring: number; valid: number; pending: number; mismatch: number }
/** Counts per state; "valid" includes certificate-only folders, not yet valid and empty folders are not counted. */
export function summarize(entries: readonly StoreEntry[], nowSeconds: number): EntrySummary {
  const result: EntrySummary = { expired: 0, expiring: 0, valid: 0, pending: 0, mismatch: 0 };
  for (const entry of entries) {
    const kind = entryState(entry, nowSeconds).kind;
    if (kind === "expired" || kind === "expiring" || kind === "pending" || kind === "mismatch") result[kind]++;
    else if (kind === "valid" || kind === "certOnly") result.valid++;
  }
  return result;
}
/** "2 abgelaufen · 3 laufen in 30 Tagen ab · 12 gültig"; only parts with a count above zero. */
export function summaryText(summary: EntrySummary): string {
  const parts: string[] = [];
  if (summary.expired) parts.push(tp("cert.summary.expired", summary.expired));
  if (summary.mismatch) parts.push(tp("cert.summary.mismatch", summary.mismatch));
  if (summary.expiring) parts.push(tp("cert.summary.expiring", summary.expiring, { days: EXPIRING_DAYS }));
  if (summary.valid) parts.push(tp("cert.summary.valid", summary.valid));
  if (summary.pending) parts.push(tp("cert.summary.pending", summary.pending));
  return parts.join(" · ");
}

// A leading formula character (or tab/CR/LF) needs an apostrophe to paste as plain text in spreadsheets.
export const expiryListCell = (value: string) => (/^[=+\-@\t\r\n]/.test(value) ? `'${value}` : value).replace(/[\t\r\n]+/g, " ");

/** Tab-separated list for the clipboard (pastes into spreadsheets): header, then one line per entry in the given order. */
export function expiryListText(entries: readonly StoreEntry[], nowSeconds: number, locale: string = currentLocale()): string {
  const lines = [[t("cert.req.domain"), t("cert.project.label"), t("cert.overview.validUntil"), t("cert.list.state")].join("\t")];
  for (const entry of entries) {
    const until = entry.certificate ? new Date(entry.certificate.notAfter * 1000).toLocaleDateString(locale) : "";
    lines.push([expiryListCell(entry.domain), expiryListCell(entry.project ?? ""), until, t(`cert.state.${entryState(entry, nowSeconds).kind}` as TextKey)].join("\t"));
  }
  return lines.join("\n");
}

// ---- Organisation profiles ----

export const sortProfiles = (profiles: readonly CertOrgProfile[]): CertOrgProfile[] =>
  [...profiles].sort((a, b) => a.name.localeCompare(b.name, currentLocale(), { sensitivity: "base" }) || a.name.localeCompare(b.name));
export const defaultProfile = (profiles: readonly CertOrgProfile[]): CertOrgProfile | undefined => profiles.find(item => item.isDefault);
export const profileOrg = (profile: CertOrgProfile): OrgForm => ({ organization: profile.organization, locality: profile.locality, state: profile.state, country: profile.country });
/** Marks exactly one profile as default (null clears it). */
export const setDefaultProfile = (profiles: readonly CertOrgProfile[], name: string | null): CertOrgProfile[] =>
  profiles.map(({ isDefault: _old, ...rest }) => rest.name === name ? { ...rest, isDefault: true } : rest);
/** First profile (alphabetically) linked to the project; project names are compared exactly, case-sensitively. */
export const profileForProject = (profiles: readonly CertOrgProfile[], project: string): CertOrgProfile | undefined =>
  project ? sortProfiles(profiles).find(item => item.project === project) : undefined;
export type ProfileNameProblem = "required" | "duplicate";
/** Names are unique case-insensitively; `current` is the profile being edited (it may keep its own name). */
export function profileNameProblem(name: string, profiles: readonly CertOrgProfile[], current?: string): ProfileNameProblem | null {
  const wanted = name.trim().toLowerCase();
  if (!wanted) return "required";
  return profiles.some(item => item.name.toLowerCase() === wanted && item.name !== current) ? "duplicate" : null;
}

// ---- Profile matching and assignment ----

const ORG_KEYS = ["organization", "locality", "state", "country"] as const;
type MaybeOrg = Partial<SubjectOrg> | null | undefined;
/** Comparison form of one value: NFC, trimmed, inner whitespace collapsed, lower case (country: trimmed, upper case). */
const orgToken = (key: keyof SubjectOrg, value: string | undefined): string => {
  const text = (value ?? "").normalize("NFC").trim();
  return key === "country" ? text.toUpperCase() : text.replace(/\s+/g, " ").toLowerCase();
};
/** False when all four values are empty: such a subject never matches a profile. */
export const hasOrgData = (subject: MaybeOrg): boolean => ORG_KEYS.some(key => orgToken(key, subject?.[key]) !== "");
/** All four values equal after normalisation. An empty profile value matches only an empty or missing subject value. */
export const orgMatches = (subject: MaybeOrg, profile: SubjectOrg): boolean =>
  hasOrgData(subject) && ORG_KEYS.every(key => orgToken(key, subject?.[key]) === orgToken(key, profile[key]));
/** Matching profiles, best first: linked to `project`, then the default profile, then by name. */
export function matchingProfiles(subject: MaybeOrg, profiles: readonly CertOrgProfile[], project?: string | null): CertOrgProfile[] {
  if (!hasOrgData(subject)) return [];
  const rank = (item: CertOrgProfile) => project && item.project === project ? 0 : item.isDefault ? 1 : 2;
  return profiles.filter(item => orgMatches(subject, item))
    .sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name, currentLocale(), { sensitivity: "base" }) || a.name.localeCompare(b.name));
}
/** Organisation data of a store entry: the CSR's if it has any, else the certificate's. */
export function entrySubjectOrg(entry: Pick<StoreEntry, "csr" | "certificate">): SubjectOrg | undefined {
  const fromCsr = entry.csr?.subjectOrg;
  return hasOrgData(fromCsr) ? fromCsr : entry.certificate?.subjectOrg;
}
/** Key of the stored profile choice for a folder: "project/folder" or just "folder". */
export const assignmentKey = (project: string | null | undefined, folderName: string): string => project ? `${project}/${folderName}` : folderName;
export const entryAssignmentKey = (entry: Pick<StoreEntry, "project" | "folderName">): string => assignmentKey(entry.project, entry.folderName);

export type ProfileResolution =
  | { kind: "manual"; profile: CertOrgProfile }
  | { kind: "manualNone" }
  | { kind: "auto"; profile: CertOrgProfile; more: number }
  | { kind: "unmatched"; canSave: boolean }
  | { kind: "noData" };
/**
 * Which profile an entry shows. `assignment`: the stored choice (a profile name, "" = explicitly none, undefined = automatic).
 * A stored name that no longer exists is ignored.
 */
export function resolveEntryProfile(subject: MaybeOrg, profiles: readonly CertOrgProfile[], project: string | null | undefined, assignment: string | undefined): ProfileResolution {
  if (assignment === "") return { kind: "manualNone" };
  const chosen = assignment === undefined ? undefined : profiles.find(item => item.name === assignment);
  if (chosen) return { kind: "manual", profile: chosen };
  if (!hasOrgData(subject)) return { kind: "noData" };
  const [first, ...rest] = matchingProfiles(subject, profiles, project);
  return first ? { kind: "auto", profile: first, more: rest.length } : { kind: "unmatched", canSave: !!subject && orgSaveProblem({ organization: "", locality: "", state: "", country: "", ...subject }) === null };
}

export type ProfileAssignments = Record<string, string>;
/** What happened to a profile besides the list change, so the stored choices can follow in the same settings update. */
export type ProfileChange = { kind: "rename"; from: string; to: string } | { kind: "delete"; name: string };
/** Stored choice of one key; only own keys count, so a folder named "constructor" never reads a prototype member. */
export const profileAssignment = (assignments: ProfileAssignments, key: string): string | undefined =>
  Object.prototype.hasOwnProperty.call(assignments, key) ? assignments[key] : undefined;
/** Sets (profile name or "") or removes (undefined = automatic) the choice of one key. */
export function setProfileAssignment(assignments: ProfileAssignments, key: string, value: string | undefined): ProfileAssignments {
  const { [key]: _old, ...rest } = assignments;
  return value === undefined ? rest : { ...rest, [key]: value };
}
/** A renamed profile keeps its assignments. */
export function renameAssignedProfile(assignments: ProfileAssignments, from: string, to: string): ProfileAssignments {
  if (from === to) return assignments;
  return Object.fromEntries(Object.entries(assignments).map(([key, value]) => [key, value === from ? to : value]));
}
/** A deleted profile leaves its entries on automatic. */
export const dropProfileAssignments = (assignments: ProfileAssignments, name: string): ProfileAssignments =>
  Object.fromEntries(Object.entries(assignments).filter(([, value]) => value !== name));
/** Archived entries leave the main store: their choices go, a restored folder starts on automatic. */
export function dropAssignmentKeys(assignments: ProfileAssignments, keys: readonly string[]): ProfileAssignments {
  const drop = new Set(keys);
  return Object.fromEntries(Object.entries(assignments).filter(([key]) => !drop.has(key)));
}
/** An entry that moved to another project keeps its choice under the new key; a stale choice already stored under the new key is dropped either way. */
export function moveAssignmentKey(assignments: ProfileAssignments, from: string, to: string): ProfileAssignments {
  if (from === to) return assignments;
  const { [from]: value, [to]: _stale, ...rest } = assignments;
  return Object.prototype.hasOwnProperty.call(assignments, from) ? { ...rest, [to]: value } : rest;
}

export interface MovedLocation { project: string | null; folderName: string }
/**
 * Where a moved entry lies according to the path the backend returned: directly in the main folder (project null) or in a project folder.
 * Without a usable path the requested project and the old folder name apply.
 */
export function movedLocation(_baseDir: string, newPath: unknown, requested: string | null, folderName: string): MovedLocation {
  if (typeof newPath !== "string") return { project: requested, folderName };
  const parts = newPath.replace(/[\\/]+/g, "/").replace(/\/$/, "").split("/");
  const name = parts[parts.length - 1];
  if (!name || parts.length < 2) return { project: requested, folderName };
  // A move into the main folder has no project; otherwise the parent folder of the new path is the project.
  return { project: requested === null ? null : parts[parts.length - 2], folderName: name };
}

/** "Muster GmbH · Berlin · DE": the non-empty values in the order O, L, ST, C. */
export const orgSummary = (subject: MaybeOrg): string => ORG_KEYS.map(key => (subject?.[key] ?? "").trim()).filter(Boolean).join(" · ");

export type NewProfileResult = { ok: true; profile: CertOrgProfile } | { ok: false; problem: "required" | "duplicate" | "country" | "length" | "limit" };
/** Longest O, L or ST a saved profile keeps (settings normalisation cuts longer values, so the profile would no longer match). */
export const PROFILE_FIELD_MAX = 64;
/** Why organisation data cannot become a profile as it is (null: it can): a country that is no two-letter code, or an O, L or ST that the settings would cut. */
export const orgSaveProblem = (subject: SubjectOrg): "country" | "length" | null =>
  !isCountryCode(subject.country) ? "country"
    : [subject.organization, subject.locality, subject.state].some(value => value.trim().length > PROFILE_FIELD_MAX) ? "length" : null;
/** Profile taken over from certificate data; checks like the request tab does (name, country code, profile limit) and refuses values the settings would cut. */
export function buildProfileFromSubject(name: string, subject: SubjectOrg, profiles: readonly CertOrgProfile[], max: number): NewProfileResult {
  const trimmed = name.trim().slice(0, 64);
  const problem = profileNameProblem(trimmed, profiles);
  if (problem) return { ok: false, problem };
  const unsavable = orgSaveProblem(subject);
  if (unsavable) return { ok: false, problem: unsavable };
  if (profiles.length >= max) return { ok: false, problem: "limit" };
  return { ok: true, profile: { name: trimmed, organization: subject.organization.trim(), locality: subject.locality.trim(), state: subject.state.trim(), country: subject.country.trim().toUpperCase() } };
}

/** Opens the certificate of an entry in the view tab; an open request shows its CSR instead. */
export function entryViewSource(entry: StoreEntry): CertSource | null {
  const file = entry.certificate?.file ?? entry.csr?.file;
  return file ? { kind: "file", path: joinPath(entry.path, file) } : null;
}

// ---- Export ----

export type ExportFormat = "pem" | "pem_chain" | "der" | "p7b_pem" | "p7b_der" | "pfx";
export const EXPORT_FORMATS: ExportFormat[] = ["pem", "pem_chain", "der", "p7b_pem", "p7b_der", "pfx"];
export interface ExportInput {
  folder: string; certFile: string; format: ExportFormat; target: string; overwrite: boolean;
  keyPassphrase: string | null; pfxPassword: string | null;
}
export interface ExportResult { path: string; format: ExportFormat; certificates: number }

const exportSuffix: Record<ExportFormat, string> = { pem: ".pem", pem_chain: "-fullchain.pem", der: ".cer", p7b_pem: ".p7b", p7b_der: ".p7b", pfx: ".pfx" };
/** Suggested file name; characters that are invalid in file names (for example the "*" of a wildcard) become "_". */
export const exportFileName = (stem: string, format: ExportFormat): string => `${stem.replace(/[\\/:*?"<>|]/g, "_") || "certificate"}${exportSuffix[format]}`;
export const exportExtension = (format: ExportFormat): string => format === "pem_chain" ? "pem" : exportSuffix[format].slice(exportSuffix[format].lastIndexOf(".") + 1);

export const exportCertificate = (input: ExportInput) => invoke<ExportResult>("cert_store_export", { input });

/** Exports without overwriting first; on EXISTS asks `confirm` and retries with overwrite. Null means the user declined. */
export async function exportWithOverwrite(input: Omit<ExportInput, "overwrite">, confirm: () => Promise<boolean>): Promise<ExportResult | null> {
  try { return await exportCertificate({ ...input, overwrite: false }); }
  catch (reason: unknown) {
    if (errorCode(reason) !== "EXISTS") throw reason;
  }
  if (!await confirm()) return null;
  return exportCertificate({ ...input, overwrite: true });
}

/** Passphrase prompt state of a failed export (encrypted key), or null for any other error. */
export function exportPassphraseProblem(reason: unknown): "required" | "wrong" | null {
  const code = errorCode(reason);
  if (code === "PASSPHRASE_REQUIRED" || code === "CERT_KEY_PASSPHRASE_REQUIRED") return "required";
  if (code === "PASSPHRASE_WRONG" || code === "CERT_KEY_PASSPHRASE_WRONG") return "wrong";
  return null;
}
const exportDetails = ["no_key", "key_ambiguous", "key_mismatch", "pfx_unsupported"] as const;
/** Readable text of an export failure; known CERT_INVALID_INPUT details get their own wording. */
export function exportErrorText(reason: unknown): string {
  const error = parseBackendError(reason);
  if (error?.code === "CERT_INVALID_INPUT" && error.detail && (exportDetails as readonly string[]).includes(error.detail)) return t(`cert.export.error.${error.detail}` as TextKey);
  return errorText(reason);
}

// ---- Server check ----

export function handshakeText(value: string): string {
  if (/^[A-Z][A-Z0-9_]+$/.test(value)) return errorText(value);
  const key = `cert.server.tlsDetail.${value}`;
  return hasText(key) ? t(key as TextKey) : value;
}

export function fetchHostError(reason: unknown): string | undefined {
  const error = parseBackendError(reason);
  if (error?.code !== "CERT_INVALID_INPUT") return undefined;
  if (error.detail === "punycode") return t("cert.server.hostPunycode");
  if (error.detail === "zone") return t("cert.server.hostZone");
  return undefined;
}

export const parsePort = (value: string): number | null => /^\d{1,5}$/.test(value.trim()) && Number(value) >= 1 && Number(value) <= 65535 ? Number(value) : null;

export const fetchChain = (host: string, port: number, serverName: string) =>
  invoke<FetchResult>("cert_fetch_chain", { host: host.trim(), port, serverName: serverName.trim() === "" ? null : serverName.trim() });
