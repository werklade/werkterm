import { useToolDraft } from "../lib/toolDraft";
import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { save } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { errorText } from "../lib/backendError";
import {
  archiveErrorText, archiveStoreFolder, deleteArchivedStoreFolder, listStoreArchive, restoreStoreFolder, storeRemoveInfo,
  buildOverview, createLatestGuard, entryAssignmentKey, entryState, entrySubjectOrg, entryViewSource, assignmentKey, profileAssignment, type ProfileAssignments, expiryListText, finishAttempt, exportErrorText, exportExtension, exportFileName, exportPassphraseProblem, EXPORT_FORMATS, exportWithOverwrite, formatDate, joinPath, pathSeparator,
  listStore, loadRenewalInstallMaterial, STORE_CHANGED_EVENT, summarize, summaryText, unwatchStore, watchStore, type CertSource, type EntryGroup, type ExportFormat, type StoreArchiveList, type StoreEntry, type StoreList, type StoreRemoveInfo,
} from "../lib/certs";
import { GROUP_MODES, SORT_KEYS, type CertOverviewView, type GroupMode, type SortKey } from "../lib/certProject";
import { tp, useT, type TextKey } from "../i18n";
import { Badge } from "./CertificateCard";
import { CertificateProfileField, type ProfileFieldProps } from "./CertificateProfileField";
import type { CertOrgProfile } from "../lib/settings";
import { NewProjectForm, MoveDialog } from "./CertificateProjects";
import { CertGuide, CertSetupPanel, chooseCertFolder } from "./CertificateSetup";
import { ServerConnections } from "./ServerConnections";
import { ServerSection } from "./ServerSection";
import type { RenewalAction } from "./renewal/RenewalActions";
import { RenewalHost } from "./renewal/RenewalHost";
import { canDiscardRenewal, recordPaths, snapshotLivePaths, splitServerRecords } from "../lib/renewal";
import { filterServerVhosts, serverExpiryLines, serverScanKey, type ServerConnection, type ServerScan } from "../lib/servers";
import { NpmConnections } from "./NpmConnections";
import { NpmSection } from "./NpmSection";
import { CertificateRemoveDialog, type CertificateUsage } from "./CertificateRemoveDialog";
import { canManageNpmCertificates, writeNpmCertificate, type NpmConnection, type NpmPromptChannel, type NpmSnapshot, type NpmWriteInput } from "../lib/npm";
import { NpmWriteDialog, type NpmDialogAction } from "./NpmWriteDialog";
import type { SavedSession } from "../lib/sessions";
import { PasswordField } from "./PasswordField";
import { useModal } from "./useModal";
import "./CertificateTool.css";

function CertOverwriteDialog({ onAnswer }: { onAnswer(answer: boolean): void }) {
  const t = useT();
  const dialog = useModal();
  return <dialog ref={dialog} className="ssh-dialog" aria-modal="true" aria-labelledby="cert-overwrite-title" onCancel={event => { event.preventDefault(); event.stopPropagation(); onAnswer(false); }}>
    <h2 id="cert-overwrite-title">{t("cert.overwrite.title")}</h2>
    <p>{t("cert.overwrite.text")}</p>
    <div className="dialog-actions"><button autoFocus data-autofocus onClick={() => onAnswer(false)}>{t("common.cancel")}</button><button onClick={() => onAnswer(true)}>{t("keygen.overwrite.confirm")}</button></div>
  </dialog>;
}

const formatKey = (format: ExportFormat) => `cert.export.format.${format}` as TextKey;
type ExportErrors = Partial<Record<"pfx" | "repeat" | "key" | "general", string>>;
const exportFocus = { pfx: "cert-export-pfx", repeat: "cert-export-pfx-repeat", key: "cert-export-key" } as const;

