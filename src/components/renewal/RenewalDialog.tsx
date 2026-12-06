import { useEffect, useId, useMemo, useRef, useState, type Ref } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { useT } from "../../i18n";
import { errorText } from "../../lib/backendError";
import type { OrgForm } from "../../lib/certs";
import {
  DEFAULT_RENEWAL_KEY, NO_ORG, PERIOD_DEBOUNCE_MS, certTarget, defaultOrgId, monthValue, orgOptions, passphraseState, periodEdit, periodErrorText,
  renewalKey, runLocalRenewal, runServerPrepare, serverOrganization, serverPrepareBlock, suggestedKeyId, validRenewalOrg, type PreparedView,
} from "../../lib/renewal";
import type { NpmPromptChannel } from "../../lib/npm";
import { planServerRenewal, serverErrorText, type CertificateSummary, type RenewalMonths, type RenewalPlan, type ServerConnection } from "../../lib/servers";
import type { CertOrgProfile } from "../../lib/settings";
import { useModal } from "../useModal";
import { RenewalPlanView } from "./RenewalPlanView";
import "./Renewal.css";

/** Result of a prepared renewal: CSR with copy button, folder and the next steps. */
export function PreparedSummary({ view, orderOptions, copied, onCopy, onReveal, resultRef, headingId }: {
  view: PreparedView;
  orderOptions: readonly string[];
  copied: boolean;
  onCopy(): void;
  onReveal(): void;
  resultRef?: Ref<HTMLElement>;
  headingId: string;
}) {
  const t = useT();
  const pemId = useId();
  return <section ref={resultRef} tabIndex={-1} className="cert-section" aria-labelledby={headingId}>
    <h3 id={headingId}>{t("renewal.done.heading")}</h3>
    <p role="status">{t(view.mode === "server" ? "renewal.done.server" : "renewal.done.local")}</p>
    <dl className="cert-fields">
      {view.period && <div className="cert-field"><dt>{t("renewal.period")}</dt><dd>{view.period}</dd></div>}
      <div className="cert-field cert-field-wide"><dt>{t("cert.req.result.folder")}</dt><dd><code className="cert-mono">{view.recordFolder}</code></dd></div>
    </dl>
    <div className="cert-input">
      <label htmlFor={pemId}>{t("cert.csr.pem")}</label>
      <textarea id={pemId} readOnly rows={8} value={view.csrPem} spellCheck={false} />
    </div>
    <div className="cert-row">
      <button type="button" onClick={onCopy}>{copied ? t("cert.req.copied") : t("cert.req.copyCsr")}</button>
      <button type="button" onClick={onReveal}>{t("cert.overview.openFolder")}</button>
    </div>
    <div>
      <strong>{t("renewal.next.heading")}</strong>
      <ol>
        <li>{t("renewal.next.submit")}</li>
        {orderOptions.map(name => <li key={name}>{t("renewal.orderOption", { name })}</li>)}
        <li>{t("renewal.next.import")}</li>
      </ol>
    </div>
  </section>;
}

export interface RenewalDialogProps {
  server: ServerConnection;
  cert: CertificateSummary;
  /** Name of the vhost, shown in the title. */
  name: string;
  promptChannel: NpmPromptChannel;
  /** Main folder of the local certificate store; the request folder is created inside. */
  storeBase: string;
  profiles: readonly CertOrgProfile[];
  onCopy(value: string): Promise<boolean>;
  /** Something was created: "server" (key and CSR on the server, local CSR) or "local" (local folder only). */
  onChanged(mode: PreparedView["mode"]): void;
  onClose(): void;
}

