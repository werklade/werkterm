import { useEffect, useRef, useState } from "react";
import { useT } from "../i18n";
import { errorText } from "../lib/backendError";
import { formatFingerprint, maxNpmConnections, newConnectionId, npmDeletePassword, npmDisconnect, npmHasPassword, npmSetPassword, validateConnection, type NpmConnection } from "../lib/npm";
import type { SavedSession } from "../lib/sessions";
import { formatTunnelEndpoint, sessionRoute } from "../lib/tunnels";
import { useModal } from "./useModal";
import "./TunnelDialog.css";

const transportLabel = { ssh: "npm.transport.ssh", https: "npm.transport.https", http: "npm.transport.http" } as const;

export function NpmConnectionEditor({ connection, sessions, hasPassword, busy, onSave, onCancel }: {
  connection: NpmConnection;
  sessions: SavedSession[];
  hasPassword: boolean;
  busy: boolean;
  onSave(connection: NpmConnection, password: string): void;
  onCancel(): void;
}) {
  const t = useT();
  const [draft, setDraft] = useState(connection);
  const [submitted, setSubmitted] = useState(false);
  const password = useRef<HTMLInputElement>(null);
  const patch = (change: Partial<NpmConnection>) => setDraft(value => ({ ...value, ...change }));
  const validation = validateConnection(draft, sessions);
  const ssh = draft.transport === "ssh";
  return <form className="cert-section" noValidate onSubmit={event => {
    event.preventDefault();
    setSubmitted(true);
    if (busy || validation || !password.current) return;
    const value = password.current.value;
    password.current.value = "";
    onSave({ ...draft, name: draft.name.trim(), email: draft.email.trim() }, value);
  }}>
    <label className="cert-input">{t("tunnel.field.name")}
      <input data-autofocus="" value={draft.name} maxLength={100} disabled={busy} onChange={event => patch({ name: event.target.value })} />
    </label>
    <fieldset className="cert-radio-group" disabled={busy}>
      <legend>{t("npm.transport")}</legend>
      {(Object.keys(transportLabel) as NpmConnection["transport"][]).map(transport => <label className="cert-check" key={transport}>
        <input type="radio" name="npm-transport" checked={draft.transport === transport} onChange={() => patch({
          transport, port: transport === "https" ? 443 : 81,
          host: transport === "ssh" ? "localhost" : ssh ? "" : draft.host,
          sessionId: transport === "ssh" ? "" : null, allowHttp: false, pinnedSha256: null,
        })} />{t(transportLabel[transport])}
      </label>)}
    </fieldset>
    {ssh && <label className="cert-input">{t("tunnel.field.session")}
      <select value={draft.sessionId ?? ""} disabled={busy} onChange={event => patch({ sessionId: event.target.value })}>
        <option value="">{t("tunnel.field.sessionPick")}</option>
        {sessions.filter(session => session.kind === "ssh").map(session => <option key={session.id} value={session.id}>{sessionRoute(session.id, sessions)}</option>)}
      </select>
    </label>}
    <fieldset className="npm-endpoint" disabled={busy}>
      <legend>{t(ssh ? "npm.endpoint.ssh" : "npm.endpoint.direct")}</legend>
      <div className="tunnel-endpoint">
        <label>{t("tunnel.field.host")}<input value={draft.host} spellCheck={false} aria-describedby={ssh ? "npm-ssh-hint" : undefined}
          onChange={event => patch({ host: event.target.value, pinnedSha256: null, allowHttp: false })} /></label>
        <span aria-hidden="true">:</span>
        <label>{t("tunnel.field.port")}<input type="number" min={1} max={65535} value={draft.port || ""}
          onChange={event => patch({ port: Number(event.target.value), pinnedSha256: null, allowHttp: false })} /></label>
      </div>
      {ssh && <p id="npm-ssh-hint" className="tunnel-hint">{t("npm.endpoint.hint")}</p>}
    </fieldset>
    {draft.transport === "http" && <div className="cert-notice cert-notice-warn npm-warning">
      <p>{t("npm.http.warning")}</p>
      <label className="cert-check"><input type="checkbox" required checked={draft.allowHttp} disabled={busy}
        onChange={event => patch({ allowHttp: event.target.checked })} />{t("npm.http.confirm")}</label>
    </div>}
    <label className="cert-input">{t("npm.email")}
      <input type="email" autoComplete="off" maxLength={254} value={draft.email} disabled={busy} onChange={event => patch({ email: event.target.value })} />
    </label>
    <label className="cert-input">{t("npm.password")}
      <input ref={password} type="password" autoComplete="off" placeholder={hasPassword ? t("npm.password.unchanged") : undefined} disabled={busy} />
    </label>
    {draft.pinnedSha256 && <div className="cert-section">
      <p className="cert-hint cert-source">{t("npm.tls.fingerprint", { fingerprint: formatFingerprint(draft.pinnedSha256) })}</p>
      <div className="cert-row"><button type="button" disabled={busy} onClick={() => patch({ pinnedSha256: null })}>{t("npm.tls.remove")}</button></div>
    </div>}
    {submitted && validation && <p role="alert" className="cert-notice cert-notice-bad">{t(validation)}</p>}
    <div className="dialog-actions">
      <button type="button" disabled={busy} onClick={onCancel}>{t("common.cancel")}</button>
      <button type="submit" className="cert-primary" disabled={busy}>{t("common.save")}</button>
    </div>
  </form>;
}