/** Inner dialog: choose a format, then a target file. Escape closes only this dialog. */
export function ExportDialog({ entry, onClose }: { entry: StoreEntry; onClose(): void }) {
  const t = useT();
  const dialog = useModal();
  const mounted = useRef(true);
  const inFlight = useRef(false);
  const focusId = useRef<string | null>(null);
  const overwriteAnswer = useRef<((answer: boolean) => void) | null>(null);
  const [format, setFormat] = useState<ExportFormat>("pem");
  const [pfxPassword, setPfxPassword] = useState("");
  const [pfxRepeat, setPfxRepeat] = useState("");
  const [keyPass, setKeyPass] = useState("");
  const [visible, setVisible] = useState({ pfx: false, repeat: false, key: false });
  const [errors, setErrors] = useState<ExportErrors>({});
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState("");
  const [overwriteOpen, setOverwriteOpen] = useState(false);
  const [needKey, setNeedKey] = useState(false);
  const showKey = format === "pfx" && (!!entry.key?.encrypted || needKey);

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; overwriteAnswer.current?.(false); overwriteAnswer.current = null; };
  }, []);
  useEffect(() => {
    const id = focusId.current;
    if (!id) return;
    focusId.current = null;
    document.getElementById(id)?.focus();
  }, [errors]);

  const ask = () => new Promise<boolean>(resolve => { overwriteAnswer.current = resolve; setOverwriteOpen(true); });
  const run = async () => {
    const certificate = entry.certificate;
    if (busy || inFlight.current || !certificate) return;
    const next: ExportErrors = {};
    if (format === "pfx") {
      if (!pfxPassword) next.pfx = t("cert.export.pfxRequired");
      else if (pfxPassword !== pfxRepeat) next.repeat = t("keygen.mismatch");
      if (showKey && !keyPass) next.key = t("cert.export.keyRequired");
    }
    const first = (["pfx", "repeat", "key"] as const).find(field => next[field]);
    if (first) { focusId.current = exportFocus[first]; setErrors(next); return; }
    inFlight.current = true;
    setBusy(true); setErrors({}); setDone("");
    try {
      // Passwords never outlive an attempt, successful or not.
      await finishAttempt(async () => {
        const target = await save({
          title: t("cert.export.saveTitle"), defaultPath: joinPath(entry.path, exportFileName(entry.domain, format)),
          filters: [{ name: t(formatKey(format)), extensions: [exportExtension(format)] }],
        });
        if (!target || !mounted.current) return;
        const result = await exportWithOverwrite({
          folder: entry.path, certFile: certificate.file, format, target,
          keyPassphrase: format === "pfx" && keyPass ? keyPass : null, pfxPassword: format === "pfx" ? pfxPassword : null,
        }, ask);
        if (result && mounted.current) setDone(result.path);
      }, () => { if (mounted.current) { setPfxPassword(""); setPfxRepeat(""); setKeyPass(""); } });
    } catch (reason: unknown) {
      if (!mounted.current) return;
      const problem = exportPassphraseProblem(reason);
      if (problem && format === "pfx") {
        // The key may be encrypted although the folder listing said otherwise: show the field now.
        setNeedKey(true); focusId.current = exportFocus.key;
        setErrors({ key: problem === "wrong" ? t("cert.export.passphraseWrong") : t("cert.export.keyRequired") });
      } else setErrors({ general: problem ? errorText(reason) : exportErrorText(reason) });
    } finally {
      inFlight.current = false;
      if (mounted.current) setBusy(false);
    }
  };
  const toggle = (field: keyof typeof visible) => setVisible(current => ({ ...current, [field]: !current[field] }));
  return <dialog ref={dialog} className="ssh-dialog cert-export-dialog" aria-modal="true" aria-labelledby="cert-export-title"
    onCancel={event => { event.preventDefault(); event.stopPropagation(); if (!busy) onClose(); }}>
    <form className="cert-section" noValidate onSubmit={event => { event.preventDefault(); void run(); }}>
      <h2 id="cert-export-title">{t("cert.export.title", { name: entry.domain })}</h2>
      <div className="cert-input">
        <label htmlFor="cert-export-format">{t("cert.export.format")}</label>
        <select id="cert-export-format" data-autofocus="" value={format} disabled={busy} onChange={event => { setFormat(event.target.value as ExportFormat); setErrors({}); setDone(""); }}>
          {EXPORT_FORMATS.map(item => <option key={item} value={item} disabled={item === "pfx" && !entry.key}>{t(formatKey(item))}</option>)}
        </select>
        {!entry.key && <p className="cert-muted cert-hint">{t("cert.export.noKey")}</p>}
      </div>
      {format === "pfx" && <>
        <p className="cert-muted cert-hint">{t("cert.export.pfxHint")}</p>
        <div className="cert-row">
          <label>{t("cert.export.pfxPassword")}<PasswordField id={exportFocus.pfx} disabled={busy} autoComplete="new-password" value={pfxPassword} visible={visible.pfx} aria-invalid={errors.pfx ? true : undefined} aria-describedby={errors.pfx ? "cert-export-pfx-error" : undefined}
            onToggle={() => toggle("pfx")} onChange={event => { setPfxPassword(event.target.value); setErrors(({ pfx: _a, repeat: _b, ...rest }) => rest); }} /></label>
          <label>{t("cert.export.pfxRepeat")}<PasswordField id={exportFocus.repeat} disabled={busy} autoComplete="new-password" value={pfxRepeat} visible={visible.repeat} aria-invalid={errors.repeat ? true : undefined} aria-describedby={errors.repeat ? "cert-export-repeat-error" : undefined}
            onToggle={() => toggle("repeat")} onChange={event => { setPfxRepeat(event.target.value); setErrors(({ repeat: _a, ...rest }) => rest); }} /></label>
        </div>
        {errors.pfx && <p id="cert-export-pfx-error" className="cert-field-error" role="alert">{errors.pfx}</p>}
        {errors.repeat && <p id="cert-export-repeat-error" className="cert-field-error" role="alert">{errors.repeat}</p>}
        {showKey && <div className="cert-input">
          <label htmlFor={exportFocus.key}>{t("cert.export.keyPassphrase")}</label>
          <PasswordField id={exportFocus.key} disabled={busy} autoComplete="off" value={keyPass} visible={visible.key} aria-invalid={errors.key ? true : undefined} aria-describedby={errors.key ? "cert-export-key-error" : undefined}
            onToggle={() => toggle("key")} onChange={event => { setKeyPass(event.target.value); setErrors(({ key: _a, ...rest }) => rest); }} />
          {errors.key && <p id="cert-export-key-error" className="cert-field-error" role="alert">{errors.key}</p>}
        </div>}
      </>}
      {errors.general && <p className="cert-notice cert-notice-bad" role="alert">{errors.general}</p>}
      {done && <p className="cert-notice cert-notice-info" role="status">{t("cert.export.done", { path: done })}</p>}
      <div className="dialog-actions">
        <button type="button" disabled={busy} onClick={onClose}>{done ? t("common.close") : t("common.cancel")}</button>
        <button type="submit" className="cert-primary" disabled={busy || !entry.certificate} aria-busy={busy}>{t("cert.export.run")}</button>
      </div>
    </form>
    {overwriteOpen && <CertOverwriteDialog onAnswer={answer => { setOverwriteOpen(false); overwriteAnswer.current?.(answer); overwriteAnswer.current = null; }} />}
  </dialog>;
}

