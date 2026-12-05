import type { ReactNode } from "react";
import { tp, useT, type TextKey } from "../i18n";
import { commonName, formatDateTime, handshakeText, hostMatchTone, statusBadge, type CertInfo, type CertView, type CsrView, type FetchResult, type Tone } from "../lib/certs";
import type { CertOrgProfile } from "../lib/settings";
import { CertificateProfileField } from "./CertificateProfileField";
import "./CertificateTool.css";

export function Badge({ tone, children }: { tone: Tone | "neutral"; children: ReactNode }) {
  return <span className={`cert-badge cert-badge-${tone}`}>{children}</span>;
}

export function StatusBadge({ cert }: { cert: CertInfo }) {
  const badge = statusBadge(cert);
  return <Badge tone={badge.tone}>{badge.text}</Badge>;
}

function Field({ label, children, wide }: { label: string; children: ReactNode; wide?: boolean }) {
  return <div className={wide ? "cert-field cert-field-wide" : "cert-field"}><dt>{label}</dt><dd>{children}</dd></div>;
}

function CopyValue({ label, value, onCopy }: { label: string; value: string; onCopy(value: string): void }) {
  const t = useT();
  return <span className="cert-copy"><code className="cert-mono">{value}</code>
    <button type="button" className="cert-small-button" title={t("cert.copyField", { name: label })} aria-label={t("cert.copyField", { name: label })} onClick={() => onCopy(value)}>{t("app.copy")}</button></span>;
}

const list = (values: string[]) => values.length ? values.join(", ") : "–";

/** Saved organisation profiles; cards show their "Profil" row only when both are given (not for server results). */
export interface ProfileProps { profiles?: readonly CertOrgProfile[]; onProfilesChange?(profiles: CertOrgProfile[]): void }

export function CertificateCard({ cert, index, total, onCopy, profiles, onProfilesChange }: { cert: CertInfo; index: number; total: number; onCopy(value: string): void } & ProfileProps) {
  const t = useT();
  const title = cert.parse_error ? t("cert.card.unreadable") : commonName(cert.subject);
  return <article className="cert-card" aria-label={title}>
    <header className="cert-card-head">
      <div className="cert-card-title">
        {total > 1 && <span className="cert-muted">{t("cert.card.position", { index: index + 1, total })}</span>}
        <h3>{title}</h3>
      </div>
      {!cert.parse_error && <StatusBadge cert={cert} />}
    </header>
    <dl className="cert-fields">
      {!cert.parse_error && <>
        <Field label={t("cert.field.subject")}>{cert.subject || "–"}</Field>
        <Field label={t("cert.field.issuer")}>{cert.issuer || "–"}</Field>
        <Field label={t("cert.field.validity")}>{t("cert.field.validityRange", { from: formatDateTime(cert.not_before), to: formatDateTime(cert.not_after) })}</Field>
        {profiles && onProfilesChange && <CertificateProfileField subject={cert.subject_org} profiles={profiles} onProfilesChange={onProfilesChange} />}
        <Field label={t("cert.field.sans")} wide>
          {cert.sans.length ? <ul className="cert-sans">{cert.sans.map((san, position) => <li key={position}>{san}</li>)}</ul> : "–"}
          {cert.sans_truncated && <span className="cert-muted">{t("cert.field.sansMore")}</span>}
        </Field>
        <Field label={t("cert.field.keyUsage")}>{list(cert.key_usage)}</Field>
        <Field label={t("cert.field.extendedKeyUsage")}>{list(cert.extended_key_usage)}</Field>
        <Field label={t("cert.field.ca")}>{cert.is_ca ? cert.path_len !== null ? t("cert.field.caPathLen", { length: cert.path_len }) : t("cert.yes") : t("cert.no")}</Field>
        <Field label={t("cert.field.publicKey")}>{cert.public_key}</Field>
        <Field label={t("cert.field.signature")}>{cert.signature_algorithm}</Field>
        <Field label={t("cert.field.selfSigned")}>{t(`cert.field.selfSigned.${cert.self_signed}` as TextKey)}</Field>
        <Field label={t("cert.field.serial")}><code className="cert-mono">{cert.serial}</code></Field>
      </>}
      <Field label={t("cert.field.sha256")} wide><CopyValue label={t("cert.field.sha256")} value={cert.sha256} onCopy={onCopy} /></Field>
      <Field label={t("cert.field.sha1")} wide><CopyValue label={t("cert.field.sha1")} value={cert.sha1} onCopy={onCopy} /></Field>
      {!cert.parse_error && cert.subject_key_id && <Field label={t("cert.field.subjectKeyId")} wide><code className="cert-mono">{cert.subject_key_id}</code></Field>}
      {!cert.parse_error && cert.authority_key_id && <Field label={t("cert.field.authorityKeyId")} wide><code className="cert-mono">{cert.authority_key_id}</code></Field>}
    </dl>
  </article>;
}

