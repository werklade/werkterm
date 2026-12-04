import { useEffect, useId, useRef, useState } from "react";
import { tp, useT } from "../i18n";
import { errorText } from "../lib/backendError";
import { formatDate, formatDateTime } from "../lib/certs";
import { canManageNpmCertificates, formatFingerprint, formatNpmVersion, npmErrorKind, npmFetch, npmState, type NpmCertificate, type NpmConnection, type NpmPromptChannel, type NpmSnapshot } from "../lib/npm";
import { Badge } from "./CertificateCard";
import { NpmTwoFactorInput, type NpmSectionAction } from "./NpmWriteDialog";

export type NpmLoadState =
  | { kind: "idle" | "loading" }
  | { kind: "error"; error: unknown }
  | { kind: "data"; snapshot: NpmSnapshot };

function NpmCertificateCard({ certificate, now, onAction, disabled }: { certificate: NpmCertificate; now: number; disabled?: boolean; onAction?: (action: NpmSectionAction) => void }) {
  const t = useT();
  const { domainNames, niceName, provider, expiresOn, pem, proxyHosts, localMatch } = certificate;
  const { kind, tone, daysLeft } = npmState(certificate, now);
  const domain = domainNames[0];
  const custom = provider === "other";
  const providerName = provider === "letsencrypt" ? t("npm.provider.letsencrypt") : custom ? t("npm.provider.custom") : provider;
  const remaining = daysLeft === null ? "" : daysLeft < 0 ? tp("cert.overview.daysAgo", -daysLeft)
    : daysLeft === 0 ? t("cert.overview.expiresToday") : tp("cert.overview.daysLeft", daysLeft);
  return <article className="cert-card">
    <header className="cert-card-head">
      <div className="cert-card-title">
        <h4 title={domainNames.join(", ") || undefined}>{domainNames.length > 1
          ? t("npm.domains.more", { domain, count: domainNames.length - 1 }) : domain || niceName || "–"}</h4>
        {domain && niceName && niceName !== domain && <span className="cert-muted">{niceName}</span>}
      </div>
      <Badge tone={tone}>{t(kind === "unknown" ? "npm.state.unknown" : `cert.state.${kind}`)}</Badge>
    </header>
    <dl className="cert-fields npm-fields">
      <div className="cert-field"><dt>{t("npm.provider")}</dt><dd>{providerName || "–"}</dd></div>
      <div className="cert-field"><dt>{t("cert.overview.validUntil")}</dt><dd>{expiresOn === null ? "–" : t("npm.expiry", { date: formatDate(expiresOn), remaining })}</dd></div>
      {custom && pem?.issuer && <div className="cert-field"><dt>{t("cert.field.issuer")}</dt><dd>{pem.issuer}</dd></div>}
      {proxyHosts.length > 0 && <div className="cert-field cert-field-wide"><dt>{t("npm.proxyHosts")}</dt>
        <dd><ul className="cert-sans">{proxyHosts.map(host => {
          const domains = host.domainNames.join(", ") || "–";
          return <li key={host.id}>{host.enabled ? domains : t("npm.proxyHost.disabled", { domains })}</li>;
        })}</ul></dd>
      </div>}
    </dl>
    {localMatch && <p className="cert-muted npm-local-match">{t("npm.localMatch", {
      path: localMatch.project ? `${localMatch.project}/${localMatch.folder}` : localMatch.folder,
    })}</p>}
    {onAction && <div className="cert-row cert-store-actions">
      {provider === "letsencrypt" && <button type="button" disabled={disabled} onClick={() => onAction({ kind: "renew", certificate })}>{t("npm.write.renew.open")}</button>}
      <button type="button" disabled={disabled} onClick={() => onAction({ kind: "assign", certificate })}>{t("npm.write.assign.open")}</button>
      <button type="button" disabled={disabled} onClick={() => onAction({ kind: "delete", certificate })}>{t("npm.write.delete.open")}</button>
    </div>}
  </article>;
}