export function NpmConnections({ connections, sessions, initialId, onUpsert, onDelete, onSaved, onClose }: {
  connections: NpmConnection[];
  sessions: SavedSession[];
  initialId: string | null;
  onUpsert(connection: NpmConnection): void;
  onDelete(id: string): void;
  onSaved(id: string): void;
  onClose(): void;
}) {
  const t = useT();
  const dialog = useModal();
  const [editing, setEditing] = useState(() => connections.find(connection => connection.id === initialId) ?? null);
  const [deleting, setDeleting] = useState<NpmConnection | null>(null);
  const [passwords, setPasswords] = useState(() => new Map<string, boolean | string>());
  const [openingIds] = useState(() => connections.map(connection => connection.id));
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  useEffect(() => {
    let current = true;
    const record = (id: string, status: boolean | string) => {
      if (current) setPasswords(values => values.has(id) ? values : new Map(values).set(id, status));
    };
    queueMicrotask(() => {
      if (!current) return;
      for (const id of openingIds) {
        void npmHasPassword(id).then(
          exists => record(id, exists),
          reason => record(id, errorText(reason)),
        );
      }
    });
    return () => { current = false; };
  }, [openingIds]);

  const perform = async (operation: () => Promise<void>) => {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setError("");
    try { await operation(); }
    catch (reason) { setError(errorText(reason)); }
    finally { pending.current = false; setBusy(false); }
  };
  const cancel = () => {
    if (pending.current) return;
    if (editing) setEditing(null);
    else if (deleting) setDeleting(null);
    else onClose();
    setError("");
  };
  const add = () => {
    setError("");
    setEditing({ id: newConnectionId(), name: "", transport: "ssh", sessionId: "", host: "localhost",
      port: 81, email: "", pinnedSha256: null, allowHttp: false });
  };
  const save = (connection: NpmConnection, password: string) => {
    const previous = connections.find(item => item.id === connection.id);
    if (!password && previous && (previous.transport !== connection.transport
      || previous.host !== connection.host || previous.port !== connection.port
      || previous.sessionId !== connection.sessionId)) {
      setError(t("npm.validation.endpointPassword"));
      return;
    }
    void perform(async () => {
      try {
        if (previous) await npmDisconnect(connection.id);
        if (password) {
          await npmSetPassword(connection.id, password);
          setPasswords(values => new Map(values).set(connection.id, true));
        } else if (!previous) {
          setPasswords(values => new Map(values).set(connection.id, false));
        }
      } finally {
        password = "";
      }
      onUpsert(connection);
      onSaved(connection.id);
      setEditing(null);
    });
  };
  return <dialog ref={dialog} className="ssh-dialog npm-dialog" aria-modal="true" aria-labelledby="npm-dialog-title"
    onCancel={event => { event.preventDefault(); event.stopPropagation(); cancel(); }}>
    <div className="cert-section">
      <h2 id="npm-dialog-title">{t("npm.connections.title")}</h2>
      {editing ? <NpmConnectionEditor key={editing.id} connection={editing} sessions={sessions} hasPassword={passwords.get(editing.id) === true}
        busy={busy} onSave={save} onCancel={cancel} /> : <>
        {connections.length === 0 && <p className="cert-muted">{t("npm.connections.empty")}</p>}
        <ul className="cert-store-list">{connections.map(connection => {
          const status = passwords.get(connection.id);
          return <li key={connection.id} className="cert-card npm-connection">
            <strong>{connection.name}</strong>
            <span>{connection.transport === "ssh" ? sessionRoute(connection.sessionId ?? "", sessions)
              : t(connection.transport === "https" ? "npm.endpoint.https" : "npm.endpoint.http", { address: formatTunnelEndpoint(connection.host, connection.port) })}</span>
            <span>{connection.email}</span>
            <span className="cert-muted">{typeof status === "string" ? status : status === undefined ? t("app.loading")
              : t(status ? "npm.password.stored" : "npm.password.missing")}</span>
            <div className="cert-row">
              <button type="button" disabled={busy || !!deleting} onClick={() => setEditing(connection)}>{t("tunnel.edit")}</button>
              <button type="button" disabled={busy || !!deleting} onClick={() => setDeleting(connection)}>{t("common.delete")}</button>
            </div>
          </li>;
        })}</ul>
        {deleting && <div className="cert-section cert-notice cert-notice-warn">
          <p className="cert-hint">{t("npm.delete.confirm", { name: deleting.name })}</p>
          <div className="cert-row">
            <button type="button" disabled={busy} onClick={cancel}>{t("common.cancel")}</button>
            <button type="button" disabled={busy} onClick={() => void perform(async () => {
              await npmDeletePassword(deleting.id);
              setPasswords(values => new Map(values).set(deleting.id, false));
              onDelete(deleting.id);
              setDeleting(null);
            })}>{t("common.delete")}</button>
          </div>
        </div>}
        <div className="dialog-actions">
          <button type="button" disabled={busy} onClick={onClose}>{t("common.close")}</button>
          <button type="button" disabled={busy || !!deleting || connections.length >= maxNpmConnections} onClick={add}>{t("npm.connections.add")}</button>
        </div>
      </>}
      {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
    </div>
  </dialog>;
}
