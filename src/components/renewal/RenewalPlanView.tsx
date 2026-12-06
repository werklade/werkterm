import { useId } from "react";
import { useT } from "../../i18n";
import {
  RENEWAL_KEY_CHOICES, blockerText, planBlockers, planNotes, type OrgOption,
} from "../../lib/renewal";
import { serverErrorText, sudoStatusText, type RenewalPlan } from "../../lib/servers";
import { PasswordField } from "../PasswordField";
import "./Renewal.css";

export interface PlanViewProps {
  plan: RenewalPlan;
  domain: string;
  fromText: string;
  toText: string;
  periodError: string;
  onFrom(value: string): void;
  onTo(value: string): void;
  /** A month input lost focus: the period error is checked then, not per keystroke. */
  onPeriodBlur?(): void;
  keyId: string;
  onKey(id: string): void;
  orgs: readonly OrgOption[];
  orgId: string;
  onOrg(id: string): void;
  orgError: string;
  passphraseOn: boolean;
  passphrase: string;
  passphraseVisible: boolean;
  onPassphraseOn(on: boolean): void;
  onPassphrase(value: string): void;
  onPassphraseVisible(): void;
  /** Repetition of the passphrase; submit stays blocked while it differs. */
  repeat: string;
  repeatVisible: boolean;
  repeatError: string;
  onRepeat(value: string): void;
  onRepeatVisible(): void;
  disabled: boolean;
  /** The month inputs stay usable while a plan loads (a newer edit replaces the load); default: `disabled`. */
  periodDisabled?: boolean;
  /** Reason the primary button is disabled (server mode); shown and referenced by the button. */
  blockReason: string | null;
  blockId: string;
  /** Periods the scan found prepared on the server; an existing target period among them gets a specific hint. */
  preparedPeriods?: readonly string[];
}

const problemSudo = ["passwordMissing", "wrongPassword", "denied", "failed"];

