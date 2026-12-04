import { invoke, type Channel } from "@tauri-apps/api/core";
import { t } from "../i18n";
import { errorText } from "./backendError";
import { expiryListCell, formatDate } from "./certs";
import type { SshPrompt } from "./ssh";

export interface ServerConnection {
  id: string;
  name: string;
  sessionId: string;
  sudo: boolean;
  schemeFolder?: string;
  warnDays?: number;
}

export type SudoStatus = "off" | "notNeeded" | "nopasswd" | "password" | "passwordMissing" | "wrongPassword" | "denied" | "failed";
export type ScanStatus = "ok" | "apacheNotFound" | "dumpUnavailable";
type ExpiryState = "ok" | "warn" | "expired";

export type ChainStatus = { status: "present"; count: number } | { status: "missing" | "unreadable" | "invalid" };
export type KeyStatus = { status: "match" | "missing" | "mismatch" | "encrypted" | "invalid" }
  | { status: "notReadable"; sudoNeeded: boolean };

export interface CertificateSummary {
  subjectCn: string | null;
  sans: string[];
  issuer: string;
  notBefore: number;
  notAfter: number;
  fingerprintSha256: string;
  daysLeft: number;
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
export type SchemeFolderEntry = { name: string; used: boolean } & (
  | { kind: "scheme"; fqdn: string; from: SchemeMonth; to: SchemeMonth }
  | { kind: "other" }
);

export interface ServerScan {
  serverId: string;
  scannedAt: number;
  status: ScanStatus;
  apacheFound: boolean;
  serverRoot: string | null;
  sudoStatus: SudoStatus;
  vhosts: ScannedVhost[];
  folders: SchemeFolderEntry[];
  warnings: string[];
  skipped: number;
}

export const defaultServerWarnDays = 30;
export const validServerName = (name: string) => !!name.trim() && [...name].length <= 200 && !/\p{Cc}/u.test(name);
export const validServerWarnDays = (days: number) => Number.isInteger(days) && days >= 1 && days <= 365;
export const validServerFolder = (path: string) => path.startsWith("/") && new TextEncoder().encode(path).length <= 4096
  && !/[\p{Cc}\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/u.test(path);

export function normalizeServerConnections(input: unknown): ServerConnection[] {
  if (!Array.isArray(input)) return [];
  const result: ServerConnection[] = [];
  const seen = new Set<string>();
  for (const entry of input) {
    if (!entry || typeof entry !== "object" || Array.isArray(entry)) continue;
    const { id, name, sessionId, sudo, schemeFolder, warnDays = defaultServerWarnDays } = entry as Record<string, unknown>;
    if (typeof id !== "string" || !/^[A-Za-z0-9_-]{1,64}$/.test(id) || seen.has(id)
      || typeof name !== "string" || !validServerName(name)
      || typeof sessionId !== "string" || !sessionId.trim() || /\p{Cc}/u.test(sessionId)
      || typeof sudo !== "boolean" || typeof warnDays !== "number" || !validServerWarnDays(warnDays)
      || (schemeFolder !== undefined && (typeof schemeFolder !== "string" || !validServerFolder(schemeFolder)))) continue;
    result.push({ id, name: name.trim(), sessionId, sudo, warnDays, ...(schemeFolder === undefined ? {} : { schemeFolder }) });
    seen.add(id);
  }
  return result;
}

export const serverScan = (server: ServerConnection, onPrompt: Channel<SshPrompt>) =>
  invoke<ServerScan>("server_certs_scan", { server, onPrompt });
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

export function filterServerVhosts(scan: ServerScan, query: string, onlyProblems: boolean): ScannedVhost[] {
  const search = query.trim().toLowerCase();
  return scan.vhosts.filter(vhost => {
    if (!isTlsVhost(vhost)) return false;
    if (onlyProblems && vhostState(vhost) === "ok") return false;
    return !search || [vhostName(vhost), ...vhostAliases(vhost), vhost.file, String(vhost.port),
      ...vhost.certificates.flatMap(cert => [cert.subjectCn, cert.issuer, ...cert.sans])]
      .some(value => value?.toLowerCase().includes(search));
  });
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
