import { useEffect, useId, useRef, useState, useSyncExternalStore, type Ref } from "react";
import { useT } from "../../i18n";
import { markRenewalInstalled } from "../../lib/certs";
import {
  InstallFlow, bundleForced, fingerprintShort, formatMode, formatOwner, installBlockerText, installBlockers, installNotices, installWarningText, canInstall,
  serverInstallApi, trimConfigLine, verifyKey,
  type InstallApi, type InstallFailure, type InstallMaterialLoader, type InstallSource, type ReloadFailure, type VerifyEntry,
} from "../../lib/renewalInstall";
import type { NpmPromptChannel } from "../../lib/npm";
import type { CertificateSummary, InstallCheckTarget, InstallPlan, InstallResult, ReloadResult, ServerConnection } from "../../lib/servers";
import { Badge } from "../CertificateCard";
import { useModal } from "../useModal";
import "./Renewal.css";

/** Command output of the server: monospaced, scrollable, reachable by keyboard. */
function Output({ text, label }: { text: string; label: string }) {
  if (!text) return null;
  return <pre className="cert-mono renewal-output" tabIndex={0} aria-label={label}>{text}</pre>;
}

/** Preview of the install: new files and folders, config diff, link changes, backup folder, checks, hints. */
export function InstallPlanView({ plan, sudo, blockId }: { plan: InstallPlan; sudo: boolean; blockId: string }) {
  const t = useT();
  const ids = [useId(), useId(), useId(), useId()];
  const blockers = installBlockers(plan, sudo);
  const notices = installNotices(plan);
  const { checks } = plan;
  const files = [{ label: t("renewal.install.file.certificate"), entry: plan.certificate }, ...(plan.chain ? [{ label: t("renewal.install.file.chain"), entry: plan.chain }] : [])];
  const meta = (entry: { mode: number; uid: number; gid: number }) => t("renewal.install.meta", { mode: formatMode(entry.mode), owner: formatOwner(entry) });
  const check = (tone: "ok" | "warn" | "bad", text: string) => <li key={text} className="renewal-check">
    <Badge tone={tone}>{t(tone === "ok" ? "renewal.install.state.ok" : tone === "warn" ? "renewal.install.state.warn" : "renewal.install.state.bad")}</Badge>
    <span>{text}</span>
  </li>;
  return <div className="cert-section">
    <section className="cert-section" aria-labelledby={ids[0]}>
      <h3 id={ids[0]}>{t("renewal.install.files")}</h3>
      <ul className="renewal-paths">
        {files.map(({ label, entry }) => <li key={entry.path}><strong>{label}</strong> <code className="cert-mono">{entry.path}</code><br /><small className="cert-muted">{meta(entry)}</small></li>)}
      </ul>
      {plan.createFolders.length > 0 && <>
        <strong>{t("renewal.install.folders")}</strong>
        <ul className="renewal-paths">
          {plan.createFolders.map(entry => <li key={entry.path}><code className="cert-mono">{entry.path}</code><br /><small className="cert-muted">{meta(entry)}</small></li>)}
        </ul>
      </>}
    </section>
    <section className="cert-section" aria-labelledby={ids[1]}>
      <h3 id={ids[1]}>{t("renewal.install.config")}</h3>
      {plan.configChanges.length === 0 && <p className="cert-muted">{t("renewal.install.config.none")}</p>}
      {plan.configChanges.map(change => <div key={change.file} className="cert-section">
        <code className="cert-mono">{change.file}</code>
        {change.edits.map(edit => <div key={edit.line} className="renewal-diff">
          <small className="cert-muted">{t("renewal.install.diff.line", { line: edit.line, vhost: edit.vhost })}</small>
          <div className="renewal-diff-line renewal-diff-old">
            <span className="renewal-sr-only">{t("renewal.install.diff.old")}</span><span aria-hidden="true">−</span>
            <code className="cert-mono">{trimConfigLine(edit.before)}</code>
          </div>
          {edit.after === null
            ? <div className="renewal-diff-line renewal-diff-removed">{t("renewal.install.diff.removed")}</div>
            : <div className="renewal-diff-line renewal-diff-new">
              <span className="renewal-sr-only">{t("renewal.install.diff.new")}</span><span aria-hidden="true">+</span>
              <code className="cert-mono">{trimConfigLine(edit.after)}</code>
            </div>}
        </div>)}
      </div>)}
    </section>
    {plan.symlinkChanges.length > 0 && <section className="cert-section" aria-labelledby={ids[2]}>
      <h3 id={ids[2]}>{t("renewal.install.links")}</h3>
      <ul className="renewal-paths">
        {plan.symlinkChanges.map(link => <li key={link.link}>
          <code className="cert-mono">{link.link}</code><br />
          <small className="cert-muted">{t("renewal.install.link.change", { from: link.currentTarget, to: link.newTarget })}</small>
        </li>)}
      </ul>
    </section>}
    <p>{t("renewal.install.backup")} <code className="cert-mono">{plan.backupDir}</code></p>
    <section className="cert-section" aria-labelledby={ids[3]}>
      <h3 id={ids[3]}>{t("renewal.install.checks")}</h3>
      <ul className="renewal-checks">
        {check(checks.keyMatchesCertificate ? "ok" : "bad", t(checks.keyMatchesCertificate ? "renewal.install.check.key.ok" : "renewal.install.check.key.bad"))}
        {check(checks.namesMissing.length ? "bad" : "ok", checks.namesMissing.length
          ? t("renewal.install.check.names.bad", { names: checks.namesMissing.join(", ") }) : t("renewal.install.check.names.ok"))}
        {checks.notYetValid && check("warn", t("renewal.install.check.notYetValid"))}
        {checks.expired && check("warn", t("renewal.install.check.expired"))}
        {!checks.notYetValid && !checks.expired && check("ok", t("renewal.install.check.valid"))}
      </ul>
    </section>
    {blockers.length > 0 && <div id={blockId} className="cert-notice cert-notice-bad">
      <ul>{blockers.map(blocker => <li key={blocker.kind}>{installBlockerText(blocker)}</li>)}</ul>
    </div>}
    {notices.length > 0 && <div className="cert-notice cert-notice-warn">
      <ul>{notices.map(code => <li key={code}>{installWarningText(code)}</li>)}</ul>
    </div>}
  </div>;
}

