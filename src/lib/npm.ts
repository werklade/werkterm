import { invoke, type Channel } from "@tauri-apps/api/core";
import type { TextKey } from "../i18n";
import { parseBackendError } from "./backendError";
import { expiryState, type SelfSigned } from "./certs";
import type { SavedSession } from "./sessions";
import type { SshPrompt } from "./ssh";

export interface NpmConnection {
  id: string;
  name: string;
  transport: "ssh" | "https" | "http";
  sessionId: string | null;
  host: string;
  port: number;
  email: string;
  pinnedSha256: string | null;
  allowHttp: boolean;
}

export interface NpmProxyHost {
  id: number;
  domainNames: string[];
  enabled: boolean;
  sslForced: boolean;
}

export interface NpmPem {
  subject: string;
  issuer: string;
  notBefore: number;
  notAfter: number;
  sha256: string;
  selfSigned: SelfSigned;
}

export interface NpmCertificate {
  id: number;
  niceName: string;
  provider: string;
  domainNames: string[];
  expiresOn: number | null;
  keyType: string | null;
  dnsProvider: string | null;
  proxyHosts: NpmProxyHost[];
  pem: NpmPem | null;
  pemError: string | null;
  localMatch: { folder: string; project: string | null } | null;
}

export type NpmPermissionLevel = "hidden" | "view" | "manage";

export interface NpmPermissions {
  admin: boolean;
  certificates: NpmPermissionLevel;
  proxyHosts: NpmPermissionLevel;
  visibility: "all" | "user";
  proxyHostIds: number[];
}

export interface NpmHostSummary extends NpmProxyHost {
  certificateId: number;
  http2: boolean;
  hsts: boolean;
  editable: boolean;
}

export interface NpmUploadInput {
  folder: string;
  certFile: string;
  keyPassphrase?: string;
  target: { kind: "new"; niceName: string } | { kind: "replace"; certificateId: number };
}

export interface NpmLetsEncryptInput {
  domains: string[];
  email?: string;
  agree: boolean;
  keyType?: "ecdsa" | "rsa";
}

export interface NpmCertificateInput {
  certificateId: number;
}

export interface NpmAssignInput extends NpmCertificateInput {
  hostId: number;
}

export interface NpmVersion {
  major: number;
  minor: number;
  revision: number;
}

export const npmVersionAtLeast = (version: NpmVersion, major: number, minor: number) =>
  version.major > major || (version.major === major && version.minor >= minor);

export const formatNpmVersion = ({ major, minor, revision }: NpmVersion) => `${major}.${minor}.${revision}`;

export interface NpmSnapshot {
  version: NpmVersion;
  fetchedAt: number;
  certificates: NpmCertificate[];
  truncated: boolean;
  permissions: NpmPermissions;
  proxyHosts: NpmHostSummary[];
}

