import { hasText, t, type TextKey } from "../i18n";
import { errorText, parseBackendError } from "./backendError";
import type { StoreEntry } from "./certs";
import { certTarget } from "./renewal";
import {
  installServerCertificate, installServerPlan, reloadServerApache, verifyServedCertificate,
  type CertificateSummary, type InstallCheckTarget, type InstallEdit, type InstallEntry, type InstallOptions, type InstallPlan,
  type InstallResult, type ReloadResult, type RenewalMonths, type SchemeMonth, type ServerConnection, type VerifyServed,
} from "./servers";
import type { NpmPromptChannel } from "./npm";

// ---- Source data: which local record can be installed, and the certificate material ----

/** Period folder name (`12.2026-06.2027` or `2026.12-2027.06`) as months; null for anything else. Mirrors the backend's parse_period. */
export function parsePeriodName(name: string): RenewalMonths | null {
  const [from, to, ...rest] = name.split("-");
  if (to === undefined || rest.length) return null;
  const monthFirst = (from.split(".")[0] ?? "").length === 2;
  const date = (value: string): SchemeMonth | null => {
    const [first, second, ...more] = value.split(".");
    if (second === undefined || more.length) return null;
    const [year, month] = monthFirst ? [second, first] : [first, second];
    if (!/^\d{4}$/.test(year) || !/^\d{2}$/.test(month)) return null;
    const result: SchemeMonth = [Number(year), Number(month)];
    return result[0] >= 1970 && result[1] >= 1 && result[1] <= 12 ? result : null;
  };
  const start = date(from), end = date(to);
  if (!start || !end || start[0] * 12 + start[1] > end[0] * 12 + end[1]) return null;
  return { from: start, to: end };
}

/** Everything of a local record the install commands need besides the PEM texts. */
export interface InstallSource {
  entry: StoreEntry;
  period: RenewalMonths;
  keyPath: string;
  csrPath: string;
}

/**
 * The local record that can be installed on this certificate: server mode of this connection, key on the server,
 * certificate already imported, and the record replaces exactly this certificate. null otherwise.
 */
export function installSource(cert: Pick<CertificateSummary, "path" | "fingerprintSha256">, connection: Pick<ServerConnection, "id">, entries: readonly StoreEntry[]): InstallSource | null {
  for (const entry of entries) {
    const renewal = entry.renewal;
    if (renewal?.mode !== "server" || renewal.serverId !== connection.id || !renewal.keyOnServer || !entry.certificate) continue;
    // The imported certificate is already the one Apache serves: nothing left to install.
    if (entry.certificate.sha256 && normalizeFingerprint(entry.certificate.sha256) === normalizeFingerprint(cert.fingerprintSha256)) continue;
    if (renewal.certificatePath !== cert.path || !renewal.period || !renewal.keyPath || !renewal.csrPath) continue;
    const period = parsePeriodName(renewal.period);
    if (period) return { entry, period, keyPath: renewal.keyPath, csrPath: renewal.csrPath };
  }
  return null;
}

/** Public PEM texts of the imported certificate: the leaf alone and the intermediates (null without any). Never a private key. */
export interface InstallMaterial { certificatePem: string; chainPem: string | null }
/** Reads the imported certificate and chain of a local record. Supplied by the host (the frontend has no file access of its own). */
export type InstallMaterialLoader = (entry: StoreEntry) => Promise<InstallMaterial>;

export function installOptions(source: InstallSource, cert: Pick<CertificateSummary, "path" | "fingerprintSha256">, material: InstallMaterial, bundle: boolean): InstallOptions {
  return {
    target: certTarget(cert), period: source.period, keyPath: source.keyPath, csrPath: source.csrPath,
    certificatePem: material.certificatePem, chainPem: material.chainPem, bundle,
  };
}

// ---- Display helpers ----

/** Permission bits in octal with a leading zero (0644, 02755). */
export const formatMode = (mode: number) => `0${(mode & 0o7777).toString(8).padStart(3, "0")}`;
export const formatOwner = (entry: Pick<InstallEntry, "uid" | "gid">) => `${entry.uid}:${entry.gid}`;