/** An install that did not go through: what the server said, whether it was rolled back, what to do next. */
export function InstallFailureView({ failure, busy, onReloadPlan, boxRef }: {
  failure: InstallFailure; busy: boolean; onReloadPlan(): void; boxRef?: Ref<HTMLDivElement>;
}) {
  const t = useT();
  return <div ref={boxRef} tabIndex={-1} className="cert-section">
    <div className="cert-notice cert-notice-bad" role="alert">
      <p>{failure.message}</p>
      {failure.kind === "rolledBack" && <p>{t("renewal.install.failure.rolledBack")}</p>}
      {failure.kind === "incomplete" && <>
        {failure.paths.length > 0 && <>
          <p>{t("renewal.install.failure.paths")}</p>
          <ul className="renewal-paths">{failure.paths.map(path => <li key={path}><code className="cert-mono">{path}</code></li>)}</ul>
        </>}
        {failure.backupDir && <p>{t("renewal.install.failure.backup")} <code className="cert-mono">{failure.backupDir}</code></p>}
        <p>{t("renewal.install.failure.recheck")}</p>
      </>}
    </div>
    {failure.kind !== "changed" && <Output text={failure.output} label={t("renewal.install.failure.output")} />}
    {/* After any failure the shown plan is used up (its backup folder may exist, the server may have changed). */}
    {<div className="cert-row"><button type="button" disabled={busy} onClick={onReloadPlan}>{t("renewal.install.reloadPlan")}</button></div>}
  </div>;
}