/** One store folder: state badge, validity, names, key and file errors, with the entry actions. */
export function EntryCard({ entry, now, onView, onReveal, onExport, onMove, onArchive, onRestore, onDelete, archiveBusy, onUpload, npmWriting, onImport, onDiscard, profile }: { entry: StoreEntry; now: number; onView(): void; onReveal(): void; onExport(): void; onMove?(): void; onArchive?(): void; onRestore?(): void; onDelete?(): void; archiveBusy?: boolean; onUpload?(): void; npmWriting?: boolean;
  /** Prepared renewal (entry has a renewal record): import the CA's certificate, or discard the renewal. */
  onImport?(): void; onDiscard?(): void;
  /** Profile row of the card; absent: no row. `readOnly` (archived entries) shows the automatic result without buttons. */
  profile?: Pick<ProfileFieldProps, "profiles" | "onProfilesChange" | "assignment" | "onAssign" | "readOnly"> }) {
  const t = useT();
  const state = entryState(entry, now);
  const certificate = entry.certificate;
  const expired = !!certificate && certificate.notAfter <= now;
  const uploadReasonId = useId();
  const names = certificate?.names ?? entry.csr?.names ?? [];
  const renewal = entry.renewal;
  const keyFileText = entry.key
    ? t(entry.key.encrypted ? "cert.overview.key.encrypted" : "cert.overview.key.plain")
    : renewal?.keyOnServer ? "" : t("cert.overview.key.missing");
  const keyText = [entry.csr?.keyDescription, keyFileText].filter(Boolean).join(", ");
  const renewalText = [
    renewal?.keyOnServer && t("cert.overview.key.onServer", { server: renewal.serverName }),
    renewal?.period && t("cert.overview.renewalPeriod", { period: renewal.period }),
    renewal?.installed && t("cert.overview.installedOn", { date: formatDate(renewal.installed.at), server: renewal.serverName }),
  ].filter(Boolean).join(" · ");
  const days = state.daysLeft;
  const remaining = certificate && days !== null ? (days < 0 ? tp("cert.overview.daysAgo", Math.max(1, -days)) : days === 0 ? t("cert.overview.expiresToday") : tp("cert.overview.daysLeft", days)) : "";
  return <article className="cert-card" aria-label={entry.domain}>
    <header className="cert-card-head">
      <div className="cert-card-title">
        <h3>{entry.domain}</h3>
        <span className="cert-muted cert-mono">{entry.created ? `${entry.folderName} · ${entry.created}` : entry.folderName}</span>
      </div>
      <Badge tone={state.tone}>{t(`cert.state.${state.kind}` as TextKey)}</Badge>
    </header>
    <dl className="cert-fields">
      {entry.project && <div className="cert-field"><dt>{t("cert.project.label")}</dt><dd>{entry.project}</dd></div>}
      {certificate && <div className="cert-field"><dt>{t("cert.overview.validUntil")}</dt><dd>{`${formatDate(certificate.notAfter)} (${remaining})`}</dd></div>}
      {certificate && <div className="cert-field"><dt>{t("cert.field.issuer")}</dt><dd>{certificate.issuer || "–"}</dd></div>}
      {keyText && <div className="cert-field"><dt>{t("cert.overview.key")}</dt><dd>{keyText}</dd></div>}
      {profile && <CertificateProfileField {...profile} subject={entrySubjectOrg(entry)} project={entry.project} />}
      <div className="cert-field cert-field-wide"><dt>{t("cert.req.result.names")}</dt><dd>{names.length ? <ul className="cert-sans">{names.map(name => <li key={name}>{name}</li>)}</ul> : "–"}</dd></div>
    </dl>
    {renewalText && <p className="cert-muted cert-hint">{renewalText}</p>}
    {state.kind === "mismatch" && <p className="cert-notice cert-notice-bad">{t("cert.overview.mismatchNote")}</p>}
    {entry.errors.length > 0 && <div className="cert-notice cert-notice-warn"><ul className="cert-store-errors">{entry.errors.map((item, index) => <li key={index}>{`${item.file}: ${errorText(item.code)}`}</li>)}</ul></div>}
    <div className="cert-row cert-store-actions">
      <button type="button" disabled={!entryViewSource(entry)} onClick={onView}>{t("cert.tab.view")}</button>
      <button type="button" onClick={onReveal}>{t("cert.overview.openFolder")}</button>
      <button type="button" disabled={!certificate} onClick={onExport}>{t("cert.overview.export")}</button>
      {onImport && <button type="button" disabled={archiveBusy} onClick={onImport}>{t("renewal.import.open")}</button>}
      {onDiscard && <button type="button" disabled={archiveBusy} onClick={onDiscard}>{t("renewal.discard.open")}</button>}
      {onUpload && <button type="button" disabled={expired || npmWriting} aria-describedby={expired ? uploadReasonId : undefined}
        onClick={onUpload}>{t("npm.write.upload.open")}</button>}
      {onMove && <button type="button" onClick={onMove}>{t("cert.overview.move")}</button>}
      {onArchive && <button type="button" disabled={archiveBusy} onClick={onArchive}>{t("cert.archive.run")}</button>}
      {onRestore && <button type="button" disabled={archiveBusy} onClick={onRestore}>{t("cert.archive.restore")}</button>}
      {onDelete && <button type="button" className="cert-danger" disabled={archiveBusy} onClick={onDelete}>{t("cert.archive.delete")}</button>}
    </div>
    {onUpload && expired && <p id={uploadReasonId} className="cert-muted cert-hint">{t("error.NPM_LOCAL_EXPIRED")}</p>}
  </article>;
}

const sortLabel = (key: SortKey) => `cert.overview.sort.${key}` as TextKey;
const groupLabel = (mode: GroupMode) => `cert.overview.group.${mode}` as TextKey;

export interface ToolbarProps {
  view: CertOverviewView; query: string; copied: boolean; copyDisabled?: boolean; projectFormOpen: boolean;
  archiveOpen?: boolean; onToggleArchive?(): void;
  onQuery(value: string): void; onView(view: CertOverviewView): void; onNewProject(): void; onCopyList(): void;
}
/** Search, sort, group, filter and the list actions above the entries. */
export function OverviewToolbar({ view, query, copied, copyDisabled, projectFormOpen, archiveOpen, onToggleArchive, onQuery, onView, onNewProject, onCopyList }: ToolbarProps) {
  const t = useT();
  return <div className="cert-toolbar" role="group" aria-label={t("cert.overview.toolbar")}>
    <div className="cert-input cert-input-search">
      <label htmlFor="cert-overview-search">{t("cert.overview.search")}</label>
      <input id="cert-overview-search" type="search" value={query} spellCheck={false} autoComplete="off" onChange={event => onQuery(event.target.value)} />
    </div>
    <div className="cert-input">
      <label htmlFor="cert-overview-sort">{t("cert.overview.sort")}</label>
      <select id="cert-overview-sort" value={view.sort} onChange={event => onView({ ...view, sort: event.target.value as SortKey })}>
        {SORT_KEYS.map(key => <option key={key} value={key}>{t(sortLabel(key))}</option>)}
      </select>
    </div>
    <button type="button" className="cert-toggle" aria-pressed={view.direction === "desc"} onClick={() => onView({ ...view, direction: view.direction === "desc" ? "asc" : "desc" })}>{t("cert.overview.descending")}</button>
    <div className="cert-input">
      <label htmlFor="cert-overview-group">{t("cert.overview.group")}</label>
      <select id="cert-overview-group" value={view.group} onChange={event => onView({ ...view, group: event.target.value as GroupMode })}>
        {GROUP_MODES.map(mode => <option key={mode} value={mode}>{t(groupLabel(mode))}</option>)}
      </select>
    </div>
    <label className="cert-check"><input type="checkbox" checked={view.onlyProblems} onChange={event => onView({ ...view, onlyProblems: event.target.checked })} />{t("cert.overview.onlyProblems")}</label>
    <button id="cert-overview-new-project-button" type="button" aria-expanded={projectFormOpen} aria-controls={projectFormOpen ? "cert-overview-new-project" : undefined} onClick={onNewProject}>{t("cert.project.new")}</button>
    {onToggleArchive && <button type="button" aria-expanded={archiveOpen} aria-controls={archiveOpen ? "cert-store-archive" : undefined}
      onClick={onToggleArchive}>{t(archiveOpen ? "cert.archive.hide" : "cert.archive.show")}</button>}
    <button type="button" disabled={copyDisabled} onClick={onCopyList}>{copied ? t("cert.overview.copied") : t("cert.overview.copyList")}</button>
  </div>;
}

/** "2 abgelaufen · 3 laufen in 30 Tagen ab · …"; nothing when no entry has a countable state. */
export function OverviewSummary({ entries, now }: { entries: readonly StoreEntry[]; now: number }) {
  const text = summaryText(summarize(entries, now));
  return text ? <p className="cert-summary" role="status">{text}</p> : null;
}