/** Plan of one renewal: names, period, key, organisation, target paths and warnings. Local mode for certificates outside a store layout. */
export function RenewalPlanView(props: PlanViewProps) {
  const { plan, domain, disabled, blockReason, blockId } = props;
  const t = useT();
  const id = useId();
  const local = plan.layout === "none";
  const blockers = planBlockers(plan);
  const notes = planNotes(plan);
  const periodErrorId = `${id}-period-error`;
  const orgErrorId = `${id}-org-error`;
  const repeatErrorId = `${id}-repeat-error`;
  const formatId = `${id}-period-format`;
  const periodDisabled = props.periodDisabled ?? disabled;
  const periodDescribedBy = props.periodError ? `${formatId} ${periodErrorId}` : formatId;
  return <div className="cert-section">
    <dl className="cert-fields">
      <div className="cert-field"><dt>{t("renewal.domain")}</dt><dd>{domain}</dd></div>
      <div className="cert-field cert-field-wide"><dt>{t("cert.req.result.names")}</dt>
        <dd><ul className="cert-sans">{plan.names.map(name => <li key={name}>{name}</li>)}</ul></dd></div>
    </dl>
    {plan.orderOptions.length > 0 && <div className="cert-notice cert-notice-info">
      <ul>{plan.orderOptions.map(name => <li key={name}>{t("renewal.orderOption", { name })}</li>)}</ul>
    </div>}
    {plan.droppedNames.length > 0 && <p className="cert-notice cert-notice-info">{t("renewal.dropped", { names: plan.droppedNames.join(", ") })}</p>}
    {local && <p className="cert-notice cert-notice-info">{t("renewal.local.info")}</p>}
    {!local && <fieldset className="cert-plain" aria-describedby={props.periodError ? periodErrorId : undefined}>
      <legend>{t("renewal.period")}</legend>
      <div className="renewal-period">
        <div className="cert-input">
          <label htmlFor={`${id}-from`}>{t("renewal.period.from")}</label>
          <input id={`${id}-from`} type="month" value={props.fromText} disabled={periodDisabled} placeholder={t("renewal.period.placeholder")}
            aria-invalid={props.periodError ? true : undefined} aria-describedby={periodDescribedBy}
            onChange={event => props.onFrom(event.target.value)} onBlur={props.onPeriodBlur} />
        </div>
        <div className="cert-input">
          <label htmlFor={`${id}-to`}>{t("renewal.period.to")}</label>
          <input id={`${id}-to`} type="month" value={props.toText} disabled={periodDisabled} placeholder={t("renewal.period.placeholder")}
            aria-invalid={props.periodError ? true : undefined} aria-describedby={periodDescribedBy}
            onChange={event => props.onTo(event.target.value)} onBlur={props.onPeriodBlur} />
        </div>
      </div>
      <p id={formatId} className="cert-muted cert-hint">{t("renewal.period.format")}</p>
      {props.periodError && <p id={periodErrorId} className="cert-field-error" role="alert">{props.periodError}</p>}
      <p className="cert-muted cert-hint">{t("renewal.period.name", { name: plan.period.name })}</p>
    </fieldset>}
    <div className="cert-input">
      <label htmlFor={`${id}-key`}>{t("cert.req.key")}</label>
      <select id={`${id}-key`} value={props.keyId} disabled={disabled} onChange={event => props.onKey(event.target.value)}>
        {RENEWAL_KEY_CHOICES.map(choice => <option key={choice.id} value={choice.id}>{choice.label}</option>)}
      </select>
      <p className="cert-muted cert-hint">{t("renewal.key.current", { key: plan.publicKey })}</p>
    </div>
    <div className="cert-input">
      <label htmlFor={`${id}-org`}>{t("cert.req.org.organization")}</label>
      <select id={`${id}-org`} value={props.orgId} disabled={disabled} aria-invalid={props.orgError ? true : undefined}
        aria-describedby={props.orgError ? orgErrorId : undefined} onChange={event => props.onOrg(event.target.value)}>
        {props.orgs.map(option => <option key={option.id} value={option.id}>{option.label}</option>)}
      </select>
      {props.orgError && <p id={orgErrorId} className="cert-field-error" role="alert">{props.orgError}</p>}
    </div>
    {local && <div className="cert-section">
      <label className="cert-check"><input type="checkbox" checked={props.passphraseOn} disabled={disabled}
        onChange={event => props.onPassphraseOn(event.target.checked)} />{t("renewal.passphrase.use")}</label>
      {props.passphraseOn && <div className="cert-input">
        <label htmlFor={`${id}-passphrase`}>{t("cert.req.passphrase")}</label>
        <PasswordField id={`${id}-passphrase`} autoComplete="new-password" disabled={disabled} value={props.passphrase}
          visible={props.passphraseVisible} onToggle={props.onPassphraseVisible} onChange={event => props.onPassphrase(event.target.value)} />
        <label htmlFor={`${id}-repeat`}>{t("keygen.repeat")}</label>
        <PasswordField id={`${id}-repeat`} autoComplete="new-password" disabled={disabled} value={props.repeat}
          visible={props.repeatVisible} onToggle={props.onRepeatVisible} aria-invalid={props.repeatError ? true : undefined}
          aria-describedby={props.repeatError ? repeatErrorId : undefined} onChange={event => props.onRepeat(event.target.value)} />
        {props.repeatError && <p id={repeatErrorId} className="cert-field-error" role="alert">{props.repeatError}</p>}
        <p className="cert-muted cert-hint">{t("renewal.passphrase.hint")}</p>
      </div>}
    </div>}
    {!local && <dl className="cert-fields">
      <div className="cert-field cert-field-wide"><dt>{t("renewal.target")}</dt><dd>
        <ul className="renewal-paths">
          {plan.keyPath && <li>{t("renewal.target.key")}: <code className="cert-mono">{plan.keyPath}</code></li>}
          {plan.csrPath && <li>{t("renewal.target.csr")}: <code className="cert-mono">{plan.csrPath}</code></li>}
          {plan.create.map(entry => <li key={entry.path}>{t(entry.kind === "dir" ? "renewal.create.dir" : "renewal.create.file")}: <code className="cert-mono">{entry.path}</code></li>)}
        </ul>
      </dd></div>
      <div className="cert-field"><dt>OpenSSL</dt><dd>{plan.openssl.available ? plan.openssl.version ?? t("renewal.openssl.available") : t("renewal.openssl.missing")}</dd></div>
      <div className={problemSudo.includes(plan.sudoStatus) ? "cert-field cert-field-bad" : "cert-field"}><dt>sudo</dt><dd>{sudoStatusText(plan.sudoStatus)}</dd></div>
    </dl>}
    {notes.length > 0 && <div className="cert-notice cert-notice-warn">
      <ul>{notes.map(code => <li key={code}>{serverErrorText(code)}</li>)}</ul>
    </div>}
    {!local && blockers.length > 0 && <div id={blockId} className="cert-notice cert-notice-bad">
      <ul>{blockers.map(code => <li key={code}>{blockerText(code, plan, props.preparedPeriods)}</li>)}</ul>
    </div>}
    {!local && blockers.length === 0 && blockReason && <p id={blockId} className="cert-notice cert-notice-bad">{blockReason}</p>}
  </div>;
}
