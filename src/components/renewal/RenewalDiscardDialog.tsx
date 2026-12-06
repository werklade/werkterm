import { useEffect, useId, useRef, useState } from "react";
import { useT } from "../../i18n";
import { archiveErrorText, type StoreEntry } from "../../lib/certs";
import { discardShellCommands, remotePeriodFolders, runDiscard, type DiscardResult, type RenewalRemotePaths } from "../../lib/renewal";
import { useModal } from "../useModal";
import "./Renewal.css";

/** Server paths and ready-to-copy shell commands; Werkterm itself removes nothing on the server. */
export function ServerDiscardInfo({ serverName, period, remote, onCopy }: {
  serverName: string;
  period: string | null;
  /** Paths from the renewal record; null when the frontend cannot read them. */
  remote: RenewalRemotePaths | null;
  onCopy(value: string): Promise<boolean>;
}) {
  const t = useT();
  const [copied, setCopied] = useState(false);
  const mounted = useRef(true);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; clearTimeout(copyTimer.current); };
  }, []);
  const paths = remote ? [remote.keyPath, remote.csrPath].filter((path): path is string => !!path) : [];
  const folders = remote ? remotePeriodFolders(remote) : [];
  const commands = remote ? discardShellCommands(remote) : "";
  const copy = async () => {
    const ok = await onCopy(commands);
    if (!mounted.current || !ok) return;
    clearTimeout(copyTimer.current);
    setCopied(true);
    copyTimer.current = setTimeout(() => { if (mounted.current) setCopied(false); }, 3000);
  };
  return <div className="cert-section">
    <p>{t("renewal.discard.server", { server: serverName, period: period ?? "–" })}</p>
    {commands ? <>
      <ul className="renewal-paths">{[...paths, ...folders].map(path => <li key={path}><code className="cert-mono">{path}</code></li>)}</ul>
      <p className="cert-muted">{t("renewal.discard.commands")}</p>
      <pre className="cert-mono" tabIndex={0} aria-label={t("renewal.discard.commands")}>{commands}</pre>
      <p className="cert-muted">{t("renewal.discard.rmdirNote")}</p>
      <div><button type="button" onClick={() => void copy()}>{copied ? t("cert.req.copied") : t("renewal.discard.copyCommands")}</button></div>
    </> : <p className="cert-muted">{t("renewal.discard.noPaths")}</p>}
    <p className="cert-notice cert-notice-warn">{t("renewal.discard.note")}</p>
  </div>;
}

/** Discards a prepared renewal: confirmation, then the local record folder goes to the archive. The server is never touched. */
export function RenewalDiscardDialog({ entry, remote, baseDir, onCopy, onChanged, onClose }: {
  entry: StoreEntry;
  remote: RenewalRemotePaths | null;
  baseDir: string;
  onCopy(value: string): Promise<boolean>;
  onChanged(): void;
  onClose(): void;
}) {
  const t = useT();
  const dialog = useModal();
  const titleId = useId();
  const mounted = useRef(true);
  const inFlight = useRef(false);
  const closeButton = useRef<HTMLButtonElement>(null);
  // With a certificate in the folder the server key may already be in use: no server commands then.
  const serverMode = entry.renewal?.mode === "server" && entry.renewal.keyOnServer && !entry.certificate;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [result, setResult] = useState<DiscardResult | null>(null);

  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  useEffect(() => { if (result) closeButton.current?.focus(); }, [result]);

  const confirm = async () => {
    if (busy || inFlight.current) return;
    inFlight.current = true;
    setBusy(true); setError("");
    try {
      const outcome = await runDiscard({ recordFolder: entry.path, baseDir });
      // The folder is archived even when the dialog closed meanwhile: the lists must reflect it.
      onChanged();
      if (!mounted.current) return;
      setResult(outcome);
    } catch (reason) {
      if (mounted.current) setError(archiveErrorText(reason));
    } finally {
      inFlight.current = false;
      if (mounted.current) setBusy(false);
    }
  };
  const close = () => { if (!busy) onClose(); };

  return <dialog ref={dialog} className="ssh-dialog renewal-dialog" aria-modal="true" aria-labelledby={titleId}
    onCancel={event => { event.preventDefault(); event.stopPropagation(); close(); }}>
    <div className="cert-section">
      <h2 id={titleId}>{t("renewal.discard.title", { name: entry.domain })}</h2>
      {serverMode && <ServerDiscardInfo serverName={entry.renewal?.serverName ?? ""} period={entry.renewal?.period ?? null} remote={remote} onCopy={onCopy} />}
      {!result && <p>{t("renewal.discard.local", { folder: entry.folderName })}</p>}
      <p role="status" className="cert-muted">{busy ? t("renewal.discard.busy") : result ? t("renewal.discard.done") : ""}</p>
      {result && <p className="cert-muted">{t("renewal.discard.archived", { path: result.archivedTo })}</p>}
      {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
      <div className="dialog-actions">
        <button ref={closeButton} type="button" data-autofocus="" disabled={busy} onClick={close}>{result ? t("common.close") : t("common.cancel")}</button>
        {!result && <button type="button" className="cert-primary" disabled={busy} aria-busy={busy} onClick={() => void confirm()}>{t("renewal.discard.run")}</button>}
      </div>
    </div>
  </dialog>;
}