function NpmSectionError({ error, connection, retry, onEdit, onTrust }: {
  error: unknown;
  connection: NpmConnection;
  retry(code: string): void;
  onEdit(): void;
  onTrust(sha256: string): void;
}) {
  const t = useT();
  const [confirm, setConfirm] = useState(false);
  const problem = npmErrorKind(error);
  return <div className="cert-section cert-notice cert-notice-bad">
    <p className="cert-hint" role="alert">{errorText(error)}</p>
    {problem.kind === "twoFactor" && <form className="cert-row" onSubmit={event => {
      event.preventDefault();
      const input = event.currentTarget.elements.namedItem("code") as HTMLInputElement;
      const code = input.value.trim();
      input.value = "";
      if (code) retry(code);
    }}>
      <NpmTwoFactorInput />
      <button type="submit">{t("npm.twoFactor.signIn")}</button>
    </form>}
    {problem.kind === "untrusted" && <>
      {problem.reason === "nameMismatch" && <p className="cert-hint">{t("npm.tls.nameMismatch")}</p>}
      {problem.reason === "unknownIssuer" && <>
        <p className="cert-hint">{t("npm.tls.unknownIssuer")}</p>
        <p className="cert-hint cert-mono">{t("npm.tls.fingerprint", { fingerprint: formatFingerprint(problem.sha256) })}</p>
        <div className="cert-row"><button type="button" onClick={() => onTrust(problem.sha256)}>{t("npm.tls.trust")}</button></div>
      </>}
    </>}
    {problem.kind === "changed" && <>
      <p className="cert-hint cert-mono">{t("npm.tls.old", { fingerprint: connection.pinnedSha256 ? formatFingerprint(connection.pinnedSha256) : "–" })}</p>
      <p className="cert-hint cert-mono">{t("npm.tls.new", { fingerprint: formatFingerprint(problem.sha256) })}</p>
      {confirm ? <>
        <p className="cert-hint">{t("npm.tls.confirm")}</p>
        <div className="cert-row">
          <button type="button" onClick={() => setConfirm(false)}>{t("common.cancel")}</button>
          <button type="button" onClick={() => onTrust(problem.sha256)}>{t("npm.tls.trustNew")}</button>
        </div>
      </> : <div className="cert-row"><button type="button" onClick={() => setConfirm(true)}>{t("npm.tls.review")}</button></div>}
    </>}
    {(problem.kind === "passwordMissing" || problem.kind === "authFailed") && <div className="cert-row"><button type="button" onClick={onEdit}>{t("npm.password.edit")}</button></div>}
  </div>;
}