export function RenewalDialog({ server, cert, name, promptChannel, storeBase, profiles, onCopy, onChanged, onClose }: RenewalDialogProps) {
  const t = useT();
  const dialog = useModal();
  const titleId = useId();
  const blockId = useId();
  const resultId = useId();
  const mounted = useRef(true);
  const run = useRef(0);
  const inFlight = useRef(false);
  const initialized = useRef(false);
  const resultBox = useRef<HTMLElement>(null);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const periodTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [plan, setPlan] = useState<RenewalPlan | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState("");
  const [fromText, setFromText] = useState("");
  const [toText, setToText] = useState("");
  const [periodError, setPeriodError] = useState("");
  const [keyId, setKeyId] = useState(DEFAULT_RENEWAL_KEY);
  const [orgId, setOrgId] = useState(NO_ORG);
  const [passphraseOn, setPassphraseOn] = useState(false);
  const [passphrase, setPassphrase] = useState("");
  const [repeat, setRepeat] = useState("");
  const [passphraseVisible, setPassphraseVisible] = useState(false);
  const [repeatVisible, setRepeatVisible] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [changed, setChanged] = useState(false);
  const [done, setDone] = useState<PreparedView | null>(null);
  const [copied, setCopied] = useState(false);

  const load = async (period?: RenewalMonths) => {
    clearTimeout(periodTimer.current);
    const current = ++run.current;
    setLoading(true); setLoadError(""); setError(""); setChanged(false);
    try {
      const next = await planServerRenewal(server, promptChannel(), certTarget(cert), period);
      if (!mounted.current || run.current !== current) return;
      setPlan(next);
      if (!initialized.current) {
        initialized.current = true;
        setKeyId(suggestedKeyId(next));
        setOrgId(defaultOrgId(next.subjectOrg));
      }
      setFromText(monthValue(next.period.from));
      setToText(monthValue(next.period.to));
      setPeriodError("");
    } catch (reason) {
      if (mounted.current && run.current === current) setLoadError(serverErrorText(reason));
    } finally {
      if (mounted.current && run.current === current) setLoading(false);
    }
  };
  const loadRef = useRef(load);
  loadRef.current = load;
  useEffect(() => {
    mounted.current = true;
    void loadRef.current();
    return () => { mounted.current = false; run.current++; clearTimeout(copyTimer.current); clearTimeout(periodTimer.current); };
  }, []);
  useEffect(() => { if (done) resultBox.current?.focus(); }, [done]);

  const subject: OrgForm = plan?.subjectOrg ?? { organization: "", locality: "", state: "", country: "" };
  const orgs = useMemo(() => orgOptions(subject, profiles), [plan, profiles]);
  const selected = orgs.find(option => option.id === orgId) ?? orgs[0];
  const org = selected.org;
  const local = plan?.layout === "none";
  const orgError = !local && !validRenewalOrg(serverOrganization(org)) ? t("error.SERVER_CERTS_RENEWAL_INVALID_ORG") : "";
  const preparedPeriods = useMemo(() => cert.preparedPeriods.map(item => item.period), [cert]);
  const blockReason = plan && !local ? serverPrepareBlock(plan, preparedPeriods) : null;
  // The shown months must be the ones the loaded plan was built for (a failed re-plan keeps the old plan).
  const planMatchesInputs = !!plan && (local
    || (monthValue(plan.period.from) === fromText && monthValue(plan.period.to) === toText));
  // A protected key needs a passphrase typed twice; otherwise the key would silently be written unencrypted or with a typo.
  const secretState = local ? passphraseState(passphraseOn, passphrase, repeat) : "off";
  const repeatError = secretState === "mismatch" && repeat ? t("keygen.mismatch") : "";
  const canSubmit = !!plan && !loading && !busy && !loadError && planMatchesInputs && (secretState === "off" || secretState === "ok")
    && !periodError && !orgError && !blockReason;

  // Typing only schedules the re-plan; errors show on blur. Any edit invalidates an older load so it cannot overwrite the input.
  const editPeriod = (from: string, to: string) => {
    setFromText(from); setToText(to);
    clearTimeout(periodTimer.current);
    run.current++;
    setLoading(false);
    const edit = periodEdit(from, to, plan?.period ?? null);
    if (edit.kind === "same" || edit.kind === "load") setPeriodError("");
    if (edit.kind !== "load") return;
    periodTimer.current = setTimeout(() => { if (mounted.current) void load(edit.period); }, PERIOD_DEBOUNCE_MS);
  };
  const checkPeriod = () => setPeriodError(periodErrorText(periodEdit(fromText, toText, plan?.period ?? null)));
  const reload = () => {
    const edit = periodEdit(fromText, toText, null);
    void load(edit.kind === "load" && !local ? edit.period : undefined);
  };

  const submit = async () => {
    if (!plan || !canSubmit || inFlight.current) return;
    inFlight.current = true;
    setBusy(true); setError(""); setChanged(false);
    const target = certTarget(cert);
    const key = renewalKey(keyId);
    const secret = passphraseOn ? passphrase : "";
    try {
      const outcome = local
        ? await runLocalRenewal({ server, plan, target, key, org, passphrase: secret, baseDir: storeBase })
        : await runServerPrepare({ server, onPrompt: promptChannel(), plan, target, key, organization: serverOrganization(org), storeBase });
      // Report the change even when the dialog closed meanwhile: the lists must show what now exists.
      if (outcome.kind === "ok") onChanged(outcome.view.mode);
      if (!mounted.current) return;
      if (outcome.kind === "ok") setDone(outcome.view);
      else { setError(outcome.message); setChanged(outcome.kind === "changed"); }
    } finally {
      // The passphrase never outlives an attempt, successful or not.
      setPassphrase(""); setRepeat("");
      inFlight.current = false;
      if (mounted.current) setBusy(false);
    }
  };
  const copyCsr = async () => {
    if (!done) return;
    const ok = await onCopy(done.csrPem);
    if (!mounted.current || !ok) return;
    clearTimeout(copyTimer.current);
    setCopied(true);
    copyTimer.current = setTimeout(() => setCopied(false), 3000);
  };
  const close = () => { if (!busy) onClose(); };

  return <dialog ref={dialog} className="ssh-dialog renewal-dialog" aria-modal="true" aria-labelledby={titleId}
    onCancel={event => { event.preventDefault(); event.stopPropagation(); close(); }}>
    <form className="cert-section" noValidate onSubmit={event => { event.preventDefault(); void submit(); }}>
      <h2 id={titleId}>{t("renewal.title", { name })}</h2>
      {done ? <PreparedSummary view={done} orderOptions={plan?.orderOptions ?? []} copied={copied} headingId={resultId} resultRef={resultBox}
        onCopy={() => void copyCsr()}
        onReveal={() => void revealItemInDir(done.recordFolder).catch((reason: unknown) => { if (mounted.current) setError(errorText(reason)); })} />
        : <>
          <p role="status" className="cert-muted">
            {loading ? <><span className="renewal-spinner" aria-hidden="true" />{t(plan ? "renewal.reloading" : "renewal.loading")}</> : busy ? t("renewal.busy") : ""}
          </p>
          {loadError && <div className="cert-section">
            <p className="cert-notice cert-notice-bad" role="alert">{loadError}</p>
            <div className="cert-row"><button type="button" disabled={loading} onClick={reload}>{t("renewal.retry")}</button></div>
          </div>}
          {plan && <RenewalPlanView plan={plan} domain={cert.subjectCn ?? name} fromText={fromText} toText={toText} periodError={periodError}
            onFrom={value => editPeriod(value, toText)} onTo={value => editPeriod(fromText, value)} onPeriodBlur={checkPeriod}
            keyId={keyId} onKey={setKeyId} orgs={orgs} orgId={selected.id} onOrg={setOrgId} orgError={orgError}
            passphraseOn={passphraseOn} passphrase={passphrase} passphraseVisible={passphraseVisible}
            onPassphraseOn={on => { setPassphraseOn(on); if (!on) { setPassphrase(""); setRepeat(""); } }} onPassphrase={setPassphrase}
            onPassphraseVisible={() => setPassphraseVisible(value => !value)}
            repeat={repeat} repeatVisible={repeatVisible} repeatError={repeatError} onRepeat={setRepeat}
            onRepeatVisible={() => setRepeatVisible(value => !value)}
            disabled={busy || loading} periodDisabled={busy} blockReason={blockReason} blockId={blockId} preparedPeriods={preparedPeriods} />}
        </>}
      {error && <div className="cert-section">
        <p className="cert-notice cert-notice-bad" role="alert">{error}</p>
        {changed && <div className="cert-row"><button type="button" disabled={busy || loading} onClick={reload}>{t("renewal.reload")}</button></div>}
      </div>}
      <div className="dialog-actions">
        <button type="button" data-autofocus="" disabled={busy} onClick={close}>{done ? t("common.close") : t("common.cancel")}</button>
        {!done && <button type="submit" className="cert-primary" disabled={!canSubmit} aria-busy={busy}
          aria-describedby={blockReason ? blockId : undefined}>{t("renewal.prepare")}</button>}
      </div>
    </form>
  </dialog>;
}