export function NoMatches({ onReset }: { onReset(): void }) {
  const t = useT();
  return <div className="cert-row cert-no-matches">
    <p className="cert-muted" role="status">{t("cert.overview.noMatches")}</p>
    <button type="button" onClick={onReset}>{t("cert.overview.resetFilter")}</button>
  </div>;
}

export interface ResultsProps {
  groups: readonly EntryGroup[]; grouped: boolean;
  /** Entries before filtering; with some but none visible the "no matches" state shows. */
  total: number; collapsed: ReadonlySet<string>;
  onToggle(key: string): void; onReset(): void; renderEntry(entry: StoreEntry): ReactNode; renderGroupActions?(group: EntryGroup): ReactNode;
  /** Muted line of a group (e.g. renewals that are listed with their servers); replaces the "empty" text. */
  groupNote?(group: EntryGroup): ReactNode;
}
/** The entries as one list or as collapsible sections with their counts. */
export function OverviewResults({ groups, grouped, total, collapsed, onToggle, onReset, renderEntry, renderGroupActions, groupNote }: ResultsProps) {
  const t = useT();
  if (total > 0 && groups.every(group => group.entries.length === 0)) return <NoMatches onReset={onReset} />;
  if (!grouped) return groups.length ? <ul className="cert-store-list">{groups[0].entries.map(entry => <li key={entry.path}>{renderEntry(entry)}</li>)}</ul> : null;
  return <div className="cert-section">{groups.map((group, index) => {
    const open = !collapsed.has(group.key);
    const listId = `cert-group-list-${index}`;
    return <section key={group.key} className="cert-group">
      <div className="cert-group-header"><h3 className="cert-group-title">
        <button type="button" className="cert-group-toggle" aria-expanded={open} aria-controls={open ? listId : undefined} onClick={() => onToggle(group.key)}>
          <span>{group.label}</span><span className="cert-muted">({group.entries.length})</span>
        </button>
      </h3>{renderGroupActions?.(group)}</div>
      {open && (() => {
        const note = groupNote?.(group);
        if (group.entries.length === 0) return note || <p className="cert-muted">{t("cert.overview.groupEmpty")}</p>;
        return <>
          <ul id={listId} className="cert-store-list">{group.entries.map(entry => <li key={entry.path}>{renderEntry(entry)}</li>)}</ul>
          {note}
        </>;
      })()}
    </section>;
  })}</div>;
}

interface FolderTarget {
  path: string;
  name: string;
  project: boolean;
  entries: readonly StoreEntry[];
}

export function OverviewArchive({ archive, renderEntry, renderProjectActions }: {
  archive: StoreArchiveList | null;
  renderEntry(entry: StoreEntry): ReactNode;
  renderProjectActions(name: string, entries: readonly StoreEntry[]): ReactNode;
}) {
  const t = useT();
  const projects = new Map<string, StoreEntry[]>(archive?.projects.map(name => [name, []]));
  const ungrouped: StoreEntry[] = [];
  for (const entry of archive?.entries ?? []) {
    if (entry.project) {
      const entries = projects.get(entry.project) ?? [];
      entries.push(entry);
      projects.set(entry.project, entries);
    } else {
      ungrouped.push(entry);
    }
  }
  const cards = (entries: readonly StoreEntry[]) => <ul className="cert-store-list">
    {entries.map(entry => <li key={entry.path}>{renderEntry(entry)}</li>)}
  </ul>;
  return <section id="cert-store-archive" className="cert-section cert-block" aria-labelledby="cert-store-archive-title">
    <h3 id="cert-store-archive-title">{t("cert.archive.heading")}</h3>
    {archive?.truncated && <p className="cert-notice cert-notice-warn" role="status">{t("cert.overview.truncated")}</p>}
    {archive && !ungrouped.length && !projects.size && <p className="cert-muted">{t("cert.archive.empty")}</p>}
    {[...projects].map(([name, entries]) => <section key={name} className="cert-group">
      <div className="cert-group-header"><h4 className="cert-group-title">{name}</h4>{renderProjectActions(name, entries)}</div>
      {entries.length > 0 && cards(entries)}
    </section>)}
    {ungrouped.length > 0 && cards(ungrouped)}
  </section>;
}

export function OverviewStoreSections({ entries, now, children, archive }: {
  entries: readonly StoreEntry[];
  now: number;
  children: ReactNode;
  archive: ReactNode;
}) {
  return <>
    <OverviewSummary entries={entries} now={now} />
    {children}
    {archive}
  </>;
}

export function certificateUsages(
  entries: readonly StoreEntry[], info: StoreRemoveInfo, connections: readonly NpmConnection[],
  snapshots: ReadonlyMap<string, NpmSnapshot>,
): CertificateUsage[] {
  const normalize = (sha?: string) => sha?.replace(/:/g, "").toLowerCase();
  const fingerprints = new Set([
    ...info.validCertificates.map(cert => normalize(cert.sha256)),
    ...entries.map(entry => normalize(entry.certificate?.sha256)).filter(Boolean),
  ]);
  return connections.flatMap(connection => (snapshots.get(connection.id)?.certificates ?? [])
    .filter(cert => {
      const fingerprint = normalize(cert.pem?.sha256);
      if (fingerprint && fingerprints.has(fingerprint)) return true;
      return entries.some(entry => cert.localMatch?.folder === entry.folderName && cert.localMatch.project === entry.project);
    })
    .map(cert => ({ connection: connection.name, proxyHosts: cert.proxyHosts.length })));
}

export interface OverviewProps {
  folder: string;
  npmConnections: NpmConnection[];
  serverConnections: ServerConnection[];
  onServerChange(update: (connections: ServerConnection[]) => ServerConnection[]): void;
  sessions: SavedSession[];
  npmPromptChannel: NpmPromptChannel;
  onNpmChange(update: (connections: NpmConnection[]) => NpmConnection[]): void;
  /** True while the tab is shown; the list is reloaded each time it becomes active. */
  active: boolean;
  onChooseFolder(path: string): void;
  onView(source: CertSource): void;
  /** Sorting, grouping and filter choices; stored by the caller. */
  view: CertOverviewView;
  onViewChange(view: CertOverviewView): void;
  /** Copies to the clipboard and reports whether it worked. */
  onCopy(value: string): Promise<boolean>;
  /** Organisation profiles and the profile chosen by hand per entry (key: `entryAssignmentKey`). */
  profiles: readonly CertOrgProfile[];
  onProfilesChange(profiles: CertOrgProfile[]): void;
  assignments: ProfileAssignments;
  /** Stores (name or ""), or with undefined removes, the choice of one entry key. */
  onAssign(key: string, value: string | undefined): void;
  /** An entry moved to another project: its choice follows from the old key to the new one. */
  onAssignmentMove(from: string, to: string): void;
  /** Entries were archived: their stored choices are dropped (a restored folder starts on automatic). One call for all keys. */
  onAssignmentsDrop(keys: string[]): void;
}