const normalizeFingerprint = (value: string) => value.replace(/[^0-9a-f]/gi, "").toLowerCase();
/** First eight bytes of a SHA-256 fingerprint as AB:CD:… for display. */
export function fingerprintShort(value: string): string {
  const hex = normalizeFingerprint(value).slice(0, 16).toUpperCase();
  return (hex.match(/.{1,2}/g) ?? []).join(":") + (normalizeFingerprint(value).length > 16 ? "…" : "");
}

export const OUTPUT_LIMIT = 4000;
/** Command output as shown in the dialog: cut at OUTPUT_LIMIT characters (not in the middle of a surrogate pair). */
export function clipOutput(text: string): string {
  if (text.length <= OUTPUT_LIMIT) return text;
  const end = /[\uD800-\uDBFF]/.test(text[OUTPUT_LIMIT - 1]) ? OUTPUT_LIMIT - 1 : OUTPUT_LIMIT;
  return `${text.slice(0, end)}…`;
}

export interface ErrorParts { code: string | undefined; message: string; detail: string }
/** Backend error as message and command output (detail), so the output can be shown apart in a monospaced block. */
export function errorParts(reason: unknown): ErrorParts {
  const parsed = parseBackendError(reason);
  const detail = parsed?.detail ?? "";
  const full = errorText(reason);
  const message = detail && full.endsWith(`: ${detail}`) ? full.slice(0, -(detail.length + 2)) : full;
  return { code: parsed?.code, message, detail: clipOutput(detail) };
}

/** Edited config line for display: indentation and trailing space dropped. */
export const trimConfigLine = (line: string) => line.trim();
export const editRemoved = (edit: Pick<InstallEdit, "after">) => edit.after === null;

// ---- Checks, blockers and notices of a plan ----

export type InstallBlocker = { kind: "sudo" } | { kind: "key" } | { kind: "names"; names: string[] };

/** Why the install button stays disabled: no sudo, key not matching, names of the old certificate missing. */
export function installBlockers(plan: InstallPlan, sudo: boolean): InstallBlocker[] {
  const blockers: InstallBlocker[] = [];
  if (!sudo) blockers.push({ kind: "sudo" });
  if (!plan.checks.keyMatchesCertificate) blockers.push({ kind: "key" });
  if (plan.checks.namesMissing.length) blockers.push({ kind: "names", names: plan.checks.namesMissing });
  return blockers;
}

export function installBlockerText(blocker: InstallBlocker): string {
  switch (blocker.kind) {
    case "sudo": return t("renewal.install.block.sudo");
    case "key": return t("renewal.install.block.key");
    case "names": return t("renewal.install.block.names", { names: blocker.names.join(", ") });
  }
}

// The four check results also arrive as warning codes; the checks list shows them, so the notices skip them.
const CHECK_CODES = new Set([
  "SERVER_CERTS_INSTALL_KEY_MISMATCH", "SERVER_CERTS_INSTALL_NAMES_MISSING", "SERVER_CERTS_INSTALL_NOT_YET_VALID", "SERVER_CERTS_INSTALL_EXPIRED",
]);
/** Warning codes without the check results. */
export const installNotices = (plan: InstallPlan): string[] => [...new Set(plan.warnings.filter(code => !CHECK_CODES.has(code)))];
export const installWarningText = (code: string): string =>
  hasText(`renewal.install.warning.${code}`) ? t(`renewal.install.warning.${code}` as TextKey) : code;

// ---- Failures ----

export type InstallFailure =
  /** The server differs from the preview: nothing was changed, the plan must be reloaded. */
  | { kind: "changed"; message: string }
  /** The install failed and its changes were undone. `output` is the command output (configtest, ...). */
  | { kind: "rolledBack"; message: string; output: string }
  /** The rollback itself failed: `paths` still need manual attention, `backupDir` holds the originals. */
  | { kind: "incomplete"; message: string; paths: string[]; backupDir: string; output: string }
  | { kind: "error"; message: string; output: string };

const CODE = {
  changed: "SERVER_CERTS_INSTALL_CHANGED",
  incomplete: "SERVER_CERTS_INSTALL_ROLLBACK_INCOMPLETE",
  rolledBack: ["SERVER_CERTS_INSTALL_CONFIGTEST_FAILED", "SERVER_CERTS_INSTALL_KEY_MISMATCH", "SERVER_CERTS_INSTALL_WRITE_FAILED"],
} as const;