export const maxNpmConnections = 20;
export const newConnectionId = () => crypto.randomUUID();
const validPin = (value: string) => /^[0-9a-f]{64}$/.test(value);
const validName = (value: string) => !!value.trim() && [...value].length <= 100;
const validEmail = (value: string) => value.includes("@") && [...value].length <= 254;
const validPort = (value: number) => Number.isInteger(value) && value >= 1 && value <= 65535;
const validHost = (value: string) => !!value && !/[\s\p{Cc}/?#@\\]/u.test(value);

export function normalizeNpmConnections(input: unknown): NpmConnection[] {
  if (!Array.isArray(input)) return [];
  const result: NpmConnection[] = [];
  const seen = new Set<string>();
  for (const entry of input) {
    if (!entry || typeof entry !== "object" || Array.isArray(entry)) continue;
    const { id, name, transport, sessionId, host, port, email, pinnedSha256, allowHttp } = entry as Record<string, unknown>;
    if (typeof id !== "string" || !/^[a-zA-Z0-9_-]{1,64}$/.test(id) || seen.has(id)
      || typeof name !== "string" || !validName(name)
      || (transport !== "ssh" && transport !== "https" && transport !== "http")
      || (transport === "ssh" ? typeof sessionId !== "string" || !sessionId.trim() : sessionId !== null)
      || typeof host !== "string" || !validHost(host)
      || typeof port !== "number" || !validPort(port)
      || typeof email !== "string" || !validEmail(email)
      || (pinnedSha256 !== null && (transport !== "https" || typeof pinnedSha256 !== "string" || !validPin(pinnedSha256)))
      || typeof allowHttp !== "boolean" || (transport === "http" && !allowHttp)) continue;
    result.push({ id, name: name.trim(), transport, sessionId: typeof sessionId === "string" ? sessionId : null,
      host, port, email: email.trim(), pinnedSha256, allowHttp });
    seen.add(id);
    if (result.length === maxNpmConnections) break;
  }
  return result;
}

export function validateConnection(connection: NpmConnection, sessions: readonly SavedSession[]): TextKey | "" {
  if (!validName(connection.name)) return "npm.validation.name";
  if (connection.transport === "ssh" && !sessions.some(session => session.kind === "ssh" && session.id === connection.sessionId)) return "error.NPM_SESSION_MISSING";
  if (!validHost(connection.host)) return "npm.validation.host";
  if (!validPort(connection.port)) return "npm.validation.port";
  if (!validEmail(connection.email)) return "npm.validation.email";
  if (connection.transport === "http" && !connection.allowHttp) return "error.NPM_HTTP_NOT_ALLOWED";
  return "";
}

export type NpmPromptChannel = () => Channel<SshPrompt>;
const npmArgs = (connection: NpmConnection, onPrompt: Channel<SshPrompt>, storeBaseDir?: string, twoFactorCode?: string) =>
  ({ connection, onPrompt, storeBaseDir: storeBaseDir || null, twoFactorCode: twoFactorCode ?? null });

export const npmFetch = (...args: Parameters<typeof npmArgs>) =>
  invoke<NpmSnapshot>("npm_fetch", npmArgs(...args));

export interface NpmWriteResult {
  snapshot: NpmSnapshot | null;
  refreshError: string | null;
}

const npmWrite = <Input>(command: string) =>
  (connection: NpmConnection, onPrompt: Channel<SshPrompt>, input: Input, storeBaseDir?: string, twoFactorCode?: string) =>
    invoke<NpmWriteResult>(command, { ...npmArgs(connection, onPrompt, storeBaseDir, twoFactorCode), input });

export const npmUploadCertificate = npmWrite<NpmUploadInput>("npm_upload_certificate");
export const npmCreateLetsEncrypt = npmWrite<NpmLetsEncryptInput>("npm_create_letsencrypt");
export const npmRenewCertificate = npmWrite<NpmCertificateInput>("npm_renew_certificate");
export const npmDeleteCertificate = npmWrite<NpmCertificateInput>("npm_delete_certificate");
export const npmAssignCertificate = npmWrite<NpmAssignInput>("npm_assign_certificate");
export const npmDisconnect = (id: string) => invoke<void>("npm_disconnect", { id });
export const npmDisconnectAll = () => invoke<void>("npm_disconnect_all");
export const npmSetPassword = (id: string, password: string) => invoke<void>("npm_set_password", { id, password });
export const npmHasPassword = (id: string) => invoke<boolean>("npm_has_password", { id });
export const npmDeletePassword = (id: string) => invoke<void>("npm_delete_password", { id });

export function npmState(cert: Pick<NpmCertificate, "expiresOn">, now: number) {
  return cert.expiresOn === null ? { kind: "unknown", tone: "neutral", daysLeft: null } as const : expiryState(cert.expiresOn, now);
}

type NpmError =
  | { kind: "untrusted"; sha256: string; reason: string }
  | { kind: "changed"; sha256: string }
  | { kind: "twoFactor" | "passwordMissing" | "authFailed" | "writeUncertain" | "other" };

export function npmErrorKind(error: unknown): NpmError {
  const parsed = parseBackendError(error);
  if (!parsed) return { kind: "other" };
  const { code, args } = parsed;
  if (code === "NPM_2FA_REQUIRED" || code === "NPM_2FA_FAILED") return { kind: "twoFactor" };
  if (code === "NPM_WRITE_UNCERTAIN") return { kind: "writeUncertain" };
  if (code === "NPM_AUTH_FAILED") return { kind: "authFailed" };
  if (code === "NPM_PASSWORD_MISSING") return { kind: "passwordMissing" };
  if (args.sha256 && validPin(args.sha256)) {
    if (code === "NPM_TLS_UNTRUSTED") return { kind: "untrusted", sha256: args.sha256, reason: args.reason ?? "" };
    if (code === "NPM_TLS_CHANGED") return { kind: "changed", sha256: args.sha256 };
  }
  return { kind: "other" };
}

export const formatFingerprint = (value: string) => value.match(/.{1,2}/g)?.join(":") ?? "";

export const canManageNpmCertificates = ({ admin, certificates }: NpmPermissions) =>
  admin || certificates === "manage";

export type NpmWriteInput =
  | { kind: "upload"; input: NpmUploadInput }
  | { kind: "create"; input: NpmLetsEncryptInput }
  | { kind: "renew" | "delete"; input: NpmCertificateInput }
  | { kind: "assign"; input: NpmAssignInput };

export function writeNpmCertificate(connection: NpmConnection, prompt: Channel<SshPrompt>, action: NpmWriteInput, folder: string, code?: string) {
  switch (action.kind) {
    case "upload": return npmUploadCertificate(connection, prompt, action.input, folder, code);
    case "create": return npmCreateLetsEncrypt(connection, prompt, action.input, folder, code);
    case "renew": return npmRenewCertificate(connection, prompt, action.input, folder, code);
    case "delete": return npmDeleteCertificate(connection, prompt, action.input, folder, code);
    case "assign": return npmAssignCertificate(connection, prompt, action.input, folder, code);
  }
}