/** Übersicht: all request folders of the main folder with state, expiry and actions. */
export function CertificateOverview({ folder, active, onChooseFolder, onView, view, onViewChange, onCopy, npmConnections, sessions, npmPromptChannel, onNpmChange, profiles, onProfilesChange, assignments, onAssign, onAssignmentMove, onAssignmentsDrop, serverConnections, onServerChange }: OverviewProps) {
  const t = useT();
  const mounted = useRef(true);
  const statusTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [query, setQuery] = useToolDraft("overview.query", "");
  const [archiveOpen, setArchiveOpen] = useToolDraft("overview.archiveOpen", false);
  const [archived, setArchived] = useState<StoreArchiveList | null>(null);
  const archiveRequested = useRef(false);
  const [archiveError, setArchiveError] = useState("");
  const [actionError, setActionError] = useState("");
  const [actionBusy, setActionBusy] = useState(false);
  const actionLock = useRef(false);
  const [removing, setRemoving] = useState<{ target: FolderTarget; mode: "archive" | "delete"; info: StoreRemoveInfo } | null>(null);
  const [npmSnapshots, setNpmSnapshots] = useState(() => new Map<string, NpmSnapshot>());
  const npmConnectionsRef = useRef(npmConnections);
  npmConnectionsRef.current = npmConnections;
  const folderRef = useRef(folder);
  folderRef.current = folder;
  const activeRef = useRef(active);
  activeRef.current = active;
  const currentFolder = () => mounted.current && folderRef.current === folder;
  const [npmAction, setNpmAction] = useState<{ action: NpmDialogAction; connectionId?: string } | null>(null);
  const [npmWriting, setNpmWriting] = useState<NpmWriteInput["kind"] | null>(null);
  const npmWriteLock = useRef(false);
  const [npmStatus, setNpmStatus] = useState<NpmWriteInput["kind"] | null>(null);
  const [npmWriteNotice, setNpmWriteNotice] = useState<{ id: string; error: unknown } | null>(null);
  const [npmWriteError, setNpmWriteError] = useState<unknown>(null);
  const [npmDialog, setNpmDialog] = useState<{ id: string | null } | null>(null);
  const [npmRevisions, setNpmRevisions] = useState(() => new Map<string, number>());
  const [serverDialog, setServerDialog] = useState<{ id: string | null } | null>(null);
  const [serverRevisions, setServerRevisions] = useState(() => new Map<string, number>());
  const [serverSnapshots, setServerSnapshots] = useState(() => new Map<string, { key: string; scan: ServerScan }>());
  const updateServerSnapshot = (id: string, snapshot: { key: string; scan: ServerScan } | null) =>
    setServerSnapshots(current => {
      const next = new Map(current);
      if (snapshot) next.set(id, snapshot);
      else next.delete(id);
      return next;
    });
  const upsertNpm = (connection: NpmConnection) => onNpmChange(current =>
    current.some(item => item.id === connection.id)
      ? current.map(item => item.id === connection.id ? connection : item)
      : [...current, connection]);

  const [collapsed, setCollapsed, resetCollapsed] = useToolDraft<string[]>("overview.collapsed", []);
  const collapsedGroups = useMemo(() => new Set(collapsed), [collapsed]);
  const [copied, setCopied] = useState(false);
  const [status, setStatus] = useState("");
  const [newProject, setNewProject] = useState(false);
  const [moving, setMoving] = useState<StoreEntry | null>(null);
  const [guard] = useState(createLatestGuard);
  const [list, setList] = useState<StoreList | null>(null);
  const [loading, setLoading] = useState(false);
  const visibleLoad = useRef<number | null>(null);
  // Whether the shown error came from listing the store (a later successful reload clears it).
  const loadFailed = useRef(false);
  const [error, setError] = useState("");
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
  // null: follow the default (open while the overview is empty); a click overrides it.
  const [exporting, setExporting] = useState<StoreEntry | null>(null);
  const [renewalAction, setRenewalAction] = useState<RenewalAction | null>(null);

  const load = async ({ includeArchive = archiveOpen || archiveRequested.current, background = false } = {}) => {
    if (!folder) return;
    if (includeArchive) archiveRequested.current = true;
    const current = guard.next();
    // A background reload that supersedes a visible one takes over its loading line.
    if (!background || visibleLoad.current !== null) {
      visibleLoad.current = current;
      setLoading(true);
    }
    // Background reloads keep other messages (e.g. from revealing a file) until they succeed.
    if (!background) setError("");
    const [normal, archive] = await Promise.allSettled([
      listStore(folder),
      includeArchive ? listStoreArchive(folder) : Promise.resolve(null),
    ] as const);
    if (!currentFolder()) return;
    if (visibleLoad.current === current) {
      visibleLoad.current = null;
      setLoading(false);
    }
    if (!guard.isCurrent(current)) return;
    if (normal.status === "fulfilled") {
      setList(normal.value);
      if (!background || loadFailed.current) setError("");
      loadFailed.current = false;
    } else { setError(errorText(normal.reason)); loadFailed.current = true; }
    if (includeArchive) {
      if (archive.status === "fulfilled") { setArchived(archive.value); setArchiveError(""); }
      else { setArchived(null); setArchiveError(archiveErrorText(archive.reason)); }
    }
    setNow(Math.floor(Date.now() / 1000));
  };
  const loadRef = useRef(load);
  loadRef.current = load;

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; clearTimeout(statusTimer.current); clearTimeout(copyTimer.current); };
  }, []);
  // A new folder drops everything of the old one; answers of requests still in flight are ignored from now on.
  const lastFolder = useRef(folder);
  useEffect(() => {
    // A folder change (possibly from main's settings) is no user edit of the draft.
    if (lastFolder.current !== folder) resetCollapsed([]);
    lastFolder.current = folder;
    visibleLoad.current = null;
    loadFailed.current = false;
    guard.invalidate(); setList(null); setLoading(false); setError(""); setMoving(null); setNewProject(false);
    archiveRequested.current = false;
    setArchived(null); setArchiveError(""); setRemoving(null); setActionError(""); setStatus("");
    setExporting(null); setRenewalAction(null); setNpmSnapshots(new Map()); setNpmAction(null); setNpmStatus(null); setNpmWriteError(null); setNpmWriteNotice(null);
  }, [folder]);
  useEffect(() => { if (folder && active) void loadRef.current(); }, [folder, active]);
  useEffect(() => {
    if (!folder) return;
    let disposed = false;
    const subscription = listen(STORE_CHANGED_EVENT, () => {
      if (!disposed && currentFolder() && activeRef.current) void loadRef.current({ background: true });
    }, {
      target: { kind: "WebviewWindow", label: getCurrentWindow().label },
    });
    void watchStore(folder).catch((reason: unknown) => { if (!disposed && mounted.current) setError(errorText(reason)); });
    return () => {
      disposed = true;
      void subscription.then(unlisten => unlisten()).catch(() => undefined);
      void unwatchStore().catch(() => undefined);
    };
  }, [folder]);

  const changeFolder = async () => {
    try {
      const path = await chooseCertFolder(t("cert.setup.dialogTitle"), folder);
      if (path && mounted.current) onChooseFolder(path);
    } catch (reason: unknown) { if (mounted.current) setError(errorText(reason)); }
  };
  const reveal = (entry: StoreEntry) => {
    const file = entry.certificate?.file ?? entry.csr?.file ?? entry.key?.file;
    void revealItemInDir(file ? joinPath(entry.path, file) : entry.path).catch((reason: unknown) => { if (mounted.current) setError(errorText(reason)); });
  };

  const announce = (text: string) => {
    clearTimeout(statusTimer.current);
    setStatus(text);
    statusTimer.current = setTimeout(() => setStatus(""), 5000);
  };
  const copyList = async (visible: readonly StoreEntry[]) => {
    const copiedOk = await onCopy([expiryListText(visible, now), ...serverLines].join("\n"));
    if (!mounted.current || !copiedOk) return;
    clearTimeout(copyTimer.current);
    setCopied(true);
    copyTimer.current = setTimeout(() => setCopied(false), 3000);
  };
  const toggleGroup = (key: string) => setCollapsed(current => current.includes(key) ? current.filter(item => item !== key) : [...current, key]);
  const resetFilter = () => {
    setQuery("");
    if (view.onlyProblems) onViewChange({ ...view, onlyProblems: false });
    document.getElementById("cert-overview-search")?.focus();
  };
  // After a move the card may have left the list; focus then falls back to the search field instead of the page.
  const moved = (entry: StoreEntry) => {
    setMoving(null);
    announce(t("cert.overview.moved", { name: entry.domain }));
    void load().then(() => {
      const focused = document.activeElement;
      if (mounted.current && (!focused || focused === document.body)) document.getElementById("cert-overview-search")?.focus();
    });
  };

  const prepareRemoval = async (mode: "archive" | "delete", target: FolderTarget) => {
    if (actionLock.current) return;
    actionLock.current = true;
    setActionError(""); setActionBusy(true);
    try {
      const info = await storeRemoveInfo(folder, target.path);
      if (currentFolder()) setRemoving({ mode, target, info });
    } catch (reason) {
      if (currentFolder()) setActionError(archiveErrorText(reason));
    } finally {
      actionLock.current = false;
      if (mounted.current) setActionBusy(false);
    }
  };
  const actOnFolder = async (mode: "archive" | "delete" | "restore", target: FolderTarget) => {
    if (actionLock.current) return;
    actionLock.current = true;
    setActionError(""); setActionBusy(true);
    try {
      const action = { archive: archiveStoreFolder, delete: deleteArchivedStoreFolder, restore: restoreStoreFolder }[mode];
      const destination = await action(folder, target.path);
      // Even if the folder changed meanwhile: the archived entries are gone from the main store.
      if (mode === "archive") onAssignmentsDrop(target.entries.map(entryAssignmentKey));
      // A restored folder starts on automatic: a choice stored under its (possibly new) name belongs to another entry.
      if (mode === "restore" && destination) {
        const parts = destination.split(/[\\/]/).filter(Boolean);
        const nested = !target.project && Boolean(target.entries[0]?.project);
        onAssignmentsDrop(target.project ? target.entries.map(entry => assignmentKey(parts[parts.length - 1], entry.folderName)) : [parts.slice(nested ? -2 : -1).join("/")]);
      }
      if (!currentFolder()) return;
      setRemoving(null);
      if (destination) {
        const nested = !target.project && Boolean(target.entries[0]?.project);
        const length = nested ? 2 : 1;
        const separator = pathSeparator(folder) === "\\" ? /[\\/]/ : "/";
        const previous = target.path.split(separator).slice(-length).join("/");
        const next = destination.split(separator);
        if (previous !== next.slice(-length).join("/")) {
          clearTimeout(statusTimer.current);
          const path = next.slice(-(length + (mode === "archive" ? 1 : 0))).join("/");
          setStatus(t(mode === "archive" ? "cert.archive.archivedAs" : "cert.archive.restoredAs", { path }));
        }
      }
      await load({ includeArchive: true });
      if (currentFolder() && document.activeElement === document.body) {
        document.getElementById("cert-overview-search")?.focus();
      }
    } catch (reason) {
      if (currentFolder()) {
        setActionError(archiveErrorText(reason));
        await load({ includeArchive: true });
      }
    } finally {
      actionLock.current = false;
      if (mounted.current) setActionBusy(false);
    }
  };
  const updateNpmSnapshot = (id: string, snapshot: NpmSnapshot | null) => setNpmSnapshots(current => {
    const next = new Map(current);
    if (snapshot) next.set(id, snapshot);
    else next.delete(id);
    return next;
  });
  const reloadNpmSection = (id: string) => {
    updateNpmSnapshot(id, null);
    setNpmRevisions(current => new Map(current).set(id, (current.get(id) ?? 0) + 1));
  };
  const openNpmConnections = (id: string | null) => {
    if (!npmWriteLock.current) setNpmDialog({ id });
  };
  const npmTargets = npmConnections.flatMap(connection => {
    const snapshot = npmSnapshots.get(connection.id);
    return snapshot && canManageNpmCertificates(snapshot.permissions) ? [{ connection, snapshot }] : [];
  });
  const openNpmAction = (action: NpmDialogAction, connectionId?: string) => {
    if (npmWriteLock.current) return;
    setNpmAction({ action, connectionId });
    setNpmStatus(null);
    setNpmWriteError(null);
    setNpmWriteNotice(null);
  };
  const writeNpm = async (connection: NpmConnection, action: NpmWriteInput, code?: string) => {
    npmWriteLock.current = true;
    setNpmWriting(action.kind);
    try {
      const { snapshot } = await writeNpmCertificate(connection, npmPromptChannel(), action, folder, code);
      if (currentFolder()) {
        const current = npmConnectionsRef.current.find(item => item.id === connection.id);
        const unchanged = current && (Object.keys(connection) as (keyof NpmConnection)[])
          .every(key => current[key] === connection[key]);
        if (unchanged && !snapshot) reloadNpmSection(connection.id);
        else updateNpmSnapshot(connection.id, unchanged ? snapshot : null);
        setNpmStatus(action.kind);
      }
    } finally {
      npmWriteLock.current = false;
      if (mounted.current) setNpmWriting(null);
    }
  };

  const archiveBase = archived?.root ?? joinPath(folder, "_archive");
  // Live paths from the current scan of the record's server; null (server not checked) without one.
  const serverLive = (entry: StoreEntry) => {
    const id = entry.renewal?.serverId;
    if (!id) return null;
    const connection = serverConnections.find(item => item.id === id);
    const key = connection && serverScanKey(connection, serverRevisions.get(id) ?? 0, sessions);
    return snapshotLivePaths(serverSnapshots.get(id), key);
  };
  // rowActions false: the card hangs in a server row, whose status already offers import and discard.
  const renderEntry = (entry: StoreEntry, inArchive: boolean, options: { rowActions: boolean } = { rowActions: true }) => {
    const target = { path: entry.path, name: entry.folderName, project: false, entries: [entry] };
    const key = entryAssignmentKey(entry);
    return <EntryCard entry={entry} now={now} archiveBusy={actionBusy} onReveal={() => reveal(entry)} onExport={() => setExporting(entry)}
      profile={inArchive ? { profiles, onProfilesChange, readOnly: true } : { profiles, onProfilesChange, assignment: profileAssignment(assignments, key), onAssign: value => onAssign(key, value) }}
      onUpload={!inArchive && entry.certificate && entry.key && npmTargets.length ? () => openNpmAction({ kind: "upload", entry }) : undefined}
      npmWriting={!!npmWriting}
      onImport={!inArchive && options.rowActions && entry.renewal && !entry.renewal.installed ?() => setRenewalAction({ kind: "import", entry }) : undefined}
      onDiscard={!inArchive && options.rowActions && canDiscardRenewal(entry) ? () => setRenewalAction({ kind: "discard", entry, remote: recordPaths(entry), live: serverLive(entry) }) : undefined}
      onMove={inArchive ? undefined : () => setMoving(entry)}
      onArchive={inArchive ? undefined : () => void prepareRemoval("archive", target)}
      onRestore={inArchive ? () => void actOnFolder("restore", target) : undefined}
      onDelete={inArchive ? () => void prepareRemoval("delete", target) : undefined}
      onView={() => { const source = entryViewSource(entry); if (source) onView(source); }} />;
  };

  // All entries (actions, project archiving, server sections) and the local ones: server-mode renewals of a known server live in its section only.
  const entries = list?.entries ?? [];
  const { local: localEntries, byServer } = splitServerRecords(entries, serverConnections.map(connection => connection.id));
  const serverRecordsOfProject = (project: string) => [...byServer.values()].reduce((sum, list) => sum + list.filter(entry => entry.project === project).length, 0);
  const model = buildOverview(localEntries, view, query, now, list?.projects ?? []);
  const serverScans = serverConnections.map(connection => ({
    connection, key: serverScanKey(connection, serverRevisions.get(connection.id) ?? 0, sessions),
  }));
  const serverLines = serverScans.flatMap(({ connection, key }) => {
    const snapshot = serverSnapshots.get(connection.id);
    if (!snapshot || snapshot.key !== key) return [];
    const { scan } = snapshot;
    const vhosts = filterServerVhosts(scan, query, view.onlyProblems);
    return serverExpiryLines({ ...scan, vhosts }, Math.floor(Date.now() / 1000), connection.name, connection.warnDays);
  });
  // Only empty projects, shown as sections: those sections say it, an extra "nothing found" text would contradict them.
  const showEmpty = entries.length === 0 && !(view.group === "project" && (list?.projects.length ?? 0) > 0);
  // The user's last open/close choice is stored with the view (per device); until then an empty folder opens it.
  const guideOpen = view.guide === "auto" ? !!list && showEmpty && !error : view.guide === "open";
  return <div className="cert-section">
    <div className="cert-row">
      <button type="button" disabled={!!npmWriting} onClick={() => openNpmConnections(null)}>{t("npm.connections.open")}</button>
      <button type="button" onClick={() => setServerDialog({ id: null })}>{t("server.connections.open")}</button>
    </div>
    {folder ? <>
      <div className="cert-row cert-store-head">
        <span className="cert-muted cert-source">{t("cert.overview.folder", { path: folder })}</span>
        <button type="button" className="cert-small-button" onClick={() => void changeFolder()}>{t("cert.overview.change")}</button>
        <button type="button" className="cert-small-button" disabled={loading} onClick={() => void load()}>{t("app.refresh")}</button>
        <button type="button" className="cert-small-button" aria-expanded={guideOpen} aria-controls="cert-overview-guide" onClick={() => onViewChange({ ...view, guide: guideOpen ? "closed" : "open" })}>{t("cert.overview.guide")}</button>
      </div>
      {guideOpen && <CertGuide id="cert-overview-guide" />}
      {loading && <p role="status" className="cert-muted">{t("app.loading")}</p>}
      {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
      {list?.truncated && <p className="cert-notice cert-notice-warn" role="status">{t("cert.overview.truncated")}</p>}
      {list && showEmpty && !error && <p className="cert-muted">{t("cert.overview.empty")}</p>}
      {list && entries.length > 0 && localEntries.length === 0 && <p className="cert-muted">{t("cert.overview.allOnServers")}</p>}
      {list && <>
        <OverviewToolbar view={view} query={query} copied={copied} copyDisabled={model.visible.length === 0 && serverLines.length === 0} projectFormOpen={newProject}
          archiveOpen={archiveOpen} onToggleArchive={() => {
            setArchiveOpen(!archiveOpen);
            if (!archiveOpen) void load({ includeArchive: true });
          }}
          onQuery={setQuery} onView={onViewChange} onNewProject={() => setNewProject(value => !value)} onCopyList={() => void copyList(model.visible)} />
        {newProject && <div id="cert-overview-new-project">
          <NewProjectForm baseDir={folder} id="cert-overview-new-project-name" returnFocusId="cert-overview-new-project-button"
            onCancel={() => setNewProject(false)}
            onCreated={name => { setNewProject(false); announce(t("cert.project.created", { name })); void load(); }} />
        </div>}
      </>}
      {actionError && !removing && <p className="cert-notice cert-notice-bad" role="alert">{actionError}</p>}
      {status && <p className="cert-muted" role="status">{status}</p>}
      <OverviewStoreSections entries={localEntries} now={now} archive={archiveOpen && <>
        {archiveError && <p className="cert-notice cert-notice-bad" role="alert">{archiveError}</p>}
        <OverviewArchive archive={archived} renderEntry={entry => renderEntry(entry, true)}
          renderProjectActions={(name, projectEntries) => {
            const target = { path: joinPath(archiveBase, name), name, project: true, entries: projectEntries };
            return <div className="cert-row">
              <button type="button" disabled={actionBusy} onClick={() => void actOnFolder("restore", target)}>{t("cert.archive.restore")}</button>
              <button type="button" className="cert-danger" disabled={actionBusy}
                onClick={() => void prepareRemoval("delete", target)}>{t("cert.archive.delete")}</button>
            </div>;
          }} />
      </>}>
        <OverviewResults groups={model.groups} grouped={view.group !== "none"} total={localEntries.length} collapsed={collapsedGroups} onToggle={toggleGroup} onReset={resetFilter}
          renderEntry={entry => renderEntry(entry, false)}
          groupNote={group => {
            const count = group.key.startsWith("project:") ? serverRecordsOfProject(group.label) : 0;
            return count > 0 ? <p className="cert-muted">{tp("cert.overview.serverRecords", count)}</p> : null;
          }}
          renderGroupActions={group => view.group === "project" && group.key.startsWith("project:") &&
            <button type="button" disabled={actionBusy} onClick={() => void prepareRemoval("archive", {
              path: joinPath(folder, group.label), name: group.label, project: true,
              entries: entries.filter(entry => entry.project === group.label),
            })}>{t("cert.archive.project")}</button>} />
      </OverviewStoreSections>
      {removing && <CertificateRemoveDialog mode={removing.mode} name={removing.target.name} project={removing.target.project}
        info={removing.info} entries={removing.target.entries} now={now} busy={actionBusy} error={actionError}
        uncheckedConnections={npmConnections.filter(connection => { const snapshot = npmSnapshots.get(connection.id); return !snapshot || snapshot.truncated; }).map(connection => connection.name)}
        usages={certificateUsages(removing.target.entries, removing.info, npmConnections, npmSnapshots)}
        onClose={() => { setRemoving(null); setActionError(""); }}
        onConfirm={() => void actOnFolder(removing.mode, removing.target)} onExport={setExporting} />}
      {exporting && <ExportDialog entry={exporting} onClose={() => setExporting(null)} />}
      {renewalAction && renewalAction.kind !== "prepare" && <RenewalHost action={renewalAction} onClose={() => setRenewalAction(null)} context={{
        folder, profiles, promptChannel: npmPromptChannel, onCopy, onChanged: () => void loadRef.current(),
      }} />}
      {moving && list && <MoveDialog entry={moving} baseDir={folder} projects={list.projects} onClose={() => setMoving(null)} onMoved={moved}
        onMoveDone={(entry, location) => onAssignmentMove(entryAssignmentKey(entry), assignmentKey(location.project, location.folderName))} />}
    </> : <CertSetupPanel onChosen={onChooseFolder} />}
    {(!folder || !list) && (npmConnections.length > 0 || serverConnections.length > 0) && <div className="cert-toolbar">
      <label className="cert-input cert-input-search">{t("cert.overview.search")}
        <input type="search" value={query} spellCheck={false} onChange={event => setQuery(event.target.value)} />
      </label>
      <label className="cert-check"><input type="checkbox" checked={view.onlyProblems}
        onChange={event => onViewChange({ ...view, onlyProblems: event.target.checked })} />{t("cert.overview.onlyProblems")}</label>
      {serverConnections.length > 0 && <button type="button" disabled={!serverLines.length}
        onClick={() => void copyList([])}>{copied ? t("cert.overview.copied") : t("cert.overview.copyList")}</button>}
    </div>}
    {npmStatus && <p className="cert-notice cert-notice-good" role="status">{t(`npm.write.${npmStatus}.done`)}</p>}
    {npmWriting && !npmAction && <p className="cert-notice cert-notice-info" role="status">{t(`npm.write.${npmWriting}.busy`)}</p>}
    {npmWriteError !== null && <p className="cert-notice cert-notice-bad" role="alert">{errorText(npmWriteError)}</p>}
    {npmConnections.map(connection => <NpmSection key={`${folder}:${connection.id}:${npmRevisions.get(connection.id) ?? 0}`}
      connection={connection} active={active} paused={!!(npmDialog || npmAction || npmWriting || serverDialog)} folder={folder} promptChannel={npmPromptChannel}
      query={query} onlyProblems={view.onlyProblems} onEdit={() => openNpmConnections(connection.id)} onUpdate={upsertNpm}
      notice={npmWriteNotice?.id === connection.id ? errorText(npmWriteNotice.error) : undefined}
      snapshot={npmSnapshots.get(connection.id)} onSnapshot={snapshot => updateNpmSnapshot(connection.id, snapshot)}
      onAction={action => openNpmAction(action, connection.id)} />)}
    {serverScans.map(({ connection, key }) => <ServerSection key={connection.id} connection={connection}
      scanKey={key} active={active} paused={!!(serverDialog || npmDialog || npmAction)}
      promptChannel={npmPromptChannel} query={query} onlyProblems={view.onlyProblems}
      onSnapshot={scan => updateServerSnapshot(connection.id, scan ? {
        key, scan,
      } : null)} onEdit={() => setServerDialog({ id: connection.id })}
      store={{ folder, entries, renderEntry: (entry, options) => renderEntry(entry, false, options), now, profiles, onCopy, loadInstallMaterial: loadRenewalInstallMaterial, onLocalChange: () => void loadRef.current() }} />)}
    {serverDialog && <ServerConnections connections={serverConnections} sessions={sessions} initialId={serverDialog.id} promptChannel={npmPromptChannel}
      onUpsert={connection => onServerChange(current => current.some(item => item.id === connection.id)
        ? current.map(item => item.id === connection.id ? connection : item) : [...current, connection])}
      onDelete={id => {
        updateServerSnapshot(id, null);
        onServerChange(current => current.filter(item => item.id !== id));
      }}
      onSaved={id => {
        updateServerSnapshot(id, null);
        setServerRevisions(current => new Map(current).set(id, (current.get(id) ?? 0) + 1));
      }}
      onClose={() => setServerDialog(null)} />}
    {npmAction && <NpmWriteDialog action={npmAction.action}
      targets={npmAction.connectionId ? npmTargets.filter(item => item.connection.id === npmAction.connectionId) : npmTargets}
      onWrite={writeNpm} onClose={() => setNpmAction(null)}
      onConnectionError={id => { if (currentFolder()) reloadNpmSection(id); }}
      onUncertain={(id, error) => {
        if (!currentFolder()) return;
        setNpmWriteNotice({ id, error });
        reloadNpmSection(id);
      }}
      onDetachedError={reason => { if (currentFolder()) setNpmWriteError(reason); }} />}
    {npmDialog && <NpmConnections connections={npmConnections} sessions={sessions} initialId={npmDialog.id}
      onUpsert={upsertNpm} onDelete={id => {
        if (npmWriteLock.current) return;
        updateNpmSnapshot(id, null);
        onNpmChange(current => current.filter(item => item.id !== id));
      }}
      onSaved={reloadNpmSection}
      onClose={() => setNpmDialog(null)} />}
  </div>;
}