export function CsrCard({ csr, profiles, onProfilesChange }: { csr: CsrView } & ProfileProps) {
  const t = useT();
  return <article className="cert-card" aria-label={t("cert.card.csrTitle")}>
    <header className="cert-card-head"><div className="cert-card-title"><h3>{t("cert.card.csrTitle")}</h3></div>
      <Badge tone={csr.signature_valid ? "ok" : "bad"}>{csr.signature_valid ? t("cert.field.signatureOk") : t("cert.field.signatureBad")}</Badge></header>
    <dl className="cert-fields">
      <Field label={t("cert.field.subject")} wide>{csr.subject || "–"}</Field>
      {profiles && onProfilesChange && <CertificateProfileField subject={csr.subject_org} profiles={profiles} onProfilesChange={onProfilesChange} />}
      <Field label={t("cert.field.sans")} wide>{csr.sans.length ? <ul className="cert-sans">{csr.sans.map((san, position) => <li key={position}>{san}</li>)}</ul> : "–"}</Field>
      <Field label={t("cert.field.publicKey")}>{csr.public_key}</Field>
      <Field label={t("cert.field.signature")}>{csr.signature_algorithm}</Field>
      <Field label={t("cert.field.signatureValid")}>{csr.signature_valid ? t("cert.field.signatureOk") : t("cert.field.signatureBad")}</Field>
    </dl>
  </article>;
}

/** Only the first certificate of a chain (the leaf) gets the profile row. */
export function CertificateCards({ certificates, onCopy, profiles, onProfilesChange }: { certificates: CertInfo[]; onCopy(value: string): void } & ProfileProps) {
  return <div className="cert-cards">{certificates.map((cert, index) => <CertificateCard key={index} cert={cert} index={index} total={certificates.length} onCopy={onCopy}
    profiles={index === 0 ? profiles : undefined} onProfilesChange={index === 0 ? onProfilesChange : undefined} />)}</div>;
}

export function UnorderedNotice() {
  const t = useT();
  return <p className="cert-notice cert-notice-warn" role="status">{t("cert.view.unordered")}</p>;
}

/** Result of a TLS chain fetch: connection facts, host match, handshake warning and the received chain. */
export function FetchResultView({ result, onCopy }: { result: FetchResult; onCopy(value: string): void }) {
  const t = useT();
  return <div className="cert-result">
    <dl className="cert-fields cert-summary">
      <Field label={t("cert.server.address")}>{result.address}</Field>
      <Field label={t("cert.server.tls")}>{result.tls_version ?? "–"}</Field>
      <Field label={t("cert.server.cipher")}>{result.cipher_suite ?? "–"}</Field>
      <Field label={t("cert.server.hostMatch")}><Badge tone={hostMatchTone[result.host_match]}>{t(`cert.server.match.${result.host_match}` as TextKey)}</Badge></Field>
    </dl>
    {result.handshake_error && <p className="cert-notice cert-notice-warn" role="status">{t("cert.server.handshake", { error: handshakeText(result.handshake_error) })}</p>}
    {result.certificates.length > 1 && !result.chain_ordered && <UnorderedNotice />}
    <CertificateCards certificates={result.certificates} onCopy={onCopy} />
  </div>;
}

/** Notices and cards of a viewed file. */
export function CertViewResult({ view, onCopy, profiles, onProfilesChange }: { view: CertView; onCopy(value: string): void } & ProfileProps) {
  const t = useT();
  return <div className="cert-result">
    {view.contains_private_key && <p className="cert-notice cert-notice-info">{t("cert.view.privateKey")}</p>}
    {view.skipped_blocks > 0 && <p className="cert-notice cert-notice-warn">{tp("cert.view.skipped", view.skipped_blocks)}</p>}
    {view.certificates.length > 1 && !view.chain_ordered && <UnorderedNotice />}
    <CertificateCards certificates={view.certificates} onCopy={onCopy} profiles={profiles} onProfilesChange={onProfilesChange} />
    {view.csr && <CsrCard csr={view.csr} profiles={profiles} onProfilesChange={onProfilesChange} />}
  </div>;
}