/** Result of a finished install: checks, changed files and links, backup, the revert commands and the hint that Apache still runs the old configuration. */
export function InstallResultView({ result, reloaded, copied, copyFailed = false, markError = "", onCopy, boxRef, headingId }: {
  result: InstallResult; reloaded: boolean; copied: boolean; copyFailed?: boolean; markError?: string; onCopy(): void; boxRef?: Ref<HTMLElement>; headingId: string;
}) {
  const t = useT();
  const commands = result.revertCommands.join("\n");
  return <section ref={boxRef} tabIndex={-1} className="cert-section" aria-labelledby={headingId}>
    <h3 id={headingId}>{t("renewal.install.result.heading")}</h3>
    {!reloaded && <p className="cert-notice cert-notice-warn">{t("renewal.install.result.notLoaded")}</p>}
    {markError && <p className="cert-notice cert-notice-warn">{t("renewal.install.result.markFailed", { message: markError })}</p>}
    <ul className="renewal-checks">
      <li className="renewal-check"><Badge tone={result.configtest.syntaxOk ? "ok" : "bad"}>{t(result.configtest.syntaxOk ? "renewal.install.state.ok" : "renewal.install.state.bad")}</Badge>
        <span>{t("renewal.install.result.configtest")}</span></li>
      <li className="renewal-check"><Badge tone={result.keyCheck.ok ? "ok" : "bad"}>{t(result.keyCheck.ok ? "renewal.install.state.ok" : "renewal.install.state.bad")}</Badge>
        <span>{t("renewal.install.result.keyCheck")}</span></li>
    </ul>
    {result.configtest.warning && <div className="cert-notice cert-notice-warn">
      <p>{t("renewal.install.result.markerWarning")}</p>
      <Output text={result.configtest.warning} label={t("renewal.install.failure.output")} />
    </div>}
    <dl className="cert-fields">
      <div className="cert-field cert-field-wide"><dt>{t("renewal.install.file.certificate")}</dt><dd><code className="cert-mono">{result.certificatePath}</code></dd></div>
      {result.chainPath && <div className="cert-field cert-field-wide"><dt>{t("renewal.install.file.chain")}</dt><dd><code className="cert-mono">{result.chainPath}</code></dd></div>}
      {result.changedFiles.length > 0 && <div className="cert-field cert-field-wide"><dt>{t("renewal.install.result.files")}</dt>
        <dd><ul className="renewal-paths">{result.changedFiles.map(path => <li key={path}><code className="cert-mono">{path}</code></li>)}</ul></dd></div>}
      {result.changedLinks.length > 0 && <div className="cert-field cert-field-wide"><dt>{t("renewal.install.result.links")}</dt>
        <dd><ul className="renewal-paths">{result.changedLinks.map(path => <li key={path}><code className="cert-mono">{path}</code></li>)}</ul></dd></div>}
      <div className="cert-field cert-field-wide"><dt>{t("renewal.install.result.backup")}</dt><dd><code className="cert-mono">{result.backupDir}</code></dd></div>
    </dl>
    <div className="cert-section">
      <strong>{t("renewal.install.revert.heading")}</strong>
      <p className="cert-muted">{t("renewal.install.revert.text")}</p>
      <pre className="cert-mono" tabIndex={0} aria-label={t("renewal.install.revert.heading")}>{commands}</pre>
      <div><button type="button" onClick={onCopy}>{copied ? t("cert.req.copied") : t("renewal.install.revert.copy")}</button></div>
      {copyFailed && <p className="cert-notice cert-notice-bad" role="alert">{t("renewal.install.revert.copyFailed")}</p>}
    </div>
  </section>;
}

