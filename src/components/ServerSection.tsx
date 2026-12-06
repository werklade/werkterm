import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import { currentLocale, tp, useT } from "../i18n";
import { filterEntries, formatDate, formatDateTime } from "../lib/certs";
import type { NpmPromptChannel } from "../lib/npm";
import type { StoreEntry } from "../lib/certs";
import { livePaths, recordsWithoutRow, renewalRecords } from "../lib/renewal";
import type { InstallMaterialLoader } from "../lib/renewalInstall";
import type { CertOrgProfile } from "../lib/settings";
import {
  SERVER_SORT_MODES, defaultServerSort, expiryStateText, filterServerVhosts, hiddenNonTlsCount, serverDisconnect, serverErrorText,
  serverScan, sortServerVhosts, sudoStatusText, uncoveredNames, vhostAliases, vhostChainProblem, vhostExpiry, vhostHasProblem, vhostKeyProblem, vhostName,
  vhostWarningCodes,
  type ChainStatus, type KeyStatus, type ScannedVhost, type SchemeDomainEntry, type SchemeMonth, type SchemePeriodEntry,
  type ServerConnection, type ServerScan, type ServerSortMode,
} from "../lib/servers";
import { Badge } from "./CertificateCard";
import { RenewalRowActions, type RenewalAction } from "./renewal/RenewalActions";
import { RenewalHost } from "./renewal/RenewalHost";

/** Renewal wiring of the section; without it the section only lists. */
export interface ServerRenewalView {
  folderReady: boolean;
  entries: readonly StoreEntry[];
  onAction(action: RenewalAction): void;
  /** Full store card of a record (the overview's own card); without it the "more renewals" group is not shown. */
  renderRecord?(entry: StoreEntry, options?: { rowActions: boolean }): ReactNode;
  /** Current time in Unix seconds, as the list filters expect it. */
  now?: number;
  /** The imported certificate can be read, so "Auf Server installieren" is offered. */
  installAvailable?: boolean;
  /** Certificate path whose actions get the focus once (after a prepare dialog closed). */
  focusPath?: string | null;
  onFocused?(): void;
}

type ServerLoadState =
  | { kind: "idle" | "loading" }
  | { kind: "error"; error: unknown }
  | { kind: "data"; scan: ServerScan };

function ScanWarnings({ warnings }: { warnings: string[] }) {
  const t = useT();
  if (!warnings.length) return null;
  return <div className="cert-notice cert-notice-warn">
    <strong>{t("server.warnings")}</strong>
    <ul>{[...new Set(warnings)].map(code => <li key={code}>{serverErrorText(code)}</li>)}</ul>
  </div>;
}

const fieldClass = (problem: boolean) => problem ? "cert-field cert-field-bad" : "cert-field";