export function classifyInstallError(reason: unknown): InstallFailure {
  const { code, message, detail } = errorParts(reason);
  if (code === CODE.changed) return { kind: "changed", message };
  if (code === CODE.incomplete) {
    const args = parseBackendError(reason)?.args ?? {};
    return { kind: "incomplete", message, paths: (args.paths ?? "").split(", ").filter(Boolean), backupDir: args.backupDir ?? "", output: detail };
  }
  if (code && (CODE.rolledBack as readonly string[]).includes(code)) return { kind: "rolledBack", message, output: detail };
  return { kind: "error", message, output: detail };
}

export interface ReloadFailure { code: string | undefined; message: string; output: string }
export function classifyReloadError(reason: unknown): ReloadFailure {
  const { code, message, detail } = errorParts(reason);
  return { code, message, output: detail };
}

// ---- Served certificate ----

/** new: the new certificate is served; old: still the replaced one; foreign: some other certificate; error: no usable handshake. */
export type ServedState = "new" | "old" | "foreign" | "error";
export function servedState(result: VerifyServed, oldFingerprint: string): ServedState {
  if (result.served) return "new";
  if (result.handshakeError || !result.servedSha256) return "error";
  return normalizeFingerprint(result.servedSha256) === normalizeFingerprint(oldFingerprint) ? "old" : "foreign";
}

export const verifyKey = (target: InstallCheckTarget) => `${target.serverName}:${target.port}`;

export type VerifyEntry =
  | { status: "busy" }
  | { status: "done"; state: ServedState; result: VerifyServed }
  | { status: "error"; message: string };

// ---- The flow: plan, install, reload, verify ----

export interface InstallApi {
  plan(options: InstallOptions): Promise<InstallPlan>;
  install(options: InstallOptions, expect: InstallPlan): Promise<InstallResult>;
  reload(backupDir: string): Promise<ReloadResult>;
  verify(serverName: string, port: number, certificatePem: string): Promise<VerifyServed>;
}

/** The backend commands for one server; every call gets its own prompt channel (sudo password). */
export function serverInstallApi(server: ServerConnection, promptChannel: NpmPromptChannel): InstallApi {
  return {
    plan: options => installServerPlan(server, promptChannel(), options),
    install: (options, expect) => installServerCertificate(server, promptChannel(), options, expect),
    reload: backupDir => reloadServerApache(server, promptChannel(), backupDir),
    verify: (serverName, port, certificatePem) => verifyServedCertificate(server.sessionId, serverName, port, certificatePem),
  };
}

export interface InstallFlowState {
  /** Chain goes into the certificate file instead of a separate chain file. */
  bundle: boolean;
  /** Last plan that arrived for the current `bundle`; null before the first one and after a failed load. */
  plan: InstallPlan | null;
  /** A plan is requested or about to be (debounce): the shown plan may be outdated and must not be installed. */
  planLoading: boolean;
  planError: string;
  installing: boolean;
  failure: InstallFailure | null;
  result: InstallResult | null;
  reloading: boolean;
  reloadError: ReloadFailure | null;
  reloaded: ReloadResult | null;
  verify: Readonly<Record<string, VerifyEntry>>;
}

/** Delay between toggling the bundle option and the new plan request. */
export const INSTALL_PLAN_DEBOUNCE_MS = 300;

export interface InstallFlowDeps {
  api: InstallApi;
  source: InstallSource;
  cert: Pick<CertificateSummary, "path" | "fingerprintSha256">;
  sudo: boolean;
  loadMaterial(): Promise<InstallMaterial>;
  /** The server changed (install succeeded); called even when the dialog is gone. */
  onInstalled?(): void;
  debounceMs?: number;
}

export const initialInstallState: InstallFlowState = {
  bundle: false, plan: null, planLoading: true, planError: "", installing: false, failure: null, result: null,
  reloading: false, reloadError: null, reloaded: null, verify: {},
};

/** Install is possible: a current plan without blockers, nothing running, nothing installed yet, no stale or half-done state. */
export function canInstall(state: InstallFlowState, sudo: boolean): boolean {
  return !!state.plan && !state.planLoading && !state.installing && !state.result
    && state.failure?.kind !== "changed" && state.failure?.kind !== "incomplete"
    && installBlockers(state.plan, sudo).length === 0;
}

/**
 * Sequence of the install dialog without React: preview plan (reloaded when the bundle option changes, older answers are dropped),
 * install with the shown plan as expectation, Apache reload, served-certificate checks on request.
 * One mutating call (install or reload) at a time.
 */