/** Outcome of the Apache reload. */
export function ReloadResultView({ reload, boxRef, headingId }: { reload: ReloadResult; boxRef?: Ref<HTMLElement>; headingId: string }) {
  const t = useT();
  return <section ref={boxRef} tabIndex={-1} className="cert-section" aria-labelledby={headingId}>
    <h3 id={headingId}>{t("renewal.install.reload.heading")}</h3>
    <p className={reload.active ? "cert-notice cert-notice-good" : "cert-notice cert-notice-bad"}>
      {t(reload.active ? "renewal.install.reload.done" : "renewal.install.reload.inactive")} {t(reload.method === "systemctl" ? "renewal.install.reload.method.systemctl" : "renewal.install.reload.method.graceful")}
    </p>
  </section>;
}

export function ReloadErrorView({ failure, boxRef }: { failure: ReloadFailure; boxRef?: Ref<HTMLDivElement> }) {
  const t = useT();
  return <div ref={boxRef} tabIndex={-1} className="cert-section">
    <p className="cert-notice cert-notice-bad" role="alert">{failure.message}</p>
    <Output text={failure.output} label={t("renewal.install.failure.output")} />
  </div>;
}

const servedTone = { new: "ok", old: "warn", foreign: "warn", error: "bad" } as const;

/** One row per name the plan lists; every check runs only on a click. */
export function ServedCheckList({ targets, entries, disabled, onVerify, onVerifyAll, headingId }: {
  targets: readonly InstallCheckTarget[]; entries: Readonly<Record<string, VerifyEntry>>; disabled: boolean;
  onVerify(target: InstallCheckTarget): void; onVerifyAll(): void; headingId: string;
}) {
  const t = useT();
  const anyBusy = targets.some(target => entries[verifyKey(target)]?.status === "busy");
  return <section className="cert-section" aria-labelledby={headingId}>
    <h3 id={headingId}>{t("renewal.install.verify.heading")}</h3>
    <p className="cert-muted">{t("renewal.install.verify.hint")}</p>
    {targets.length === 0 ? <p className="cert-muted">{t("renewal.install.verify.none")}</p> : <>
      <ul className="renewal-served">
        {targets.map(target => {
          const key = verifyKey(target);
          const entry = entries[key];
          return <li key={key} className="renewal-served-row">
            <code className="cert-mono">{key}</code>
            <button type="button" disabled={disabled || entry?.status === "busy"}
              aria-label={t("renewal.actionFor", { action: t("renewal.install.verify.run"), name: key })} onClick={() => onVerify(target)}>{t("renewal.install.verify.run")}</button>
            <span className="renewal-served-result" aria-live="polite">
              {entry?.status === "busy" && t("renewal.install.verify.busy")}
              {entry?.status === "error" && <><Badge tone="bad">{t("renewal.install.verify.state.error")}</Badge> {entry.message}</>}
              {entry?.status === "done" && <>
                <Badge tone={servedTone[entry.state]}>{t(`renewal.install.verify.state.${entry.state}`)}</Badge>
                {entry.state === "error" && entry.result.handshakeError && <> {entry.result.handshakeError}</>}
                {entry.result.servedSha256 && <> <small className="cert-muted">{t("renewal.install.verify.fingerprint", { fingerprint: fingerprintShort(entry.result.servedSha256) })}</small></>}
              </>}
            </span>
          </li>;
        })}
      </ul>
      {targets.length > 1 && <div><button type="button" disabled={disabled || anyBusy} onClick={onVerifyAll}>{t("renewal.install.verify.runAll")}</button></div>}
    </>}
  </section>;
}

export interface RenewalInstallDialogProps {
  server: ServerConnection;
  cert: CertificateSummary;
  /** Vhost name, shown in the title. */
  name: string;
  source: InstallSource;
  loadMaterial: InstallMaterialLoader;
  promptChannel: NpmPromptChannel;
  onCopy(value: string): Promise<boolean>;
  /** The install changed the server (rescan needed). */
  onChanged(): void;
  onClose(): void;
  /** Backend access; defaults to the Tauri commands of `server`. */
  api?: InstallApi;
}