function VhostCard({ vhost, vhostIndex, connection, scanWarnings, live, renewal, cardOwner }: {
  vhost: ScannedVhost; vhostIndex: number; connection: ServerConnection; scanWarnings: readonly string[];
  /** Record path -> "vhostIndex:certIndex" of the row that carries the record's card. */
  cardOwner?: ReadonlyMap<string, string>;
  /** Paths any vhost of the scan uses: the discard dialogs offer no command for them. */
  live: ReadonlySet<string> | null; renewal?: ServerRenewalView;
}) {
  const t = useT();
  const expiry = vhostExpiry(vhost);
  const uncovered = uncoveredNames(vhost);
  const aliases = vhostAliases(vhost);
  const chainText = (chain: ChainStatus) => chain.status === "present"
    ? tp("server.chain.present", chain.count) : chain.status === "viaCaFile"
      ? t("server.chain.viaCaFile", { count: chain.count }) : t(`server.chain.${chain.status}`);
  const keyText = (key: KeyStatus) => key.status === "notReadable" && key.sudoNeeded
    ? t("server.key.sudoNeeded") : t(`server.key.${key.status}`);

  return <article className="cert-card">
    <header className="cert-card-head">
      <div className="cert-card-title">
        <h4>{vhostName(vhost)}</h4>
        {aliases.length > 0 && <span className="cert-muted">{aliases.join(", ")}</span>}
      </div>
      <div className="cert-row">
        {expiry && <Badge tone={expiry === "ok" ? "ok" : expiry === "warn" ? "warn" : "bad"}>{expiryStateText(expiry)}</Badge>}
        {vhostHasProblem(vhost) && <Badge tone="bad">{t("server.state.problem")}</Badge>}
      </div>
    </header>
    <div className="cert-section">
      <dl className="cert-fields npm-fields">
        <div className="cert-field"><dt>{t("tunnel.field.port")}</dt><dd>{vhost.port}</dd></div>
        <div className="cert-field"><dt>{t("server.configFile")}</dt><dd><code>{vhost.file}:{vhost.line}</code></dd></div>
        <div className={fieldClass(vhostChainProblem(vhost))}><dt>{t("server.chain")}</dt><dd>
          {chainText(vhost.chain)}
          {vhost.chain.status === "viaCaFile" && <div><small className="cert-muted">{t("server.chain.viaCaFile.hint")}</small></div>}
        </dd></div>
        <div className={fieldClass(vhostKeyProblem(vhost))}><dt>{t("server.key")}</dt><dd>
          {vhost.keys.length > 1 ? <ul className="cert-sans">{vhost.keys.map((key, index) => <li key={index}>{keyText(key)}</li>)}</ul> : keyText(vhost.key)}
        </dd></div>
        <div className={fieldClass(!vhost.sanCoversName)}><dt>{t("server.nameCoverage")}</dt><dd>{vhost.sanCoversName ? t("server.names.covered")
          : uncovered.length > 0 ? t("server.names.notCovered", { names: uncovered.join(", ") }) : t("server.names.uncovered")}</dd></div>
      </dl>
      {vhost.certificates.map((cert, index) => {
        const { daysLeft } = cert;
        // The record this row works with; its full store card (view, export, move, archive) hangs here.
        const rowRecord = renewal ? renewalRecords(cert, connection, renewal.entries)[0] : undefined;
        const remaining = daysLeft < 0 ? tp("cert.overview.daysAgo", -daysLeft)
          : daysLeft === 0 ? t("cert.overview.expiresToday") : tp("cert.overview.daysLeft", daysLeft);
        return <dl key={index} className="cert-fields npm-fields">
          <div className="cert-field"><dt>{t("server.subjectCn")}</dt><dd>{cert.subjectCn || "–"}</dd></div>
          <div className="cert-field"><dt>{t("cert.field.issuer")}</dt><dd>{cert.issuer || "–"}</dd></div>
          <div className="cert-field"><dt>{t("cert.overview.validUntil")}</dt>
            <dd>{t("npm.expiry", { date: formatDate(cert.notAfter), remaining })}</dd></div>
          {renewal && <div className="cert-field cert-field-wide"><dt>{t("renewal.heading")}</dt><dd>
            <RenewalRowActions cert={cert} connection={connection} name={vhostName(vhost)} entries={renewal.entries}
              folderReady={renewal.folderReady} live={live} installAvailable={renewal.installAvailable} onAction={renewal.onAction}
              focus={!!renewal.focusPath && renewal.focusPath === cert.path} onFocused={renewal.onFocused} />
            {rowRecord && renewal.renderRecord && cardOwner?.get(rowRecord.path) === `${vhostIndex}:${index}` && <details>
              <summary className="cert-muted">{t("server.renewals.card")}</summary>
              {renewal.renderRecord(rowRecord, { rowActions: false })}
            </details>}
          </dd></div>}
        </dl>;
      })}
      {vhost.certificateError && <p className="cert-notice cert-notice-bad">{serverErrorText(vhost.certificateError)}</p>}
      {vhost.tls.conditional && <small className="cert-muted">{t("server.conditional")}</small>}
      {vhost.tls.unresolved && <small className="cert-muted">{t("server.unresolved")}</small>}
      <ScanWarnings warnings={vhostWarningCodes(vhost, scanWarnings)} />
    </div>
  </article>;
}

