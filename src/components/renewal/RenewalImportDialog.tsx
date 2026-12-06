import { useEffect, useId, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { hasText, tp, useT, type TextKey } from "../../i18n";
import { errorText } from "../../lib/backendError";
import { formatDate, type RenewalImportResult, type StoreEntry } from "../../lib/certs";
import { extraCertificateNames, runImport } from "../../lib/renewal";
import { useModal } from "../useModal";
import "./Renewal.css";

const IMPORT_EXTENSIONS = ["pem", "crt", "cer", "ca-bundle", "bundle", "p7b", "p7c", "zip", "txt"];

const san = (value: string) => value.replace(/^DNS:/i, "");

/** Preview of what an import would take over: certificate, chain, skipped parts and warnings. */
export function ImportPreview({ result, expectedNames }: { result: RenewalImportResult; expectedNames?: readonly string[] }) {
  const t = useT();
  const extra = extraCertificateNames(result.leaf.sans, expectedNames);
  const reason = (code: string) => hasText(`cert.import.ignored.${code}`) ? t(`cert.import.ignored.${code}` as TextKey) : code;
  return <div className="cert-section">
    <dl className="cert-fields">
      <div className="cert-field cert-field-wide"><dt>{t("cert.field.subject")}</dt><dd>{result.leaf.subject}</dd></div>
      <div className="cert-field cert-field-wide"><dt>{t("cert.field.issuer")}</dt><dd>{result.leaf.issuer}</dd></div>
      <div className="cert-field"><dt>{t("cert.field.validity")}</dt>
        <dd>{t("cert.field.validityRange", { from: formatDate(result.leaf.notBefore), to: formatDate(result.leaf.notAfter) })}</dd></div>
      <div className="cert-field cert-field-wide"><dt>{t("cert.req.result.names")}</dt>
        <dd><ul className="cert-sans">{result.leaf.sans.map(name => <li key={name}>{san(name)}</li>)}</ul></dd></div>
    </dl>
    {extra.length > 0 && <p className="cert-notice cert-notice-info">{t("renewal.import.extraNames", { names: extra.join(", ") })}</p>}
    {result.warnings.length > 0 && <div className="cert-notice cert-notice-warn">
      <ul>{result.warnings.map(code => <li key={code}>{hasText(`cert.import.warning.${code}`) ? t(`cert.import.warning.${code}` as TextKey) : code}</li>)}</ul>
    </div>}
    <div>
      <strong>{tp("renewal.import.chain", result.chain.length)}</strong>
      {result.chain.length > 0 && <ol>{result.chain.map(item => <li key={item.sha256}>{item.subject}</li>)}</ol>}
    </div>
    {result.excludedRoots.length > 0 && <div>
      <strong>{t("renewal.import.roots")}</strong>
      <ul>{result.excludedRoots.map(root => <li key={root.sha256}>{root.subject}</li>)}</ul>
    </div>}
    {result.duplicates > 0 && <p className="cert-muted">{tp("renewal.import.duplicates", result.duplicates)}</p>}
    {(result.ignored.length > 0 || result.ignoredMore > 0) && <div>
      <strong>{t("renewal.import.ignored")}</strong>
      <ul>
        {result.ignored.map((item, index) => <li key={index}>{`${item.name}: ${reason(item.reason)}`}</li>)}
        {result.ignoredMore > 0 && <li>{tp("renewal.import.ignoredMore", result.ignoredMore)}</li>}
      </ul>
    </div>}
  </div>;
}

/** Imports the certificate the CA returned into the local request folder of a prepared renewal (stays local, no upload). */
export function RenewalImportDialog({ entry, onChanged, onClose }: { entry: StoreEntry; onChanged(): void; onClose(): void }) {
  const t = useT();
  const dialog = useModal();
  const titleId = useId();
  const mounted = useRef(true);
  const inFlight = useRef(false);
  const attempt = useRef(0);
  const [sources, setSources] = useState<string[]>([]);
  const [preview, setPreview] = useState<RenewalImportResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [exists, setExists] = useState(false);
  const [written, setWritten] = useState<string | null>(null);
  const expected = entry.csr?.names;

  const closeButton = useRef<HTMLButtonElement>(null);

  useEffect(() => { mounted.current = true; return () => { mounted.current = false; attempt.current++; }; }, []);
  // The choose button is disabled after the import; focus moves to "Schließen" instead of getting lost.
  useEffect(() => { if (written !== null) closeButton.current?.focus(); }, [written]);

  const choose = async () => {
    if (busy || inFlight.current) return;
    inFlight.current = true;
    setError(""); setExists(false);
    try {
      const picked = await open({
        multiple: true, directory: false, title: t("renewal.import.pick"),
        filters: [{ name: t("renewal.import.filter"), extensions: IMPORT_EXTENSIONS }],
      });
      const files = Array.isArray(picked) ? picked : typeof picked === "string" ? [picked] : [];
      if (!mounted.current || files.length === 0) return;
      setSources(files); setPreview(null); setBusy(true);
      const current = ++attempt.current;
      const outcome = await runImport({ folder: entry.path, sources: files, expectedNames: expected, write: false });
      if (!mounted.current || attempt.current !== current) return;
      if (outcome.kind === "ok") setPreview(outcome.result);
      else if (outcome.kind === "error") setError(outcome.message);
    } catch (reason) {
      if (mounted.current) setError(errorText(reason));
    } finally {
      inFlight.current = false;
      if (mounted.current) setBusy(false);
    }
  };
  const commit = async (overwrite: boolean) => {
    if (!preview || busy || inFlight.current) return;
    inFlight.current = true;
    setBusy(true); setError("");
    try {
      const outcome = await runImport({ folder: entry.path, sources, expectedNames: expected, write: true, overwrite });
      if (outcome.kind === "ok") onChanged();
      if (!mounted.current) return;
      // Show what was actually written, not the earlier dry-run preview.
      if (outcome.kind === "ok") { setPreview(outcome.result); setWritten(outcome.result.written ?? ""); setExists(false); }
      else if (outcome.kind === "exists") setExists(true);
      else setError(outcome.message);
    } finally {
      inFlight.current = false;
      if (mounted.current) setBusy(false);
    }
  };
  const close = () => { if (!busy) onClose(); };

  return <dialog ref={dialog} className="ssh-dialog renewal-dialog" aria-modal="true" aria-labelledby={titleId}
    onCancel={event => { event.preventDefault(); event.stopPropagation(); close(); }}>
    <form className="cert-section" noValidate onSubmit={event => { event.preventDefault(); if (!exists) void commit(false); }}>
      <h2 id={titleId}>{t("renewal.import.title", { name: entry.domain })}</h2>
      <p className="cert-muted">{t("renewal.import.hint")}</p>
      <div className="cert-row">
        <button type="button" data-autofocus="" disabled={busy || written !== null} onClick={() => void choose()}>{t(sources.length ? "renewal.import.choose.again" : "renewal.import.choose")}</button>
      </div>
      {sources.length > 0 && <ul className="renewal-paths">{sources.map(source => <li key={source}><code className="cert-mono">{source}</code></li>)}</ul>}
      <p role="status" className="cert-muted">
        {busy ? t(preview ? "renewal.import.writing" : "renewal.import.checking") : written !== null ? (written ? t("renewal.import.done", { file: written }) : t("renewal.import.doneNoFile")) : ""}
      </p>
      {preview && <ImportPreview result={preview} expectedNames={expected} />}
      {exists && <div className="cert-notice cert-notice-warn" role="alert">
        <p>{t("cert.overwrite.text")}</p>
        <div className="cert-row"><button type="button" disabled={busy} onClick={() => void commit(true)}>{t("keygen.overwrite.confirm")}</button></div>
      </div>}
      {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
      <div className="dialog-actions">
        <button ref={closeButton} type="button" disabled={busy} onClick={close}>{written !== null ? t("common.close") : t("common.cancel")}</button>
        {written === null && <button type="submit" className="cert-primary" disabled={!preview || busy || exists} aria-busy={busy}>{t("renewal.import.run")}</button>}
      </div>
    </form>
  </dialog>;
}
