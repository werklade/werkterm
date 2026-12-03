import { invoke } from "@tauri-apps/api/core";
import { currentLocale, hasText, t, tp, type TextKey } from "../i18n";
import { errorCode, errorText, parseBackendError } from "./backendError";

// Shapes of the backend structs in src-tauri/src/certs (field names are snake_case on the wire).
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
export interface KeyInfo { algorithm: string; bits: number; encrypted: boolean; public_key_pem: string; spki_sha256: string }
export interface CsrInfo { pem: string; subject: string; sans: string[] }
export interface CertStart { id: number; directory: string }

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

// ---- Keys ----

export interface KeyChoice { id: string; kind: "rsa" | "ecdsa-p256" | "ecdsa-p384" | "ed25519"; bits: number | null; label: string }
export const KEY_CHOICES: KeyChoice[] = [
  { id: "rsa-2048", kind: "rsa", bits: 2048, label: "RSA 2048" },
  { id: "rsa-3072", kind: "rsa", bits: 3072, label: "RSA 3072" },
  { id: "rsa-4096", kind: "rsa", bits: 4096, label: "RSA 4096" },
  { id: "ecdsa-p256", kind: "ecdsa-p256", bits: null, label: "ECDSA P-256" },
  { id: "ecdsa-p384", kind: "ecdsa-p384", bits: null, label: "ECDSA P-384" },
  { id: "ed25519", kind: "ed25519", bits: null, label: "Ed25519" },
];
export const DEFAULT_KEY_CHOICE = "rsa-3072";

export type KeyOutcome = { kind: "ok"; info: KeyInfo } | { kind: "passphrase"; wrong: boolean } | { kind: "error"; message: string };

export async function generateKey(id: number, choice: KeyChoice): Promise<KeyOutcome> {
  try { return { kind: "ok", info: await invoke<KeyInfo>("cert_key_generate", { id, kind: choice.kind, bits: choice.bits }) }; }
  catch (reason: unknown) { return { kind: "error", message: errorText(reason) }; }
}

export async function loadKey(id: number, path: string, passphrase?: string): Promise<KeyOutcome> {
  try { return { kind: "ok", info: await invoke<KeyInfo>("cert_key_load", { id, path, passphrase: passphrase || null }) }; }
  catch (reason: unknown) {
    const code = errorCode(reason);
    if (code === "CERT_KEY_PASSPHRASE_REQUIRED" || code === "CERT_KEY_PASSPHRASE_WRONG") return { kind: "passphrase", wrong: code === "CERT_KEY_PASSPHRASE_WRONG" };
    return { kind: "error", message: errorText(reason) };
  }
}

/** Saves without overwriting first; on EXISTS asks `confirm` and retries with overwrite. */
export async function saveWithOverwrite(save: (overwrite: boolean) => Promise<unknown>, confirm: () => Promise<boolean>): Promise<"saved" | "cancelled"> {
  try { await save(false); return "saved"; }
  catch (reason: unknown) {
    if (errorCode(reason) !== "EXISTS") throw reason;
  }
  if (!await confirm()) return "cancelled";
  await save(true);
  return "saved";
}

export const saveKey = (id: number, path: string, passphrase: string, overwrite: boolean) =>
  invoke("cert_key_save", { id, path, passphrase: passphrase === "" ? null : passphrase, overwrite });
export const saveCsr = (id: number, path: string, overwrite: boolean) => invoke("cert_csr_save", { id, path, overwrite });

// ---- Certificate request ----

export const CSR_TEXT_FIELDS = ["common_name", "organization", "organizational_unit", "locality", "state", "country", "email"] as const;
export type CsrField = typeof CSR_TEXT_FIELDS[number];
export type CsrForm = Record<CsrField, string>;
export const emptyCsrForm = (): CsrForm => ({ common_name: "", organization: "", organizational_unit: "", locality: "", state: "", country: "", email: "" });

export const MAX_SANS = 100;
export type SanKind = "dns" | "ip" | "email";
export interface SanRow { kind: SanKind; value: string }

/** Appends a SAN; blank values, duplicates and anything beyond the limit leave the list unchanged. */
export function addSan(list: readonly SanRow[], kind: SanKind, value: string): SanRow[] {
  const trimmed = value.trim();
  if (!trimmed || list.length >= MAX_SANS) return [...list];
  if (list.some(row => row.kind === kind && row.value.toLowerCase() === trimmed.toLowerCase())) return [...list];
  return [...list, { kind, value: trimmed }];
}
export const removeSan = (list: readonly SanRow[], index: number): SanRow[] => list.filter((_, position) => position !== index);

export type CsrTarget = CsrField | "sans.dns" | "sans.ip" | "sans.email" | "sans";
const csrTargets: readonly string[] = [...CSR_TEXT_FIELDS, "sans.dns", "sans.ip", "sans.email", "sans"];

/** Maps the detail of CERT_CSR_INVALID (a field name such as "country" or "sans.dns") to the input it belongs to. */
export function csrErrorTarget(detail: string | undefined): { target: CsrTarget; message: string } | null {
  if (detail === "sans.kind") detail = "sans";
  if (!detail || !csrTargets.includes(detail)) return null;
  const target = detail as CsrTarget;
  const key = (target === "common_name" || target === "country" || target === "email" || target.startsWith("sans")) ? `cert.csr.error.${target}` : "cert.csr.error.text";
  return { target, message: t(key as TextKey) };
}

export type CsrOutcome = { kind: "ok"; info: CsrInfo } | { kind: "field"; target: CsrTarget; message: string } | { kind: "error"; message: string };

export async function createCsr(id: number, form: CsrForm, sans: readonly SanRow[]): Promise<CsrOutcome> {
  const subject = Object.fromEntries(CSR_TEXT_FIELDS.map(field => [field, form[field].trim() || null]));
  try { return { kind: "ok", info: await invoke<CsrInfo>("cert_csr_create", { id, subject, sans }) }; }
  catch (reason: unknown) {
    const parsed = parseBackendError(reason);
    const field = parsed?.code === "CERT_CSR_INVALID" ? csrErrorTarget(parsed.detail) : null;
    return field ? { kind: "field", ...field } : { kind: "error", message: errorText(reason) };
  }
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