export class InstallFlow {
  private state: InstallFlowState = initialInstallState;
  private readonly listeners = new Set<() => void>();
  private run = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private material: InstallMaterial | null = null;
  private busy = false;
  private alive = true;

  constructor(private readonly deps: InstallFlowDeps) {}

  getState = (): InstallFlowState => this.state;
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };

  private patch(partial: Partial<InstallFlowState>) {
    if (!this.alive) return;
    this.state = { ...this.state, ...partial };
    for (const listener of [...this.listeners]) listener();
  }
  private current(run: number) { return this.alive && run === this.run; }

  /** Loads the first plan. Safe to call again after dispose (React strict mode mounts twice). */
  start() {
    this.alive = true;
    void this.loadPlan();
  }

  dispose() {
    this.alive = false;
    this.run++;
    clearTimeout(this.timer);
  }

  /** Requests the plan for the current bundle option; older requests still running are ignored. */
  async loadPlan(): Promise<void> {
    clearTimeout(this.timer);
    const run = ++this.run;
    this.patch({ planLoading: true, planError: "", failure: null });
    try {
      this.material ??= await this.deps.loadMaterial();
      if (!this.current(run)) return;
      const plan = await this.deps.api.plan(installOptions(this.deps.source, this.deps.cert, this.material, this.state.bundle));
      if (!this.current(run)) return;
      this.patch({ plan, planLoading: false });
    } catch (reason) {
      if (this.current(run)) this.patch({ plan: null, planLoading: false, planError: errorText(reason) });
    }
  }

  setBundle(bundle: boolean) {
    // After an incomplete rollback the failure stays visible until the user reloads the preview on purpose.
    if (this.busy || this.state.result || this.state.failure?.kind === "incomplete" || bundle === this.state.bundle) return;
    clearTimeout(this.timer);
    this.run++;
    this.patch({ bundle, planLoading: true, planError: "", failure: null });
    this.timer = setTimeout(() => void this.loadPlan(), this.deps.debounceMs ?? INSTALL_PLAN_DEBOUNCE_MS);
  }

  async install(): Promise<void> {
    const { plan } = this.state;
    const material = this.material;
    if (this.busy || !plan || !material || !canInstall(this.state, this.deps.sudo)) return;
    this.busy = true;
    this.patch({ installing: true, failure: null });
    try {
      const result = await this.deps.api.install(installOptions(this.deps.source, this.deps.cert, material, this.state.bundle), plan);
      this.deps.onInstalled?.();
      this.patch({ result, installing: false });
    } catch (reason) {
      const failure = classifyInstallError(reason);
      // The server may be left half-changed (open outcome): the host rescans.
      if (failure.kind === "incomplete" || failure.kind === "error") this.deps.onInstalled?.();
      this.patch({ failure, installing: false });
    } finally {
      this.busy = false;
    }
  }

  async reload(): Promise<void> {
    const { result, reloaded } = this.state;
    if (this.busy || !result || reloaded) return;
    this.busy = true;
    this.patch({ reloading: true, reloadError: null });
    try {
      this.patch({ reloaded: await this.deps.api.reload(result.backupDir), reloading: false });
    } catch (reason) {
      this.patch({ reloadError: classifyReloadError(reason), reloading: false });
    } finally {
      this.busy = false;
    }
  }

  /** Checks one name; only after the reload and only when asked. */
  async verify(target: InstallCheckTarget): Promise<void> {
    const key = verifyKey(target);
    const material = this.material;
    if (!this.state.reloaded || !material || this.state.verify[key]?.status === "busy") return;
    this.patch({ verify: { ...this.state.verify, [key]: { status: "busy" } } });
    let entry: VerifyEntry;
    try {
      const result = await this.deps.api.verify(target.serverName, target.port, material.certificatePem);
      entry = { status: "done", state: servedState(result, this.deps.cert.fingerprintSha256), result };
    } catch (reason) {
      entry = { status: "error", message: errorText(reason) };
    }
    this.patch({ verify: { ...this.state.verify, [key]: entry } });
  }

  /** One check after the other, started by one click; no repetition. */
  async verifyAll(): Promise<void> {
    for (const target of this.state.plan?.checkTargets ?? []) {
      if (!this.alive) return;
      await this.verify(target);
    }
  }
}
