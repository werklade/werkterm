import { useState } from "react";
import { isLinuxDesktop } from "../lib/platform";
import { errorText } from "../lib/backendError";
import { invoke } from "@tauri-apps/api/core";
import { useT } from "../i18n";
import { useModal } from "./useModal";
import type { SavedSession } from "../lib/sessions";
import { formatBytes, formatTunnelEndpoint, isLoopback, sessionRoute, statusText, tunnelPreview, validateTunnel, type Tunnel, type TunnelStatus } from "../lib/tunnels";
import "./TunnelDialog.css";
const kinds = { local: "tunnel.kind.local", remote: "tunnel.kind.remote", dynamic: "tunnel.kind.dynamic" } as const;
const explanations = { local: "tunnel.explain.local", remote: "tunnel.explain.remote", dynamic: "tunnel.explain.dynamic" } as const;
const columns = ["tunnel.col.name", "tunnel.col.type", "tunnel.col.listen", "tunnel.col.target", "tunnel.col.session", "tunnel.col.status", "tunnel.col.connections", "tunnel.col.bytes", "tunnel.col.actions"] as const;
export function TunnelDialog({ sessions, tunnels, statuses, reload, start, onClose }: { sessions: SavedSession[]; tunnels: Tunnel[]; statuses: TunnelStatus[]; reload(): Promise<void>; start(tunnel: Tunnel): Promise<void>; onClose(): void }) {
  const t = useT();
  const [deleting, setDeleting] = useState<Tunnel | null>(null);
  const dialog = useModal(); const [editing, setEditing] = useState<Tunnel | null>(null); const [error, setError] = useState(""); const [busy, setBusy] = useState(false);
  const perform = async (operation: () => Promise<unknown>) => { setBusy(true); setError(""); try { await operation(); await reload(); } catch (e) { setError(errorText(e)); } finally { setBusy(false); } };
  const patch = (values: Partial<Tunnel>) => setEditing(current => current ? { ...current, ...values } : current);
  return <dialog ref={dialog} className="ssh-dialog tunnel-dialog" aria-modal="true" aria-labelledby="tunnels-title" onCancel={e => { e.preventDefault(); onClose(); }}>
    <h2 id="tunnels-title">{t("tunnel.title")}</h2>
    <div className="tool-table-scroll"><table className="tool-table"><thead><tr>{columns.map(key => <th key={key}>{t(key)}</th>)}</tr></thead><tbody>
      {tunnels.map(tunnel => { const status = statuses.find(s => s.id === tunnel.id); const active = status && ["connecting", "running", "reconnecting"].includes(status.state);
        const address = formatTunnelEndpoint(tunnel.bind_address, status?.bound_port ?? tunnel.bind_port);
        const listen = tunnel.kind === "remote" ? t("tunnel.listen.remote", { address }) : address;
        const target = tunnel.kind === "dynamic" ? t("tunnel.target.dynamic") : formatTunnelEndpoint(tunnel.target_host, tunnel.target_port);
        const session = sessionRoute(tunnel.session_id, sessions);
        const state = statusText(status);
        return <tr key={tunnel.id}>
        <td className="tunnel-ellipsis" title={tunnel.name}>{tunnel.name}</td>
        <td>{t(kinds[tunnel.kind])}</td>
        <td className="tunnel-ellipsis" title={listen}>{listen}</td>
        <td className="tunnel-ellipsis" title={target}>{target}</td>
        <td className="tunnel-ellipsis" title={session}>{session}</td>
        <td><div className="tunnel-status">
          <span className={`tunnel-dot ${status?.state ?? "stopped"}`} aria-hidden="true" />
          <span className="tunnel-status-text" title={state}>{state}</span>
        </div></td>
        <td>{status?.connections ?? 0}</td><td>{formatBytes(status?.bytes_out ?? 0)} / {formatBytes(status?.bytes_in ?? 0)}</td>
        <td><button disabled={busy} onClick={() => void perform(() => active ? invoke("tunnel_stop", { id: tunnel.id }) : start(tunnel))}>{active ? t("tunnel.stop") : t("tunnel.start")}</button><button disabled={busy || !!active} onClick={() => { setEditing({ ...tunnel }); setError(""); }}>{t("tunnel.edit")}</button><button disabled={busy} onClick={() => setDeleting(tunnel)}>{t("common.delete")}</button></td>
      </tr>; })}
    </tbody></table>{tunnels.length === 0 && <p>{t("tunnel.empty")}</p>}</div>
    <button disabled={busy} onClick={() => setEditing({ id: "", name: "", kind: "local", session_id: sessions.find(s => s.kind === "ssh")?.id ?? "", bind_address: "127.0.0.1", bind_port: 8080, target_host: "localhost", target_port: 80, autostart: false, reconnect: false, allow_public: false })}>{t("tunnel.new")}</button>
    {deleting && <div className="tunnel-warning" role="alert"><p>{t("tunnel.deleteConfirm", { name: deleting.name })}</p><button disabled={busy} onClick={() => void perform(async () => { await invoke("tunnel_delete", { id: deleting.id }); setDeleting(null); })}>{t("tunnel.deleteConfirmButton")}</button><button disabled={busy} onClick={() => setDeleting(null)}>{t("common.cancel")}</button></div>}
    {editing && <TunnelEditor editing={editing} sessions={sessions} busy={busy} patch={patch}
      onSave={() => void perform(async () => { await invoke("tunnel_save", { tunnel: editing, publicConfirmed: editing.allow_public }); setEditing(null); })}
      onCancel={() => setEditing(null)} />}
    {error && <p role="alert">{error}</p>}<div className="dialog-actions"><button onClick={onClose}>{t("common.close")}</button></div>
  </dialog>;
}