const schemeMonth = ([year, month]: SchemeMonth) => `${year}-${String(month).padStart(2, "0")}`;
const periodMonth = ([year, month]: SchemeMonth) => `${String(month).padStart(2, "0")}/${year}`;

function StorePeriod({ period }: { period: SchemePeriodEntry }) {
  const t = useT();
  return <li className="cert-row">
    <span>{periodMonth(period.from)} – {periodMonth(period.to)}</span>
    {period.used && <small className="cert-muted">{t("server.store.inUse")}</small>}
    {period.key === "missing" && <Badge tone="warn">{t("server.store.keyMissing")}</Badge>}
    {period.csr === "missing" && <Badge tone="warn">{t("server.store.csrMissing")}</Badge>}
  </li>;
}

function StoreDomain({ domain, readLimitReached }: { domain: SchemeDomainEntry; readLimitReached: boolean }) {
  const t = useT();
  const used = domain.periods.filter(period => period.used);
  const current = used.length ? used : domain.periods.slice(0, 1);
  const older = used.length ? domain.periods.filter(period => !period.used) : domain.periods.slice(1);
  return <li className="cert-card npm-connection">
    <strong>{domain.name}</strong>
    {!domain.listed && !readLimitReached && <small className="cert-muted">{t("server.store.unreadable")}</small>}
    {current.length > 0 && <ul className="cert-store-list">{current.map(period => <StorePeriod key={period.name} period={period} />)}</ul>}
    {domain.listed && !domain.used && <small className="cert-muted">{t("server.store.unused")}</small>}
    {older.length > 0 && <details>
      <summary className="cert-muted">{tp("server.store.older", older.length)}</summary>
      <ul className="cert-store-list">{older.map(period => <StorePeriod key={period.name} period={period} />)}</ul>
    </details>}
    {domain.other.length > 0 && <small className="cert-muted">{t("server.store.miscellaneous", { names: domain.other.join(", ") })}</small>}
  </li>;
}

function NestedStore({ domains, query, onlyProblems, readLimitReached }: {
  domains: SchemeDomainEntry[]; query: string; onlyProblems: boolean; readLimitReached: boolean;
}) {
  const t = useT();
  const search = query.trim().toLowerCase();
  const visible = domains.filter(domain => domain.name.toLowerCase().includes(search)
    && (!onlyProblems || domain.periods.some(period => period.used && (period.key === "missing" || period.csr === "missing"))));
  visible.sort((a, b) => Number(b.used) - Number(a.used) || a.name.localeCompare(b.name));
  return <section className="cert-section">
    <h4>{t("server.store.heading")}</h4>
    <p className="cert-hint cert-muted">{t("server.store.summary", {
      domains: tp("server.store.domainCount", domains.length),
      used: domains.filter(domain => domain.used).length.toLocaleString(currentLocale()),
      periods: tp("server.store.periodCount", domains.reduce((count, domain) => count + domain.periods.length, 0)),
    })}</p>
    <ul className="cert-store-list">{visible.map(domain => <StoreDomain key={domain.name} domain={domain} readLimitReached={readLimitReached} />)}</ul>
  </section>;
}

