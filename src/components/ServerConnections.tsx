import { useEffect, useRef, useState } from "react";
import { useT, type TextKey } from "../i18n";
import { newConnectionId } from "../lib/npm";
import {
  defaultServerWarnDays, serverDeletePassword, serverDisconnect, serverErrorText, serverHasPassword, serverSetPassword,
  validServerFolder, validServerName, validServerPassword, validServerWarnDays, type ServerConnection,
} from "../lib/servers";
import type { SavedSession } from "../lib/sessions";
import { sessionRoute } from "../lib/tunnels";
import { useModal } from "./useModal";
import "./TunnelDialog.css";

const nestedFolders = {
  schemeFolder: "/etc/apache2/ssl.crt",
  keyFolder: "/etc/apache2/ssl.key",
  csrFolder: "/etc/apache2/ssl.csr",
} as const;
const nestedFolderFields = ["schemeFolder", "keyFolder", "csrFolder"] as const;

function ServerConnectionEditor({ connection, sessions, busy, onSave, onDeletePassword, onCancel }: {
  connection: ServerConnection;
  sessions: SavedSession[];
  busy: boolean;
  onSave(connection: ServerConnection, password: string): Promise<boolean>;
  onDeletePassword(id: string): Promise<boolean>;
  onCancel(): void;
}) {
  const t = useT();
  const [draft, setDraft] = useState(connection);
  const [store, setStore] = useState<"none" | "flat" | "nested">(
    connection.layout === "nested" ? "nested" : connection.schemeFolder ? "flat" : "none",
  );
  const [flatFolder, setFlatFolder] = useState(connection.layout === "nested" ? "" : connection.schemeFolder ?? "");
  const [certFolder, setCertFolder] = useState(connection.layout === "nested" ? connection.schemeFolder ?? "" : "");
  const [submitted, setSubmitted] = useState(false);
  const [passwordInvalid, setPasswordInvalid] = useState(false);
  const [passwordStatus, setPasswordStatus] = useState<{ sessionId: string; stored: boolean } | null>(null);
  const [lookupError, setLookupError] = useState<unknown>(null);
  const password = useRef<HTMLInputElement>(null);
  const patch = (change: Partial<ServerConnection>) => setDraft(value => ({ ...value, ...change }));
  const sshSessions = sessions.filter(session => session.kind === "ssh");
  const { id, sessionId, sudo, keyFolder, csrFolder, warnDays = defaultServerWarnDays } = draft;
  const nested = store === "nested";
  const schemeFolder = nested ? certFolder : store === "flat" ? flatFolder : "";
  const invalidFolder = [schemeFolder, ...(nested ? [keyFolder, csrFolder] : [])]
    .some(folder => folder && !validServerFolder(folder));
  const hasSession = sshSessions.some(session => session.id === sessionId);
  const stored = passwordStatus?.sessionId === sessionId && passwordStatus.stored;
  const validation: TextKey | "" = !validServerName(draft.name) ? "server.validation.name"
    : !hasSession ? "error.SERVER_CERTS_SESSION_MISSING"
      : nested && !schemeFolder ? "server.store.required"
        : invalidFolder ? "server.validation.folder"
          : !validServerWarnDays(warnDays) ? "server.validation.warnDays" : "";

  useEffect(() => {
    let current = true;
    setPasswordStatus(null);
    setLookupError(null);
    if (sudo && hasSession) queueMicrotask(() => {
      if (!current) return;
      void serverHasPassword(id, sessionId).then(
        exists => { if (current) setPasswordStatus({ sessionId, stored: exists }); },
        reason => { if (current) setLookupError(reason); },
      );
    });
    return () => { current = false; };
  }, [id, sessionId, sudo, hasSession]);

  return <form className="cert-section" noValidate onSubmit={event => {
    event.preventDefault();
    setSubmitted(true);
    if (busy || validation) return;
    // An empty field keeps the stored password; anything typed must be a valid single-line password.
    const value = sudo ? password.current?.value ?? "" : "";
    if (value && !validServerPassword(value)) { setPasswordInvalid(true); return; }
    setPasswordInvalid(false);
    void onSave({
      id, name: draft.name.trim(), sessionId, sudo, schemeFolder: schemeFolder || undefined, warnDays,
      ...(nested ? { layout: "nested", keyFolder: keyFolder || undefined, csrFolder: csrFolder || undefined } : {}),
    }, value).then(saved => {
      if (saved && password.current) password.current.value = "";
    });
  }}>
    <label className="cert-input">{t("tunnel.field.name")}
      <input data-autofocus="" value={draft.name} maxLength={200} disabled={busy} onChange={event => patch({ name: event.target.value })} />
    </label>
    <label className="cert-input">{t("tunnel.field.session")}
      <select value={hasSession ? sessionId : ""} disabled={busy} onChange={event => {
        if (password.current) password.current.value = "";
        patch({ sessionId: event.target.value });
      }}>
        <option value="">{t("tunnel.field.sessionPick")}</option>
        {sshSessions.map(session => <option key={session.id} value={session.id}>{sessionRoute(session.id, sessions)}</option>)}
      </select>
    </label>
    <label className="cert-check"><input type="checkbox" checked={sudo} disabled={busy}
      onChange={event => patch({ sudo: event.target.checked })} />{t("server.sudo.use")}</label>
    {sudo && <div className="cert-section">
      {hasSession && (lookupError !== null
        ? <p className="cert-notice cert-notice-bad" role="alert">{serverErrorText(lookupError)}</p>
        : <p className="cert-hint cert-muted" role="status">{t(passwordStatus?.sessionId !== sessionId ? "app.loading"
          : stored ? "server.password.stored" : "server.password.missing")}</p>)}
      <label className="cert-input">{t("server.password.label")}
        <input ref={password} type="password" autoComplete="new-password" aria-describedby="server-password-hint"
          aria-invalid={passwordInvalid || undefined} disabled={busy || !hasSession} onChange={() => setPasswordInvalid(false)} />
      </label>
      {passwordInvalid && <p className="cert-notice cert-notice-bad" role="alert">{t("server.password.invalid")}</p>}
      <p className="cert-hint cert-muted" id="server-password-hint">{t("server.password.hint")}</p>
      <div className="cert-row"><button type="button" disabled={busy || !stored} onClick={() => {
        if (password.current) password.current.value = "";
        void onDeletePassword(id).then(deleted => { if (deleted) setPasswordStatus({ sessionId, stored: false }); });
      }}>{t("server.password.delete")}</button></div>
    </div>}
    <label className="cert-input">{t("server.store.select")}
      <select value={store} disabled={busy} onChange={event => {
        const next = event.target.value as typeof store;
        setStore(next);
        if (next === "nested") {
          setCertFolder(certFolder || nestedFolders.schemeFolder);
          patch({ keyFolder: keyFolder || nestedFolders.keyFolder, csrFolder: csrFolder || nestedFolders.csrFolder });
        }
      }}>
        <option value="none">{t("server.store.none")}</option>
        <option value="flat">{t("server.store.flat")}</option>
        <option value="nested">{t("server.store.nested")}</option>
      </select>
    </label>
    {store === "flat" && <>
      <label className="cert-input">{t("server.schemeFolder")}
        <input value={flatFolder} placeholder={t("server.schemeFolder.placeholder")} aria-describedby="server-scheme-folder-hint"
          spellCheck={false} disabled={busy} onChange={event => setFlatFolder(event.target.value)} />
      </label>
      <p className="cert-hint cert-muted" id="server-scheme-folder-hint">{t("server.schemeFolder.hint")}</p>
    </>}
    {nested && <>
      {nestedFolderFields.map(field => <label key={field} className="cert-input">{t(`server.store.${field}`)}
        <input name={field} value={(field === "schemeFolder" ? certFolder : draft[field]) ?? ""}
          placeholder={nestedFolders[field]} required={field === "schemeFolder"} spellCheck={false} disabled={busy}
          aria-describedby={field === "schemeFolder" ? "server-nested-folder-hint" : undefined}
          onChange={event => {
            if (field === "schemeFolder") setCertFolder(event.target.value);
            else patch({ [field]: event.target.value });
          }} />
      </label>)}
      <p className="cert-hint cert-muted" id="server-nested-folder-hint">{t("server.store.periodHint")}</p>
    </>}
    <label className="cert-input">{t("server.warnDays")}
      <input type="number" min={1} max={365} value={warnDays || ""} disabled={busy}
        onChange={event => patch({ warnDays: Number(event.target.value) })} />
    </label>
    {submitted && validation && <p className="cert-notice cert-notice-bad" role="alert">{t(validation)}</p>}
    <div className="dialog-actions">
      <button type="button" disabled={busy} onClick={onCancel}>{t("common.cancel")}</button>
      <button type="submit" className="cert-primary" disabled={busy}>{t("common.save")}</button>
    </div>
  </form>;
}

