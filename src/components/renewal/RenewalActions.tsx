import { useEffect, useId, useRef } from "react";
import { useT } from "../../i18n";
import type { StoreEntry } from "../../lib/certs";
import { canDiscardRenewal, inWarnPeriod, preparedPaths, renewalStatus, type RenewalRemotePaths } from "../../lib/renewal";
import { installSource, type InstallSource } from "../../lib/renewalInstall";
import type { CertificateSummary, PreparedPeriod, ServerConnection } from "../../lib/servers";
import "./Renewal.css";

export type RenewalAction =
  | { kind: "prepare"; server: ServerConnection; cert: CertificateSummary; name: string }
  | { kind: "import"; entry: StoreEntry }
  /** Install the imported certificate of a prepared server renewal on the server. */
  | { kind: "install"; server: ServerConnection; cert: CertificateSummary; name: string; source: InstallSource }
  /** Without an entry (local folder gone) only `serverOnly` is set: all periods the scan found, one dialog with the commands for all. */
  /** `live`: paths Apache uses according to the latest scan of the server; null when the server was not checked. */
  | { kind: "discard"; entry: StoreEntry | null; remote: RenewalRemotePaths | null; live: ReadonlySet<string> | null; serverOnly?: ServerOnlyDiscard };

export interface ServerOnlyDiscard { serverName: string; name: string; periods: readonly PreparedPeriod[] }

/**
 * Renewal actions of one certificate in the server section.
 * Prepared: status with import and discard. In its warn period or expired: prominent prepare button (accent outline).
 * Otherwise the prepare button sits in the overflow menu, as it does while a renewal is prepared.
 */
export function RenewalRowActions({ cert, connection, name, entries, folderReady, live = null, installAvailable = false, onAction, focus, onFocused }: {
  cert: CertificateSummary;
  connection: ServerConnection;
  /** Vhost name, part of the accessible button names. */
  name: string;
  entries: readonly StoreEntry[];
  /** False without a main folder: the request folder has nowhere to go. */
  folderReady: boolean;
  /** Paths Apache uses according to the scan this row comes from. */
  live?: ReadonlySet<string> | null;
  /** The host can read the imported certificate (see RenewalContext.loadInstallMaterial); without it no install action is offered. */
  installAvailable?: boolean;
  onAction(action: RenewalAction): void;
  /** Move the focus here once (after a prepare dialog closed: its opener is gone or replaced by the status). */
  focus?: boolean;
  onFocused?(): void;
}) {
  const t = useT();
  const hintId = useId();
  const box = useRef<HTMLDivElement>(null);
  const status = renewalStatus(cert, connection, entries);
  // The record shown in `status` is the one install works on (same assignment); a record with an imported certificate can be installed.
  const install = installAvailable ? installSource(cert, connection, entries) : null;
  const prominent = !status && !install && inWarnPeriod(cert, connection.warnDays);
  const entry = status?.entry ?? null;
  // Prepared on the server without a local record: only the server cleanup commands remain.
  const serverOnly = !entry && cert.preparedPeriods.length > 0;
  const label = (key: "renewal.prepare" | "renewal.import.open" | "renewal.discard.open" | "renewal.menu" | "renewal.install.open") => t("renewal.actionFor", { action: t(key), name });
  useEffect(() => {
    if (!focus) return;
    const element = box.current;
    const target = element?.querySelector<HTMLElement>(".renewal-status")
      ?? element?.querySelector<HTMLElement>("button:not(:disabled), summary");
    target?.focus();
    onFocused?.();
  }, [focus]);
  const prepare = () => onAction({ kind: "prepare", server: connection, cert, name });
  const prepareButton = (className?: string) => <button type="button" className={className} disabled={!folderReady}
    aria-label={label("renewal.prepare")} aria-describedby={folderReady ? undefined : hintId} onClick={prepare}>{t("renewal.prepare")}</button>;
  return <div ref={box} className="renewal-actions">
    {status && <>
      <p className="renewal-status" tabIndex={-1}>{entry?.certificate
        ? t("renewal.status.imported", { period: entry.renewal?.period ?? (status.periods.join(", ") || "–") })
        : t("renewal.status.prepared", { period: status.periods.join(", ") || "–" })}</p>
      <button type="button" disabled={!entry} aria-label={label("renewal.import.open")} aria-describedby={entry ? undefined : hintId}
        onClick={() => entry && onAction({ kind: "import", entry })}>{t("renewal.import.open")}</button>
      <button type="button" disabled={entry ? !canDiscardRenewal(entry) : !serverOnly} aria-label={label("renewal.discard.open")} aria-describedby={entry ? undefined : hintId}
        onClick={() => {
          if (entry) { if (canDiscardRenewal(entry)) onAction({ kind: "discard", entry, remote: preparedPaths(cert, entry), live }); }
          else if (serverOnly) onAction({ kind: "discard", entry: null, remote: null, live, serverOnly: { serverName: connection.name, name, periods: cert.preparedPeriods } });
        }}>{t("renewal.discard.open")}</button>
    </>}
    {install && <button type="button" className="renewal-prominent" aria-label={label("renewal.install.open")}
      onClick={() => onAction({ kind: "install", server: connection, cert, name, source: install })}>{t("renewal.install.open")}</button>}
    {prominent && prepareButton("renewal-prominent")}
    {(status || !prominent) && <details className="renewal-menu">
      <summary aria-label={label("renewal.menu")}>{t("renewal.menu")}</summary>
      <div className="renewal-menu-list">{prepareButton()}</div>
    </details>}
    {((status && !entry) || !folderReady) && <p id={hintId} className="cert-muted cert-hint">{t(folderReady ? "renewal.status.noLocal" : "renewal.noFolder")}</p>}
  </div>;
}