export function ServerSectionView({ connection, state, query, onlyProblems, paused, renewal, onRefresh, onEdit }: {
  connection: ServerConnection;
  state: ServerLoadState;
  query: string;
  onlyProblems: boolean;
  paused?: boolean;
  renewal?: ServerRenewalView;
  onRefresh(): void;
  onEdit(): void;
}) {
  const t = useT();
  const [open, setOpen] = useState(true);
  const contentId = useId();
  const scan = state.kind === "data" ? state.scan : null;
  // All vhosts, not only the visible ones: a filtered-out vhost still uses its files.
  const live = useMemo(() => scan ? livePaths(scan) : null, [scan]);
  const [sort, setSort] = useState<ServerSortMode>(defaultServerSort);
  const visible = useMemo(() => scan ? sortServerVhosts(filterServerVhosts(scan, query, onlyProblems), sort) : null,
    [scan, query, onlyProblems, sort]);
  const hidden = scan ? hiddenNonTlsCount(scan) : 0;
  const entries = renewal?.entries;
  const hasCards = !!renewal?.renderRecord;
  const [fallbackNow] = useState(() => Math.floor(Date.now() / 1000));
  const nowSeconds = renewal?.now ?? fallbackNow;
  // The record each visible certificate row works with; its full card hangs on the first row that shows it only.
  const cardOwner = useMemo(() => {
    const owner = new Map<string, string>();
    if (!entries) return owner;
    (visible ?? []).forEach((vhost, vhostIndex) => vhost.certificates.forEach((cert, certIndex) => {
      const record = renewalRecords(cert, connection, entries)[0];
      if (record && !owner.has(record.path)) owner.set(record.path, `${vhostIndex}:${certIndex}`);
    }));
    return owner;
  }, [visible, connection, entries]);
  // Records no visible row shows (installed, unmatched, or all while there are no rows), narrowed by the list filters.
  const moreRecords = useMemo(() => hasCards && entries
    ? filterEntries(recordsWithoutRow((visible ?? []).flatMap(vhost => vhost.certificates), connection, entries),
      { query, onlyProblems }, nowSeconds)
    : [], [visible, query, onlyProblems, entries, connection, hasCards, nowSeconds]);
  const recordCount = useMemo(() => hasCards && entries
    ? entries.filter(entry => entry.renewal?.mode === "server" && entry.renewal.serverId === connection.id).length : 0,
  [entries, connection.id, hasCards]);
  const status = scan ? t("server.scannedAt", { time: formatDateTime(scan.scannedAt) })
    : state.kind === "loading" ? t("app.loading") : state.kind === "error" ? t("server.load.error") : t("server.load.idle");
  return <section className="cert-group npm-section">
    <div className="cert-row npm-section-head">
      <h3 className="cert-group-title">
        <button type="button" className="cert-group-toggle" aria-expanded={open} aria-controls={contentId} onClick={() => setOpen(value => !value)}>
          <span>{t("server.section", { name: connection.name })}</span>
          {visible && <span className="cert-muted npm-count">{tp("server.count", visible.length)}</span>}
          {recordCount > 0 && <span className="cert-muted npm-count">{tp("server.renewals.count", recordCount)}</span>}
        </button>
      </h3>
      <button type="button" className="cert-small-button" disabled={paused || state.kind === "loading"}
        aria-label={t("server.refresh", { name: connection.name })} onClick={onRefresh}>{t("app.refresh")}</button>
    </div>
    <div className="cert-row">
      <p className="cert-muted cert-hint" role="status">{status}{scan && ` · ${t(scan.apacheFound ? "server.apache.found" : "server.apache.missing")} · ${sudoStatusText(scan.sudoStatus)}`}</p>
      {(scan?.sudoStatus === "passwordMissing" || scan?.sudoStatus === "wrongPassword") &&
        <button type="button" disabled={paused} onClick={onEdit}>{t("server.password.edit")}</button>}
    </div>
    <div id={contentId} hidden={!open}>
      <div className="cert-section">
        {visible && visible.length > 1 && <label className="cert-input">{t("server.sort")}
          <select value={sort} onChange={event => setSort(event.target.value as ServerSortMode)}>
            {SERVER_SORT_MODES.map(mode => <option key={mode} value={mode}>{t(`server.sort.${mode}`)}</option>)}
          </select>
        </label>}
        {state.kind === "error" && <p className="cert-notice cert-notice-bad" role="alert">{serverErrorText(state.error)}</p>}
        {scan?.status === "ok" && visible?.length === 0 && <p className="cert-muted">{t("server.vhosts.empty")}</p>}
        {visible && visible.length > 0 && <div className="cert-cards">{visible.map((vhost, index) =>
          <VhostCard key={index} vhost={vhost} vhostIndex={index} cardOwner={cardOwner} connection={connection} scanWarnings={scan?.warnings ?? []} live={live} renewal={renewal} />)}</div>}
        {hidden > 0 && <p className="cert-muted">{tp("server.nonTls", hidden)}</p>}
        {scan && connection.layout === "nested" && <NestedStore domains={scan.domains} query={query} onlyProblems={onlyProblems}
          readLimitReached={scan.warnings.includes("SERVER_CERTS_READ_LIMIT")} />}
        {scan && connection.layout !== "nested" && connection.schemeFolder && <section className="cert-section">
          <h4>{t("server.folders", { path: connection.schemeFolder })}</h4>
          {scan.folders.length === 0 && <p className="cert-muted">{t("server.folders.empty")}</p>}
          <ul className="cert-store-list">{scan.folders.map(folder => <li key={folder.name} className="cert-card npm-connection">
            <strong>{folder.name}</strong>
            <span>{folder.kind === "scheme" ? `${folder.fqdn} · ${schemeMonth(folder.from)}–${schemeMonth(folder.to)}` : t("server.folders.unclassified")}</span>
            {folder.linkTarget && <span className="cert-muted">{t("server.folders.linkTarget", { name: folder.linkTarget })}</span>}
            <span className="cert-muted">{t(folder.used ? "server.folders.used" : "server.folders.unused")}</span>
          </li>)}</ul>
        </section>}
        {scan && <ScanWarnings warnings={scan.warnings} />}
        {!!scan?.skipped && <p className="cert-notice cert-notice-info">{tp("server.skipped", scan.skipped)}</p>}
        {renewal?.renderRecord && moreRecords.length > 0 && <details className="cert-section">
          <summary className="cert-muted">{t("server.renewals.more", { count: moreRecords.length })}</summary>
          <p className="cert-muted cert-hint">{t("server.renewals.more.hint")}</p>
          <ul className="cert-store-list">{moreRecords.map(entry => <li key={entry.path}>{renewal.renderRecord!(entry)}</li>)}</ul>
        </details>}
      </div>
    </div>
  </section>;
}

