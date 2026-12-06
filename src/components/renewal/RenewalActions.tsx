import { useEffect, useId, useRef } from "react";
import { useT } from "../../i18n";
import type { StoreEntry } from "../../lib/certs";
import { inWarnPeriod, preparedPaths, renewalStatus, type RenewalRemotePaths } from "../../lib/renewal";
import type { CertificateSummary, ServerConnection } from "../../lib/servers";
import "./Renewal.css";

export type RenewalAction =
  | { kind: "prepare"; server: ServerConnection; cert: CertificateSummary; name: string }
  | { kind: "import"; entry: StoreEntry }
  | { kind: "discard"; entry: StoreEntry; remote: RenewalRemotePaths | null };

/**
 * Renewal actions of one certificate in the server section.
 * Prepared: status with import and discard. In its warn period or expired: prominent prepare button (accent outline).
 * Otherwise the prepare button sits in the overflow menu, as it does while a renewal is prepared.
 */
export function RenewalRowActions({ cert, connection, name, entries, folderReady, onAction, focus, onFocused }: {
  cert: CertificateSummary;
  connection: ServerConnection;
  /** Vhost name, part of the accessible button names. */
  name: string;
  entries: readonly StoreEntry[];
  /** False without a main folder: the request folder has nowhere to go. */
  folderReady: boolean;
  onAction(action: RenewalAction): void;
  /** Move the focus here once (after a prepare dialog closed: its opener is gone or replaced by the status). */
  focus?: boolean;
  onFocused?(): void;
}) {
  const t = useT();
  const hintId = useId();
  const box = useRef<HTMLDivElement>(null);
  const status = renewalStatus(cert, connection, entries);
  const prominent = !status && inWarnPeriod(cert, connection.warnDays);
  const entry = status?.entry ?? null;
  const label = (key: "renewal.prepare" | "renewal.import.open" | "renewal.discard.open" | "renewal.menu") => t("renewal.actionFor", { action: t(key), name });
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
      <p className="renewal-status" tabIndex={-1}>{t("renewal.status.prepared", { period: status.periods.join(", ") || "–" })}</p>
      <button type="button" disabled={!entry} aria-label={label("renewal.import.open")} aria-describedby={entry ? undefined : hintId}
        onClick={() => entry && onAction({ kind: "import", entry })}>{t("renewal.import.open")}</button>
      <button type="button" disabled={!entry} aria-label={label("renewal.discard.open")} aria-describedby={entry ? undefined : hintId}
        onClick={() => entry && onAction({ kind: "discard", entry, remote: preparedPaths(cert, entry) })}>{t("renewal.discard.open")}</button>
    </>}
    {prominent && prepareButton("renewal-prominent")}
    {(status || !prominent) && <details className="renewal-menu">
      <summary aria-label={label("renewal.menu")}>{t("renewal.menu")}</summary>
      <div className="renewal-menu-list">{prepareButton()}</div>
    </details>}
    {((status && !entry) || !folderReady) && <p id={hintId} className="cert-muted cert-hint">{t(folderReady ? "renewal.status.noLocal" : "renewal.noFolder")}</p>}
  </div>;
}