export function NpmSectionView({ connection, state, query, onlyProblems, now, onRefresh, onRetry, onEdit, onTrust, onAction, paused, notice }: {
  connection: NpmConnection;
  state: NpmLoadState;
  query: string;
  onlyProblems: boolean;
  now: number;
  onRefresh(): void;
  onRetry(code: string): void;
  onEdit(): void;
  onTrust(sha256: string): void;
  onAction?(action: NpmSectionAction): void;
  paused?: boolean;
  notice?: string;
}) {
  const t = useT();
  const [open, setOpen] = useState(true);
  const contentId = useId();
  const snapshot = state.kind === "data" ? state.snapshot : null;
  const writable = !!snapshot && canManageNpmCertificates(snapshot.permissions);
  const hidden = snapshot?.permissions.certificates === "hidden" && !writable;
  const search = query.trim().toLowerCase();
  const visible = hidden ? undefined : snapshot?.certificates.filter(cert => {
    const { kind } = npmState(cert, now);
    if (onlyProblems && kind !== "expired" && kind !== "expiring") return false;
    return !search || [cert.niceName, ...cert.domainNames, ...cert.proxyHosts.flatMap(host => host.domainNames),
      cert.localMatch?.project, cert.localMatch?.folder].some(value => value?.toLowerCase().includes(search));
  }).sort((a, b) => (a.expiresOn ?? Number.MAX_SAFE_INTEGER) - (b.expiresOn ?? Number.MAX_SAFE_INTEGER));
  const status = snapshot ? t("npm.snapshot", { time: formatDateTime(snapshot.fetchedAt), version: formatNpmVersion(snapshot.version) })
    : state.kind === "loading" ? t("app.loading") : state.kind === "error" ? t("npm.load.error") : t("npm.load.idle");
  return <section className="cert-group npm-section">
    <div className="cert-row npm-section-head">
      <h3 className="cert-group-title">
        <button type="button" className="cert-group-toggle" aria-expanded={open} aria-controls={contentId} onClick={() => setOpen(value => !value)}>
          <span>{t("npm.section", { name: connection.name })}</span>
          {visible && <span className="cert-muted npm-count">{tp("npm.count", visible.length)}</span>}
        </button>
      </h3>
      {snapshot && <Badge tone="neutral">{t(writable ? "npm.permissions.manage" : hidden ? "npm.permissions.hidden" : "npm.permissions.view")}</Badge>}
      {writable && onAction && <button type="button" disabled={paused} onClick={() => onAction({ kind: "create" })}>{t("npm.write.create.open")}</button>}
      <button type="button" className="cert-small-button" disabled={paused || state.kind === "loading"}
        aria-label={t("npm.refresh", { name: connection.name })} onClick={onRefresh}>{t("app.refresh")}</button>
    </div>
    <p className="cert-muted cert-hint" role="status">{status}</p>
    {notice && <p className="cert-notice cert-notice-warn" role="status">{notice}</p>}
    <div id={contentId} hidden={!open}>
      <div className="cert-section">
        {snapshot && !writable && <p className="cert-muted cert-hint">{t(hidden ? "npm.permissions.hiddenNote" : "npm.permissions.viewNote")}</p>}
        {state.kind === "error" && <NpmSectionError error={state.error} connection={connection} retry={onRetry} onEdit={onEdit} onTrust={onTrust} />}
        {snapshot?.truncated && <p className="cert-notice cert-notice-warn" role="status">{t("npm.truncated")}</p>}
        {visible && visible.length > 0 && <ul className="cert-store-list">{visible.map(cert => <li key={cert.id}>
          <NpmCertificateCard certificate={cert} now={now} onAction={writable ? onAction : undefined} disabled={paused} />
        </li>)}</ul>}
      </div>
    </div>
  </section>;
}

export function NpmSection({ connection, active, paused, folder, promptChannel, query, onlyProblems, onEdit, onUpdate, snapshot, onSnapshot, onAction, notice }: {
  connection: NpmConnection;
  active: boolean;
  paused: boolean;
  folder: string;
  promptChannel: NpmPromptChannel;
  query: string;
  onlyProblems: boolean;
  onEdit(): void;
  onUpdate(connection: NpmConnection): void;
  snapshot?: NpmSnapshot;
  notice?: string;
  onSnapshot(snapshot: NpmSnapshot | null): void;
  onAction(action: NpmSectionAction): void;
}) {
  const [state, setState] = useState<Exclude<NpmLoadState, { kind: "data" }>>({ kind: "idle" });
  const requested = useRef(false);
  const pending = useRef(false);
  const mounted = useRef(false);
  const load = async (target: NpmConnection, code?: string) => {
    if (pending.current) return;
    pending.current = true;
    setState({ kind: "loading" });
    onSnapshot(null);
    try {
      const snapshot = await npmFetch(target, promptChannel(), folder, code);
      if (mounted.current) {
        setState({ kind: "idle" });
        onSnapshot(snapshot);
      }
    } catch (error) {
      if (mounted.current) setState({ kind: "error", error });
    } finally { pending.current = false; }
  };
  const loadCurrent = useRef(() => { void load(connection); });
  loadCurrent.current = () => { void load(connection); };
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  useEffect(() => {
    if (!active) requested.current = false;
    if (!active || paused || requested.current) return;
    let cancelled = false;
    queueMicrotask(() => {
      if (cancelled) return;
      requested.current = true;
      loadCurrent.current();
    });
    return () => { cancelled = true; };
  }, [active, paused]);

  return <NpmSectionView connection={connection} state={snapshot ? { kind: "data", snapshot } : state} query={query} onlyProblems={onlyProblems}
    now={Math.floor(Date.now() / 1000)} onRefresh={() => void load(connection)} onRetry={code => void load(connection, code)}
    paused={paused} notice={notice} onAction={onAction} onEdit={onEdit} onTrust={sha256 => {
      const trusted = { ...connection, pinnedSha256: sha256 };
      onUpdate(trusted);
      void load(trusted);
    }} />;
}