export function ServerConnections({ connections, sessions, initialId, onUpsert, onDelete, onSaved, onClose }: {
  connections: ServerConnection[];
  sessions: SavedSession[];
  initialId: string | null;
  onUpsert(connection: ServerConnection): void;
  onDelete(id: string): void;
  onSaved(id: string): void;
  onClose(): void;
}) {
  const t = useT();
  const dialog = useModal();
  const [editing, setEditing] = useState(() => connections.find(connection => connection.id === initialId) ?? null);
  const [deleting, setDeleting] = useState<ServerConnection | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);

  const perform = async (operation: () => Promise<void>) => {
    if (pending.current) return false;
    pending.current = true;
    setBusy(true);
    setError("");
    try { await operation(); return true; }
    catch (reason) { setError(serverErrorText(reason)); return false; }
    finally { pending.current = false; setBusy(false); }
  };
  const cancel = () => {
    if (pending.current) return;
    if (editing) setEditing(null);
    else if (deleting) setDeleting(null);
    else onClose();
    setError("");
  };
  const save = (connection: ServerConnection, password: string) => perform(async () => {
    const previous = connections.find(item => item.id === connection.id);
    try {
      if (password) await serverSetPassword(connection.id, connection.sessionId, password);
      else if (previous) await serverDisconnect(connection.id);
    } finally {
      password = "";
    }
    // Sudo switched off: a password stored while it was on must not linger in the keyring.
    if (previous?.sudo && !connection.sudo) await serverDeletePassword(connection.id);
    onUpsert(connection);
    onSaved(connection.id);
    setEditing(null);
  });
  return <dialog ref={dialog} className="ssh-dialog npm-dialog" aria-modal="true" aria-labelledby="server-dialog-title"
    onCancel={event => { event.preventDefault(); event.stopPropagation(); cancel(); }}>
    <div className="cert-section">
      <h2 id="server-dialog-title">{t("server.connections.open")}</h2>
      {editing ? <ServerConnectionEditor key={editing.id} connection={editing} sessions={sessions} busy={busy} onSave={save} onCancel={cancel}
        onDeletePassword={id => perform(async () => {
          await serverDeletePassword(id);
          onSaved(id);
        })} /> : <>
        {connections.length === 0 && <p className="cert-muted">{t("server.connections.empty")}</p>}
        <ul className="cert-store-list">{connections.map(connection => <li key={connection.id} className="cert-card npm-connection">
          <strong>{connection.name}</strong>
          <span>{sessionRoute(connection.sessionId, sessions)}</span>
          <div className="cert-row">
            <button type="button" disabled={busy || !!deleting} onClick={() => setEditing(connection)}>{t("tunnel.edit")}</button>
            <button type="button" disabled={busy || !!deleting} onClick={() => setDeleting(connection)}>{t("common.delete")}</button>
          </div>
        </li>)}</ul>
        {deleting && <div className="cert-section cert-notice cert-notice-info">
          <p className="cert-hint">{t("server.delete.confirm", { name: deleting.name })}</p>
          <div className="cert-row">
            <button type="button" disabled={busy} onClick={cancel}>{t("common.cancel")}</button>
            <button type="button" disabled={busy} onClick={() => void perform(async () => {
              await serverDisconnect(deleting.id);
              // A locked keyring must not keep the entry alive; the error is shown as a notice.
              try { await serverDeletePassword(deleting.id); }
              catch (reason) { setError(serverErrorText(reason)); }
              onDelete(deleting.id);
              setDeleting(null);
            })}>{t("common.delete")}</button>
          </div>
        </div>}
        <div className="dialog-actions">
          <button type="button" disabled={busy} onClick={onClose}>{t("common.close")}</button>
          <button type="button" disabled={busy || !!deleting} onClick={() => {
            setError("");
            setEditing({ id: newConnectionId(), name: "", sessionId: "", sudo: false, warnDays: defaultServerWarnDays });
          }}>{t("server.connections.add")}</button>
        </div>
      </>}
      {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
    </div>
  </dialog>;
}