/** Installs the imported certificate of a prepared renewal on the server: preview, install, Apache reload, served-certificate check. */
export function RenewalInstallDialog({ server, cert, name, source, loadMaterial, promptChannel, onCopy, onChanged, onClose, api }: RenewalInstallDialogProps) {
  const t = useT();
  const dialog = useModal();
  const titleId = useId();
  const blockId = useId();
  const resultId = useId();
  const reloadId = useId();
  const verifyId = useId();
  const forcedId = useId();
  const mounted = useRef(true);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const failureBox = useRef<HTMLDivElement>(null);
  const resultBox = useRef<HTMLElement>(null);
  const reloadedBox = useRef<HTMLElement>(null);
  const reloadErrorBox = useRef<HTMLDivElement>(null);
  const confirmButton = useRef<HTMLButtonElement>(null);
  const askButton = useRef<HTMLButtonElement>(null);
  const changed = useRef(onChanged);
  changed.current = onChanged;
  const flowRef = useRef<InstallFlow | null>(null);
  if (!flowRef.current) {
    flowRef.current = new InstallFlow({
      api: api ?? serverInstallApi(server, promptChannel), source, cert, sudo: server.sudo,
      loadMaterial: () => loadMaterial(source.entry), onInstalled: () => changed.current(),
      markInstalled: result => markRenewalInstalled(source.entry.path, { serverId: server.id, certificatePath: result.certificatePath, backupDir: result.backupDir }),
    });
  }
  const flow = flowRef.current;
  const state = useSyncExternalStore(flow.subscribe, flow.getState, flow.getState);
  const [confirming, setConfirming] = useState(false);
  const [copied, setCopied] = useState(false);
  const [copyFailed, setCopyFailed] = useState(false);
  const statusLine = useRef<HTMLParagraphElement>(null);

  useEffect(() => {
    mounted.current = true;
    flow.start();
    return () => { mounted.current = false; flow.dispose(); clearTimeout(copyTimer.current); };
  }, [flow]);
  // Controls that disappear or get disabled hand the focus to the new content instead of losing it.
  useEffect(() => { if (state.failure) failureBox.current?.focus(); }, [state.failure]);
  useEffect(() => { if (state.result) resultBox.current?.focus(); }, [!!state.result]);
  useEffect(() => { if (state.reloaded) reloadedBox.current?.focus(); }, [!!state.reloaded]);
  useEffect(() => { if (state.reloadError) reloadErrorBox.current?.focus(); }, [state.reloadError]);
  const wasConfirming = useRef(false);
  useEffect(() => {
    if (confirming) confirmButton.current?.focus();
    else if (wasConfirming.current && !flow.getState().reloading) askButton.current?.focus();
    wasConfirming.current = confirming;
  }, [confirming]);

  const forced = bundleForced(state.plan);
  const busy = state.installing || state.reloading;
  const allowed = canInstall(state, server.sudo);
  const blocked = !!state.plan && installBlockers(state.plan, server.sudo).length > 0;
  const status = state.installing ? t("renewal.install.busy")
    : state.reloading ? t("renewal.install.reload.busy")
      : state.reloaded ? t("renewal.install.reload.status")
        : state.result ? t("renewal.install.result.status")
          : state.planLoading ? t(state.plan ? "renewal.install.refreshing" : "renewal.install.loading") : "";
  const close = () => { if (!busy) onClose(); };
  const copyCommands = async () => {
    if (!state.result) return;
    const ok = await onCopy(state.result.revertCommands.join("\n"));
    if (!mounted.current) return;
    clearTimeout(copyTimer.current);
    setCopied(ok); setCopyFailed(!ok);
    copyTimer.current = setTimeout(() => { if (mounted.current) { setCopied(false); setCopyFailed(false); } }, 3000);
  };
  const startReload = () => {
    setConfirming(false);
    void flow.reload();
    // The confirm button disappears: the status line takes the focus so it does not fall back to the page.
    statusLine.current?.focus();
  };

  return <dialog ref={dialog} className="ssh-dialog renewal-dialog" aria-modal="true" aria-labelledby={titleId}
    onCancel={event => { event.preventDefault(); event.stopPropagation(); if (confirming) setConfirming(false); else close(); }}>
    <form className="cert-section" noValidate onSubmit={event => { event.preventDefault(); if (!state.result) void flow.install(); }}>
      <h2 id={titleId}>{t("renewal.install.title", { name })}</h2>
      <p ref={statusLine} tabIndex={-1} role="status" className="cert-muted">
        {state.planLoading || busy ? <span className="renewal-spinner" aria-hidden="true" /> : null}{status}
      </p>
      {!state.result && <div className="cert-section">
        <label className="cert-check"><input type="checkbox" checked={state.bundle || forced}
          disabled={busy || forced || state.failure?.kind === "incomplete" || (state.planLoading && !state.plan && !state.planError)}
          aria-describedby={forced ? forcedId : undefined}
          onChange={event => flow.setBundle(event.target.checked)} />{t("renewal.install.bundle")}</label>
        <small id={forcedId} className="cert-muted">{t(forced ? "renewal.install.bundle.forced" : "renewal.install.bundle.hint")}</small>
      </div>}
      {state.planError && <div className="cert-section">
        <p className="cert-notice cert-notice-bad" role="alert">{state.planError}</p>
        <Output text={state.planOutput} label={t("renewal.install.failure.output")} />
        <div className="cert-row"><button type="button" disabled={state.planLoading} onClick={() => void flow.loadPlan()}>{t("renewal.retry")}</button></div>
      </div>}
      {!state.result && state.plan && <InstallPlanView plan={state.plan} sudo={server.sudo} blockId={blockId} />}
      {state.failure && <InstallFailureView failure={state.failure} busy={busy || state.planLoading} onReloadPlan={() => void flow.loadPlan()} boxRef={failureBox} />}
      {state.result && <InstallResultView result={state.result} reloaded={!!state.reloaded} copied={copied} copyFailed={copyFailed} markError={state.markError} onCopy={() => void copyCommands()}
        boxRef={resultBox} headingId={resultId} />}
      {state.reloadError && <ReloadErrorView failure={state.reloadError} boxRef={reloadErrorBox} />}
      {confirming && <div className="cert-notice cert-notice-info">
        <p>{t("renewal.install.reload.confirm")}</p>
        <div className="cert-row">
          <button ref={confirmButton} type="button" className="cert-primary" disabled={busy} onClick={startReload}>{t("renewal.install.reload.run")}</button>
          <button type="button" onClick={() => setConfirming(false)}>{t("common.cancel")}</button>
        </div>
      </div>}
      {state.reloaded && <>
        <ReloadResultView reload={state.reloaded} boxRef={reloadedBox} headingId={reloadId} />
        <ServedCheckList targets={state.plan?.checkTargets ?? []} entries={state.verify} disabled={false} headingId={verifyId}
          onVerify={target => void flow.verify(target)} onVerifyAll={() => void flow.verifyAll()} />
      </>}
      <div className="dialog-actions">
        <button type="button" data-autofocus="" disabled={busy} onClick={close}>{state.result ? t("common.close") : t("common.cancel")}</button>
        {!state.result && <button type="submit" className="cert-primary" disabled={!allowed} aria-busy={state.installing}
          aria-describedby={blocked ? blockId : undefined}>{t("renewal.install.run")}</button>}
        {state.result && !state.reloaded && !confirming && <button ref={askButton} type="button" className="cert-primary" disabled={busy} aria-busy={state.reloading}
          onClick={() => setConfirming(true)}>{t("renewal.install.reload.open")}</button>}
      </div>
    </form>
  </dialog>;
}
