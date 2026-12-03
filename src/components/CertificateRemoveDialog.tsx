import { useId, useState } from "react";
import { tp, useT } from "../i18n";
import { formatDate, type StoreEntry, type StoreRemoveInfo } from "../lib/certs";
import { useModal } from "./useModal";

export interface CertificateUsage {
  connection: string;
  proxyHosts: number;
}

export function CertificateRemoveDialog({ mode, name, project, info, usages, uncheckedConnections, entries, now, busy, error, onClose, onConfirm, onExport }: {
  mode: "archive" | "delete";
  name: string;
  project: boolean;
  info: StoreRemoveInfo;
  usages: CertificateUsage[];
  uncheckedConnections: readonly string[];
  entries: readonly StoreEntry[];
  now: number;
  busy: boolean;
  error: string;
  onClose(): void;
  onConfirm(): void;
  onExport(entry: StoreEntry): void;
}) {
  const t = useT();
  const id = useId();
  const dialog = useModal();
  const [checked, setChecked] = useState(false);
  const deleting = mode === "delete";
  const needsCheck = info.unknown > 0 || uncheckedConnections.length > 0
    || (deleting && (info.validCertificates.length > 0 || usages.length > 0));
  const exportable = entries.filter(entry => entry.certificate);
  const title = deleting ? t("cert.archive.deleteTitle", { name }) : project
    ? t("cert.archive.projectTitle", { name }) : t("cert.archive.title", { name });
  return <dialog ref={dialog} className="ssh-dialog cert-remove-dialog" aria-modal="true" aria-labelledby={id}
    onCancel={event => { event.preventDefault(); event.stopPropagation(); if (!busy) onClose(); }}>
    <h2 id={id}>{title}</h2>
    <div className="cert-section">
      <p>{t("cert.archive.counts", {
        requests: info.requests, keys: info.keys, certificates: info.certificates,
      })}</p>
      {info.validCertificates.length > 0 && <ul>
        {info.validCertificates.map((certificate, index) => {
          const days = Math.max(0, Math.ceil((certificate.notAfter - now) / 86400));
          return <li key={index}>{project && <strong>{certificate.folder} </strong>}
            {tp("cert.archive.valid", days, { date: formatDate(certificate.notAfter) })}</li>;
        })}
      </ul>}
      {usages.length > 0 && <div className="cert-notice cert-notice-warn">
        <ul>{usages.map(({ connection, proxyHosts }, index) =>
          <li key={index}>{tp("cert.archive.npmUsage", proxyHosts, { connection })}</li>)}</ul>
        {!deleting && <p>{t("cert.archive.npmNote")}</p>}
      </div>}
      {info.unknown > 0 && <p className="cert-notice cert-notice-warn">{tp("cert.archive.unknown", info.unknown)}</p>}
      {uncheckedConnections.length > 0 && <ul className="cert-notice cert-notice-warn">
        {uncheckedConnections.map((connection, index) =>
          <li key={index}>{t("cert.archive.npmUnchecked", { connection })}</li>)}
      </ul>}
      {deleting && <p className="cert-notice cert-notice-bad">{t("cert.archive.deleteNote")}</p>}
      {needsCheck && <label className="cert-check">
        <input type="checkbox" required disabled={busy} checked={checked} onChange={event => setChecked(event.target.checked)} />
        {t("cert.archive.acknowledge")}
      </label>}
      {needsCheck && exportable.map(entry => <button key={entry.path} type="button" className="cert-export-before-delete" disabled={busy} onClick={() => onExport(entry)}>
        {project ? t("cert.archive.exportEntry", { name: entry.folderName }) : t("cert.archive.export")}
      </button>)}
      {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
    </div>
    <div className="dialog-actions">
      <button type="button" data-autofocus disabled={busy} onClick={onClose}>{t("common.cancel")}</button>
      <button type="button" className={deleting ? "cert-danger" : undefined} disabled={busy || (needsCheck && !checked)}
        aria-busy={busy} onClick={onConfirm}>{t(deleting ? "cert.archive.delete" : "cert.archive.run")}</button>
    </div>
  </dialog>;
}