export function TunnelEditor({ editing, sessions, busy, patch, onSave, onCancel }: {
  editing: Tunnel;
  sessions: SavedSession[];
  busy: boolean;
  patch(values: Partial<Tunnel>): void;
  onSave(): void;
  onCancel(): void;
}) {
  const t = useT();
  const validation = validateTunnel(editing, sessions);
  const remote = editing.kind === "remote";
  const privilegedPort = !remote && editing.bind_port >= 1 && editing.bind_port <= 1023 && isLinuxDesktop();
  const portHint = remote ? "tunnel-hint-listen" : privilegedPort ? "tunnel-hint-privileged-port" : undefined;
  const preview = editing.session_id ? tunnelPreview(editing, sessions) : null;

  return <form className="tunnel-editor" onSubmit={e => { e.preventDefault(); if (!validation) onSave(); }}>
    <h3>{editing.id ? t("tunnel.editTitle") : t("tunnel.new")}</h3>
    <label>{t("tunnel.field.name")}<input value={editing.name} onChange={e => patch({ name: e.target.value })} /></label>
    <label>{t("tunnel.field.type")}<select value={editing.kind} onChange={e => { const kind = e.target.value as Tunnel["kind"]; patch({ kind, target_host: kind === "dynamic" ? "" : "localhost", target_port: kind === "dynamic" ? null : 80 }); }}>{Object.entries(kinds).map(([value, key]) => <option key={value} value={value}>{t(key)}</option>)}</select></label>
    <p>{t(explanations[editing.kind])}</p>
    <label className="tunnel-session">{t("tunnel.field.session")}<select value={editing.session_id} onChange={e => patch({ session_id: e.target.value })}><option value="">{t("tunnel.field.sessionPick")}</option>{sessions.filter(s => s.kind === "ssh").map(s => <option key={s.id} value={s.id}>{sessionRoute(s.id, sessions)}</option>)}</select></label>
    <fieldset>
      <legend>{remote ? t("tunnel.group.listen.remote") : t("tunnel.group.listen.local")}</legend>
      <div className="tunnel-endpoint">
        <label>{t("tunnel.field.address")}<input aria-describedby={remote ? undefined : "tunnel-hint-listen"} value={editing.bind_address} onChange={e => patch({ bind_address: e.target.value, allow_public: false })} /></label>
        <span aria-hidden="true">:</span>
        <label>{t("tunnel.field.port")}<input aria-describedby={portHint} type="number" min={remote ? 0 : 1} max={65535} value={editing.bind_port} onChange={e => patch({ bind_port: Number(e.target.value) })} /></label>
      </div>
      {privilegedPort && <p id="tunnel-hint-privileged-port" className="tunnel-hint tunnel-hint-warning">{t("tunnel.hint.privilegedPort")}</p>}
      <p id="tunnel-hint-listen" className="tunnel-hint">{remote ? t("tunnel.hint.listen.remote") : t("tunnel.hint.listen.local")}</p>
    </fieldset>
    {editing.kind !== "dynamic" && <fieldset>
      <legend>{remote ? t("tunnel.group.target.remote") : t("tunnel.group.target.local")}</legend>
      <div className="tunnel-endpoint">
        <label>{t("tunnel.field.host")}<input aria-describedby="tunnel-hint-target" value={editing.target_host} onChange={e => patch({ target_host: e.target.value })} /></label>
        <span aria-hidden="true">:</span>
        <label>{t("tunnel.field.port")}<input type="number" min={1} max={65535} value={editing.target_port ?? ""} onChange={e => patch({ target_port: Number(e.target.value) })} /></label>
      </div>
      <p id="tunnel-hint-target" className="tunnel-hint">{remote ? t("tunnel.hint.target.remote") : t("tunnel.hint.target.local")}</p>
    </fieldset>}
    <p id="tunnel-preview" className="tunnel-preview">{preview ? t(preview.key, preview.params) : ""}</p>
    <label><input type="checkbox" checked={editing.autostart} onChange={e => patch({ autostart: e.target.checked })} />{t("tunnel.field.autostart")}</label>
    <label><input type="checkbox" checked={editing.reconnect} onChange={e => patch({ reconnect: e.target.checked })} />{t("tunnel.field.reconnect")}</label>
    {!isLoopback(editing.bind_address) && <div className="tunnel-warning" role="alert"><strong>{t("tunnel.publicWarning")}</strong><label><input type="checkbox" checked={editing.allow_public} onChange={e => patch({ allow_public: e.target.checked })} />{t("tunnel.publicConfirm")}</label></div>}
    {validation && <p role="status">{validation}</p>}<div className="dialog-actions"><button type="submit" aria-describedby="tunnel-preview" disabled={busy || !!validation}>{t("common.save")}</button><button type="button" onClick={onCancel}>{t("common.cancel")}</button></div>
  </form>;
}

export function TunnelConfirmDialog({ onAnswer }: { onAnswer(accepted: boolean): void }) {
  const t = useT();
  const dialog = useModal();
  return <dialog ref={dialog} className="ssh-dialog" aria-modal="true" aria-labelledby="tunnel-confirm-title" onCancel={e => { e.preventDefault(); onAnswer(false); }}>
    <h2 id="tunnel-confirm-title">{t("tunnel.confirm.title")}</h2><p role="alert">{t("tunnel.publicWarning")}</p>
    <div className="dialog-actions"><button onClick={() => onAnswer(false)} autoFocus>{t("common.cancel")}</button><button onClick={() => onAnswer(true)}>{t("tunnel.confirm.accept")}</button></div>
  </dialog>;
}
