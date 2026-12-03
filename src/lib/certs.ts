import { invoke } from "@tauri-apps/api/core";
import { currentLocale, hasText, t, tp, type TextKey } from "../i18n";
import { errorCode, errorText, parseBackendError } from "./backendError";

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
}
export interface CsrView { subject: string; sans: string[]; public_key: string; signature_algorithm: string; signature_valid: boolean }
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
  const separator = /^[A-Za-z]:[\\/]|^\\\\/.test(base) ? "\\" : "/";
  return `${base.replace(/[\\/]+$/, "")}${separator}${name}`;
}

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
}
export interface KeyDescription { algorithm: string; bits: number; encrypted: boolean; publicKeyPem: string; spkiSha256: string }
export interface RequestResult { folder: string; keyPath: string; csrPath: string; csrPem: string; subject: string; names: string[]; keyDescription: KeyDescription }

export type RequestTarget = "domain" | "extra" | "country" | "key" | "baseDir" | "organization" | "locality" | "state" | "passphrase";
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

export interface StoreCsr { file: string; names: string[]; keyDescription: string }
export interface StoreKey { file: string; encrypted: boolean }
export interface StoreCertificate {
  file: string; subject: string; issuer: string; notAfter: number; notBefore: number; names: string[];
  selfSigned: SelfSigned; matchesRequest: boolean | null;
}
export interface StoreEntry {
  folderName: string; path: string; domain: string; created: string | null;
  csr: StoreCsr | null; key: StoreKey | null; certificate: StoreCertificate | null; errors: { file: string; code: string }[];
}
export interface StoreList { entries: StoreEntry[]; truncated: boolean }

export const listStore = (baseDir: string) => invoke<StoreList>("cert_store_list", { baseDir });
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

/** Problems win over the plain states: expired, then key mismatch, then not yet valid, then expiring soon. */
export function entryState(entry: StoreEntry, nowSeconds: number): EntryState {
  const certificate = entry.certificate;
  if (!certificate) {
    return entry.csr || entry.key ? { kind: "pending", tone: "neutral", daysLeft: null } : { kind: "empty", tone: "neutral", daysLeft: null };
  }
  const daysLeft = daysUntil(certificate.notAfter, nowSeconds);
  if (certificate.notAfter < nowSeconds) return { kind: "expired", tone: "bad", daysLeft };
  if (certificate.matchesRequest === false) return { kind: "mismatch", tone: "bad", daysLeft };
  if (certificate.notBefore > nowSeconds) return { kind: "notYetValid", tone: "warn", daysLeft };
  if (daysLeft <= EXPIRING_DAYS) return { kind: "expiring", tone: "warn", daysLeft };
  return { kind: entry.csr ? "valid" : "certOnly", tone: "ok", daysLeft };
}

const stateRank: Record<EntryStateKind, number> = { expired: 0, mismatch: 1, expiring: 2, notYetValid: 2, valid: 3, certOnly: 3, pending: 4, empty: 5 };

/** Problems first, then by expiry date; open requests (newest first) and empty folders last. */
export function sortEntries(entries: readonly StoreEntry[], nowSeconds: number): StoreEntry[] {
  const keyed = entries.map(entry => ({ entry, rank: stateRank[entryState(entry, nowSeconds).kind] }));
  keyed.sort((a, b) => {
    if (a.rank !== b.rank) return a.rank - b.rank;
    const left = a.entry.certificate?.notAfter; const right = b.entry.certificate?.notAfter;
    if (left !== undefined && right !== undefined && left !== right) return left - right;
    if (left === undefined && right === undefined && a.entry.created !== b.entry.created) return (b.entry.created ?? "").localeCompare(a.entry.created ?? "");
    return a.entry.domain.localeCompare(b.entry.domain) || a.entry.folderName.localeCompare(b.entry.folderName);
  });
  return keyed.map(item => item.entry);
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
