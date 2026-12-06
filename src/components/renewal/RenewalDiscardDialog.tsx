import { useEffect, useId, useRef, useState } from "react";
import { useT } from "../../i18n";
import { archiveErrorText, type StoreEntry } from "../../lib/certs";
import { canDiscardRenewal, discardPlan, remotePeriodFolders, runDiscard, type DiscardResult, type RenewalRemotePaths } from "../../lib/renewal";
import { useModal } from "../useModal";
import type { ServerOnlyDiscard } from "./RenewalActions";
import "./Renewal.css";

/** Server paths and ready-to-copy shell commands; Werkterm itself removes nothing on the server. */
export function ServerDiscardInfo({ serverName, period, remote, live, onCopy, primary }: {
  serverName: string;
  period: string | null;
  /** Paths from the renewal record; null when the frontend cannot read them. */
  remote: RenewalRemotePaths | readonly RenewalRemotePaths[] | null;
  /** Paths Apache uses according to the latest scan; null when the server was not checked. */
  live: ReadonlySet<string> | null;
  onCopy(value: string): Promise<boolean>;
  /** Server-only variant: the copy button is the primary action. */
  primary?: boolean;
}) {
  const t = useT();
  const [copied, setCopied] = useState(false);
  const list = remote ? (Array.isArray(remote) ? remote as readonly RenewalRemotePaths[] : [remote as RenewalRemotePaths]) : [];
  const mounted = useRef(true);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; clearTimeout(copyTimer.current); };
  }, []);
  const { files, folders, live: inUse, commands } = discardPlan(list, live);
  // Without a current scan the paths are still shown (no commands): the user checks them by hand.
  const knownPaths = [...new Set([...list.flatMap(item => [item.keyPath, item.csrPath].filter((path): path is string => !!path)), ...list.flatMap(remotePeriodFolders)])];
  const copy = async () => {
    const ok = await onCopy(commands);
    if (!mounted.current || !ok) return;
    clearTimeout(copyTimer.current);
    setCopied(true);
    copyTimer.current = setTimeout(() => { if (mounted.current) setCopied(false); }, 3000);
  };
  return <div className="cert-section">
    <p>{t("renewal.discard.server", { server: serverName, period: period ?? "–" })}</p>
    {list.length > 0 && !live && <p className="cert-notice cert-notice-warn">{t("renewal.discard.unchecked")}</p>}
    {inUse.map(path => <p key={path} className="cert-notice cert-notice-warn">{t("renewal.discard.live", { path })}</p>)}
    {!live && knownPaths.length > 0 && <ul className="renewal-paths">{knownPaths.map(path => <li key={path}><code className="cert-mono">{path}</code></li>)}</ul>}
    {commands ? <>
      <ul className="renewal-paths">{[...files, ...folders].map(path => <li key={path}><code className="cert-mono">{path}</code></li>)}</ul>
      <p className="cert-muted">{t("renewal.discard.commands")}</p>
      <pre className="cert-mono" tabIndex={0} aria-label={t("renewal.discard.commands")}>{commands}</pre>
      {folders.length > 0 && <p className="cert-muted">{t("renewal.discard.rmdirNote")}</p>}
      <div><button type="button" className={primary ? "cert-primary" : undefined} onClick={() => void copy()}>{copied ? t("cert.req.copied") : t("renewal.discard.copyCommands")}</button></div>
    </> : !inUse.length && !knownPaths.length && <p className="cert-muted">{t("renewal.discard.noPaths")}</p>}
    <p className="cert-notice cert-notice-warn">{t("renewal.discard.note")}</p>
  </div>;
}

/** Local record folder is gone: only the server cleanup commands for the periods the scan found. Nothing local to archive. */
export function ServerOnlyDiscardDialog({ info, live, onCopy, onClose }: {
  info: ServerOnlyDiscard; live: ReadonlySet<string> | null; onCopy(value: string): Promise<boolean>; onClose(): void;
}) {
  const t = useT();
  const dialog = useModal();
  const titleId = useId();
  const remotes = info.periods.map(item => ({ keyPath: item.keyPath, csrPath: item.csrPath }));
  return <dialog ref={dialog} className="ssh-dialog renewal-dialog" aria-modal="true" aria-labelledby={titleId}
    onCancel={event => { event.preventDefault(); event.stopPropagation(); onClose(); }}>
    <div className="cert-section">
      <h2 id={titleId}>{t("renewal.discard.title", { name: info.name })}</h2>
      <ServerDiscardInfo serverName={info.serverName} period={info.periods.map(item => item.period).join(", ")} remote={remotes} live={live} onCopy={onCopy} primary />
      <div className="dialog-actions">
        <button type="button" data-autofocus="" onClick={onClose}>{t("common.close")}</button>
      </div>
    </div>
  </dialog>;
}

/** Discards a prepared renewal: confirmation, then the local record folder goes to the archive. The server is never touched. */
export function RenewalDiscardDialog({ entry, remote, live, baseDir, onCopy, onChanged, onClose }: {
  entry: StoreEntry;
  remote: RenewalRemotePaths | null;
  /** Paths Apache uses according to the latest scan of the record's server; null when it was not checked. */
  live: ReadonlySet<string> | null;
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
    // Second guard: a record with an imported or installed certificate is never archived here (its server key may be in use).
    if (busy || inFlight.current || !canDiscardRenewal(entry)) return;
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
      {serverMode && <ServerDiscardInfo serverName={entry.renewal?.serverName ?? ""} period={entry.renewal?.period ?? null} remote={remote} live={live} onCopy={onCopy} />}
      {!result && <p>{t("renewal.discard.local", { folder: entry.folderName })}</p>}
      <p role="status" className="cert-muted">{busy ? t("renewal.discard.busy") : result ? t("renewal.discard.done") : ""}</p>
      {result && <p className="cert-muted">{t("renewal.discard.archived", { path: result.archivedTo })}</p>}
      {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
      <div className="dialog-actions">
        <button ref={closeButton} type="button" data-autofocus="" disabled={busy} onClick={close}>{result ? t("common.close") : t("common.cancel")}</button>
        {!result && <button type="button" className="cert-primary" disabled={busy || !canDiscardRenewal(entry)} aria-busy={busy} onClick={() => void confirm()}>{t("renewal.discard.run")}</button>}
      </div>
    </div>
  </dialog>;
}