export function ServerSection({ connection, scanKey, active, paused, promptChannel, query, onlyProblems, onSnapshot, onEdit, store }: {
  connection: ServerConnection;
  scanKey: string;
  active: boolean;
  paused: boolean;
  promptChannel: NpmPromptChannel;
  query: string;
  onlyProblems: boolean;
  onSnapshot(scan: ServerScan | null): void;
  onEdit(): void;
  /** Local store for the renewal actions; without it the section offers none. */
  store?: {
    folder: string;
    entries: readonly StoreEntry[];
    /** Renders a record as the overview's store card (archive, export, view, move, import, discard). */
    renderEntry?(entry: StoreEntry, options?: { rowActions: boolean }): ReactNode;
    /** Current time in Unix seconds. */
    now?: number;
    profiles: readonly CertOrgProfile[];
    onCopy(value: string): Promise<boolean>;
    /** Reads the imported certificate and chain of a record; without it the install action stays hidden. */
    loadInstallMaterial?: InstallMaterialLoader;
    /** Local request folders changed (created, imported into, archived). */
    onLocalChange(): void;
  };
}) {
  const [result, setResult] = useState<{ key: string; state: ServerLoadState } | null>(null);
  const [action, setAction] = useState<RenewalAction | null>(null);
  const [focusPath, setFocusPath] = useState<string | null>(null);
  // Certificate of a successful preparation; its actions get the focus when the dialog closes.
  const prepared = useRef<string | null>(null);
  const mounted = useRef(false);
  const requested = useRef<string | null>(null);
  const pending = useRef<symbol | null>(null);
  const disconnecting = useRef<Promise<void> | null>(null);
  const previousKey = useRef(scanKey);
  const currentKey = useRef(scanKey);
  currentKey.current = scanKey;
  const load = async () => {
    if (pending.current) return;
    const attempt = Symbol();
    pending.current = attempt;
    setResult({ key: scanKey, state: { kind: "loading" } });
    onSnapshot(null);
    const isCurrent = () => mounted.current && currentKey.current === scanKey && pending.current === attempt;
    try {
      if (disconnecting.current) await disconnecting.current;
      if (!isCurrent()) return;
      const scan = await serverScan(connection, promptChannel());
      if (isCurrent()) {
        setResult({ key: scanKey, state: { kind: "data", scan } });
        onSnapshot(scan);
      }
    } catch (error) {
      if (isCurrent()) setResult({ key: scanKey, state: { kind: "error", error } });
    } finally { if (pending.current === attempt) pending.current = null; }
  };
  const loadCurrent = useRef(load);
  loadCurrent.current = load;
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      queueMicrotask(() => { if (!mounted.current) void serverDisconnect(connection.id).catch(() => undefined); });
    };
  }, [connection.id]);
  useEffect(() => {
    if (previousKey.current === scanKey) return;
    previousKey.current = scanKey;
    // Reuse the same disconnect for edits made while a replacement is waiting.
    if (pending.current && !disconnecting.current) {
      disconnecting.current = serverDisconnect(connection.id).catch(() => undefined).finally(() => {
        disconnecting.current = null;
      });
    }
    pending.current = null;
    requested.current = null;
    setResult(null);
    onSnapshot(null);
  }, [scanKey]);
  useEffect(() => {
    if (!active) requested.current = null;
    if (!active || paused || requested.current === scanKey) return;
    let cancelled = false;
    queueMicrotask(() => {
      if (cancelled) return;
      requested.current = scanKey;
      void loadCurrent.current();
    });
    return () => { cancelled = true; };
  }, [active, paused, scanKey]);

  // A new main folder makes an open renewal dialog meaningless (its record folder lives in the old one).
  const storeFolder = store?.folder;
  useEffect(() => {
    setAction(null); setFocusPath(null);
    prepared.current = null;
  }, [storeFolder]);

  const openAction = (next: RenewalAction) => { setFocusPath(null); prepared.current = null; setAction(next); };
  const closeAction = () => { setFocusPath(prepared.current); prepared.current = null; setAction(null); };
  const renewal: ServerRenewalView | undefined = store && {
    folderReady: !!store.folder, entries: store.entries, renderRecord: store.renderEntry, now: store.now, onAction: openAction, focusPath, onFocused: () => setFocusPath(null),
    installAvailable: !!store.loadInstallMaterial,
  };
  const view = <ServerSectionView connection={connection} state={result?.key === scanKey ? result.state : { kind: "idle" }}
    query={query} onlyProblems={onlyProblems} paused={paused} renewal={renewal} onRefresh={() => void load()} onEdit={onEdit} />;
  if (!store) return view;
  return <>
    {view}
    {<RenewalHost action={action} onClose={closeAction} context={{
      folder: store.folder, profiles: store.profiles, promptChannel, onCopy: store.onCopy, loadInstallMaterial: store.loadInstallMaterial,
      onChanged: scope => {
        // After a server preparation the rescan replaces the opener, so the focus needs a new home on close.
        if (scope === "server" && (action?.kind === "prepare" || action?.kind === "install")) prepared.current = action.cert.path;
        store.onLocalChange();
        // Only a server preparation changed the server; import and discard stay local.
        if (scope === "server") void loadCurrent.current();
      },
    }} />}
  </>;
}
