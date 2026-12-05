import { useEffect, useRef, useState } from "react";
import { createProject, isValidProjectName, movedLocation, moveToProject, type MovedLocation, normalizeProjectName, PROJECT_NAME_MAX, projectErrorText, projectProblemText, validateProjectName, type StoreEntry } from "../lib/certs";
import { useT } from "../i18n";
import { useModal } from "./useModal";
import "./CertificateTool.css";

/** Inline form that creates a project folder; used by the overview, the move dialog and the request form (no nested <form>, Enter is handled here). */
export function NewProjectForm({ baseDir, id, returnFocusId, onCreated, onCancel }: { baseDir: string; id: string; returnFocusId: string; onCreated(name: string): void; onCancel(): void }) {
  const t = useT();
  const mounted = useRef(true);
  const inFlight = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  const [name, setName] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    mounted.current = true;
    input.current?.focus();
    return () => { mounted.current = false; };
  }, []);
  // The input is disabled while busy; it can only take focus again once busy is false.
  useEffect(() => { if (error && !busy) input.current?.focus(); }, [error, busy]);

  const close = (action: () => void) => { document.getElementById(returnFocusId)?.focus(); action(); };
  const submit = async () => {
    if (busy || inFlight.current) return;
    const problem = validateProjectName(name);
    if (problem) { setError(projectProblemText(problem)); return; }
    inFlight.current = true;
    setBusy(true); setError("");
    try {
      await createProject(baseDir, name);
      if (mounted.current) close(() => onCreated(normalizeProjectName(name)));
    } catch (reason: unknown) {
      if (mounted.current) setError(projectErrorText(reason, "create"));
    } finally {
      inFlight.current = false;
      if (mounted.current) setBusy(false);
    }
  };
  return <div className="cert-inline-form" role="group" aria-label={t("cert.project.new")}>
    <div className="cert-input">
      <label htmlFor={id}>{t("cert.project.name")}</label>
      <input id={id} ref={input} value={name} maxLength={PROJECT_NAME_MAX} disabled={busy} spellCheck={false} autoComplete="off"
        aria-invalid={error ? true : undefined} aria-describedby={error ? `${id}-error` : undefined}
        onChange={event => { setName(event.target.value); setError(""); }}
        onKeyDown={event => {
          if (event.key === "Enter") { event.preventDefault(); void submit(); }
          // Escape cancels only this form, not the dialog around it.
          else if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); if (!busy) close(onCancel); }
        }} />
      {error && <p id={`${id}-error`} className="cert-field-error" role="alert">{error}</p>}
    </div>
    <button type="button" disabled={busy} onClick={() => void submit()}>{t("cert.project.create")}</button>
    <button type="button" disabled={busy} onClick={() => close(onCancel)}>{t("common.cancel")}</button>
  </div>;
}

/** Sorted, duplicate-free project names. Names are compared exactly (the file system may be case-sensitive); anything the backend would refuse is left out. */
export function projectOptions(...lists: readonly (readonly (string | null | undefined)[])[]): string[] {
  const seen = new Set<string>();
  for (const list of lists) for (const name of list) if (name && isValidProjectName(name)) seen.add(name);
  return [...seen].sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }) || (a < b ? -1 : a > b ? 1 : 0));
}

/** Inner dialog: move an entry folder into a project or back to the main folder. Escape closes only this dialog. */
export function MoveDialog({ entry, baseDir, projects, onClose, onMoved, onMoveDone }: { entry: StoreEntry; baseDir: string; projects: readonly string[]; onClose(): void;
  /** UI reaction after a successful move; only called while the dialog is mounted. */
  onMoved(entry: StoreEntry): void;
  /** Data reaction after a successful move; always called, with the place the backend reports. */
  onMoveDone(entry: StoreEntry, location: MovedLocation): void }) {
  const t = useT();
  const dialog = useModal();
  const mounted = useRef(true);
  const inFlight = useRef(false);
  const [created, setCreated] = useState<string[]>([]);
  const [target, setTarget] = useState(entry.project ?? "");
  const [creating, setCreating] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);

  const run = async () => {
    if (busy || inFlight.current) return;
    if (target === (entry.project ?? "")) { setError(t("cert.project.error.samePlace")); return; }
    inFlight.current = true;
    setBusy(true); setError("");
    try {
      const newPath = await moveToProject(baseDir, entry.path, target || null);
      // The data follows the move even if the dialog is already gone; only the UI reaction needs it mounted.
      onMoveDone(entry, movedLocation(baseDir, newPath, target ? normalizeProjectName(target) : null, entry.folderName));
      if (mounted.current) onMoved(entry);
    } catch (reason: unknown) {
      if (mounted.current) setError(projectErrorText(reason, "move"));
    } finally {
      inFlight.current = false;
      if (mounted.current) setBusy(false);
    }
  };
  return <dialog ref={dialog} className="ssh-dialog cert-move-dialog" aria-modal="true" aria-labelledby="cert-move-title"
    onCancel={event => { event.preventDefault(); event.stopPropagation(); if (!busy) onClose(); }}>
    <form className="cert-section" noValidate onSubmit={event => { event.preventDefault(); void run(); }}>
      <h2 id="cert-move-title">{t("cert.project.move.title", { name: entry.domain })}</h2>
      <div className="cert-input">
        <label htmlFor="cert-move-project">{t("cert.project.label")}</label>
        <select id="cert-move-project" data-autofocus="" value={target} disabled={busy} onChange={event => { setTarget(event.target.value); setError(""); }}>
          <option value="">{t("cert.project.none")}</option>
          {projectOptions(projects, created, [entry.project]).map(name => <option key={name} value={name}>{name}</option>)}
        </select>
      </div>
      {creating
        ? <NewProjectForm baseDir={baseDir} id="cert-move-new" returnFocusId="cert-move-project" onCancel={() => setCreating(false)}
          onCreated={name => { setCreated(current => [...current, name]); setTarget(name); setCreating(false); setError(""); }} />
        : <div className="cert-row"><button type="button" disabled={busy} onClick={() => setCreating(true)}>{t("cert.project.new")}</button></div>}
      {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
      <div className="dialog-actions">
        <button type="button" disabled={busy} onClick={onClose}>{t("common.cancel")}</button>
        <button type="submit" className="cert-primary" disabled={busy} aria-busy={busy}>{t("cert.project.move.run")}</button>
      </div>
    </form>
  </dialog>;
}
