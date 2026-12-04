import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from "react";
import { useT } from "../i18n";
import { errorText } from "../lib/backendError";
import { exportErrorText, exportPassphraseProblem, type StoreEntry } from "../lib/certs";
import { npmErrorKind, npmVersionAtLeast, type NpmCertificate, type NpmConnection, type NpmSnapshot, type NpmVersion, type NpmWriteInput } from "../lib/npm";
import { useModal } from "./useModal";

export type NpmSectionAction = { kind: "create" } | { kind: "renew" | "assign" | "delete"; certificate: NpmCertificate };
export type NpmDialogAction = NpmSectionAction | { kind: "upload"; entry: StoreEntry };
export interface NpmTarget { connection: NpmConnection; snapshot: NpmSnapshot }

export function NpmTwoFactorInput({ focus = false }: { focus?: boolean }) {
  const t = useT();
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => { if (focus) input.current?.focus(); }, [focus]);
  return <label className="cert-input">{t("npm.twoFactor.code")}
    <input ref={input} name="code" inputMode="numeric" autoComplete="one-time-code" required />
  </label>;
}

export function letsEncryptDomains(value: string): string[] | null {
  const domains = [...new Set(value.split(/[,\n]/).map(name => name.trim().toLowerCase()).filter(Boolean))];
  const label = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;
  return domains.length > 0 && domains.length <= 100 && domains.every(domain => {
    const labels = domain.split(".");
    const last = labels[labels.length - 1];
    return domain.length <= 253 && labels.every(part => label.test(part))
      && /[a-z]/.test(last) && !/^0x[\da-f]+$/.test(last);
  }) ? domains : null;
}

function certificateName(certificate: NpmCertificate) {
  return certificate.niceName || certificate.domainNames.join(", ") || `#${certificate.id}`;
}

function AssignFields({ snapshot, certificate, onSelect }: {
  snapshot: NpmSnapshot; certificate: NpmCertificate; onSelect(id: number): void;
}) {
  const t = useT();
  const hosts = snapshot.proxyHosts.filter(host => host.editable);
  if (!hosts.length) return <p>{t("npm.write.assign.noHosts")}</p>;
  const certificates = new Map(snapshot.certificates.map(item => [item.id, item]));
  return <fieldset className="npm-endpoint cert-section">
    <legend>{t("npm.write.assign.host")}</legend>
    {hosts.map(host => {
      const current = certificates.get(host.certificateId);
      const assigned = host.certificateId === certificate.id;
      const name = current ? certificateName(current)
        : host.certificateId > 0 ? t("npm.write.assign.unknown", { id: host.certificateId }) : t("npm.write.assign.none");
      return <label key={host.id} className="cert-check npm-host-option">
        <input type="radio" name="proxyHost" disabled={assigned} onChange={() => onSelect(host.id)} />
        <span>{host.domainNames.join(", ") || `#${host.id}`}<br />
          {name} · {t(host.enabled ? "npm.write.assign.enabled" : "npm.write.assign.disabled")}
          {assigned && <> · {t("npm.write.assign.current")}</>}
        </span>
      </label>;
    })}
  </fieldset>;
}

function certificateInUse(snapshot: NpmSnapshot, certificate: NpmCertificate) {
  return certificate.proxyHosts.length > 0 || snapshot.proxyHosts.some(host => host.certificateId === certificate.id);
}

function CreateFields({ version, agree, onAgree }: { version?: NpmVersion; agree: boolean; onAgree(agree: boolean): void }) {
  const t = useT();
  return <>
    <label className="cert-input">{t("npm.write.create.domains")}
      <textarea name="domains" rows={4} required data-autofocus />
    </label>
    {version && (npmVersionAtLeast(version, 2, 13)
      ? <p>{t("npm.write.create.accountEmail")}</p>
      : <label className="cert-input">{t("npm.write.create.email")}
        <input type="email" name="email" maxLength={254} required />
      </label>)}
    {version && npmVersionAtLeast(version, 2, 14) && <label className="cert-input">{t("npm.write.create.keyType")}
      <select name="keyType" defaultValue="ecdsa"><option value="ecdsa">ECDSA</option><option value="rsa">RSA</option></select>
    </label>}
    <label className="cert-check"><input type="checkbox" checked={agree} required onChange={event => onAgree(event.target.checked)} />
      {t("npm.write.create.agree")}
    </label>
    <p className="cert-muted">letsencrypt.org/repository</p>
    <p className="cert-notice cert-notice-info">{t("npm.write.create.http")}</p>
    <p>{t("npm.write.minutes")}</p>
  </>;
}

const domainSet = (names: string[]) => [...new Set(names.map(name => name.toLowerCase().replace(/\.$/, "")))].sort().join(",");

export function ReplaceCertificateField({ snapshot, names }: { snapshot: NpmSnapshot; names: string[] }) {
  const t = useT();
  const custom = snapshot.certificates.filter(item => item.provider === "other");
  const domains = domainSet(names);
  const match = custom.find(item => domains && domainSet(item.domainNames) === domains);
  return <label className="cert-input">{t("npm.write.upload.replaceCertificate")}
    <select name="replacement" defaultValue={match?.id ?? ""} required>
      <option value="" disabled>{t("npm.write.upload.chooseCertificate")}</option>
      {custom.map(item => <option key={item.id} value={item.id}>{certificateName(item)}</option>)}
    </select>
  </label>;
}

export function NpmWriteDialog({ action, targets, onClose, onWrite, onConnectionError, onUncertain, onDetachedError }: {
  action: NpmDialogAction;
  targets: NpmTarget[];
  onClose(): void;
  onWrite(connection: NpmConnection, action: NpmWriteInput, code?: string): Promise<void>;
  onConnectionError(id: string): void;
  onUncertain(id: string, error: unknown): void;
  onDetachedError(error: unknown): void;
}) {
  const t = useT();
  const id = useId();
  const dialog = useModal();
  const alive = useRef(true);
  const lock = useRef(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [needsCode, setNeedsCode] = useState(false);
  const [needsKey, setNeedsKey] = useState(false);
  const [targetId, setTargetId] = useState(targets[0]?.connection.id);
  const [replace, setReplace] = useState(false);
  const [agree, setAgree] = useState(false);
  const [hostId, setHostId] = useState<number>();
  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);

  const target = targets.find(item => item.connection.id === targetId);
  const upload = action.kind === "upload" ? action.entry : null;
  const canReplace = !!target?.snapshot.certificates.some(item => item.provider === "other");
  const replacing = replace && canReplace;
  const showKey = !!upload && (upload.key?.encrypted || needsKey);
  const title = t(`npm.write.${action.kind}.title`);
  let details: ReactNode;
  let blocked = !target;
  if (action.kind === "create") {
    blocked ||= !agree;
    details = <CreateFields version={target?.snapshot.version} agree={agree} onAgree={setAgree} />;
  } else if (action.kind === "upload") {
    const expired = !!action.entry.certificate && action.entry.certificate.notAfter <= Math.floor(Date.now() / 1000);
    blocked ||= !action.entry.certificate || expired;
    details = <>
      <label className="cert-input">{t("npm.write.upload.connection")}
        <select value={targetId} data-autofocus onChange={event => { setTargetId(event.target.value); setReplace(false); setNeedsCode(false); setError(null); }}>
          {targets.map(item => <option key={item.connection.id} value={item.connection.id}>{item.connection.name}</option>)}
        </select>
      </label>
      <label className="cert-input">{t("npm.write.upload.target")}
        <select value={replacing ? "replace" : "new"} onChange={event => setReplace(event.target.value === "replace")}>
          <option value="new">{t("npm.write.upload.new")}</option>
          <option value="replace" disabled={!canReplace}>{t("npm.write.upload.replace")}</option>
        </select>
      </label>
      {replacing && target ? <ReplaceCertificateField key={targetId} snapshot={target.snapshot} names={action.entry.certificate?.names ?? []} />
        : <label className="cert-input">{t("npm.write.upload.name")}
          <input name="niceName" defaultValue={action.entry.folderName} maxLength={100} required />
        </label>}
      {showKey && <label className="cert-input">{t("cert.export.keyPassphrase")}
        <input name="keyPassphrase" type="password" autoComplete="off" required />
      </label>}
      <p className="cert-notice cert-notice-warn">{t("npm.write.upload.warning")}</p>
      {expired && <p className="cert-field-error">{t("error.NPM_LOCAL_EXPIRED")}</p>}
    </>;
  } else {
    const { certificate } = action;
    blocked ||= action.kind === "assign" && !target?.snapshot.proxyHosts.some(host =>
      host.id === hostId && host.editable && host.certificateId !== certificate.id);
    const permissions = target?.snapshot.permissions;
    const usageIncomplete = !!permissions && !permissions.admin
      && (permissions.visibility === "user" || permissions.proxyHosts === "hidden");
    const inUse = action.kind === "delete" && !!target && !usageIncomplete && certificateInUse(target.snapshot, certificate);
    blocked ||= inUse;
    details = <>
      <p>{certificate.domainNames.join(", ") || certificateName(certificate)}</p>
      {action.kind === "renew" && <><p className="cert-notice cert-notice-info">{t("npm.write.renew.http")}</p><p>{t("npm.write.minutes")}</p></>}
      {action.kind === "assign" && target && <>
        <AssignFields snapshot={target.snapshot} certificate={certificate} onSelect={setHostId} />
        <p className="cert-notice cert-notice-info">{t("npm.write.assign.note")}</p>
      </>}
      {action.kind === "delete" && target && <>
        {usageIncomplete && <p className="cert-notice cert-notice-warn">{t("npm.write.delete.usageIncomplete")}</p>}
        {inUse ? <p className="cert-notice cert-notice-bad">{t("npm.write.delete.inUse")}</p>
          : <p>{t("npm.write.delete.note")}</p>}
      </>}
    </>;
  }

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (lock.current || blocked || !target) return;
    const form = event.currentTarget;
    const fields = new FormData(form);
    const field = (name: string) => String(fields.get(name) ?? "");
    const take = (name: string) => {
      const value = field(name);
      fields.delete(name);
      const input = form.elements.namedItem(name);
      if (input instanceof HTMLInputElement) input.value = "";
      return value;
    };
    let write: NpmWriteInput;
    if (action.kind === "create") {
      const domains = letsEncryptDomains(field("domains"));
      if (!domains) {
        setError("NPM_INVALID_DOMAINS");
        (form.elements.namedItem("domains") as HTMLTextAreaElement).focus();
        return;
      }
      const keyType = field("keyType");
      write = { kind: "create", input: {
        domains, agree,
        email: fields.has("email") ? field("email").trim() : undefined,
        keyType: keyType === "rsa" || keyType === "ecdsa" ? keyType : undefined,
      } };
    } else if (action.kind === "upload") {
      const { entry } = action;
      if (!entry.certificate) return;
      const certificateId = Number(field("replacement"));
      const niceName = field("niceName").trim();
      if (replacing && !target.snapshot.certificates.some(item => item.provider === "other" && item.id === certificateId)) return;
      if (!replacing && !niceName) {
        setError("NPM_INVALID_CERTIFICATE_NAME");
        (form.elements.namedItem("niceName") as HTMLInputElement).focus();
        return;
      }
      write = { kind: "upload", input: {
        folder: entry.path, certFile: entry.certificate.file,
        target: replacing ? { kind: "replace", certificateId } : { kind: "new", niceName },
      } };
    } else {
      const certificateId = action.certificate.id;
      if (action.kind === "assign") {
        if (hostId === undefined) return;
        write = { kind: "assign", input: { certificateId, hostId } };
      } else {
        write = { kind: action.kind, input: { certificateId } };
      }
    }
    const code = take("code").trim() || undefined;
    if (needsCode && !code) {
      (form.elements.namedItem("code") as HTMLInputElement).focus();
      return;
    }
    lock.current = true;
    let closing = false;
    setBusy(true);
    setError(null);
    try {
      if (write.kind === "upload") write.input.keyPassphrase = take("keyPassphrase") || undefined;
      await onWrite(target.connection, write, code);
      closing = true;
      if (alive.current) onClose();
    } catch (reason) {
      const { kind } = npmErrorKind(reason);
      if (kind === "writeUncertain") {
        closing = true;
        if (alive.current) onClose();
        onUncertain(target.connection.id, reason);
        return;
      }
      if (kind === "untrusted" || kind === "changed" || kind === "passwordMissing" || kind === "authFailed") {
        if (alive.current) onClose();
        onConnectionError(target.connection.id);
        return;
      }
      if (!alive.current) { onDetachedError(reason); return; }
      setError(reason);
      setNeedsCode(kind === "twoFactor");
      if (action.kind === "upload" && exportPassphraseProblem(reason)) setNeedsKey(true);
    } finally {
      if (!closing) {
        lock.current = false;
        if (alive.current) setBusy(false);
      }
    }
  };

  return <dialog ref={dialog} role="dialog" className="ssh-dialog cert-remove-dialog npm-write-dialog" aria-modal="true" aria-labelledby={id}
    onCancel={event => { event.preventDefault(); event.stopPropagation(); onClose(); }}>
    <form className="cert-section" onSubmit={event => void submit(event)}>
      <h2 id={id}>{title}</h2>
      <fieldset className="npm-write-fields cert-section" disabled={busy}>
        {details}
        {needsCode && <NpmTwoFactorInput focus={!busy} />}
      </fieldset>
      {error !== null && <p className="cert-notice cert-notice-bad" role="alert">{upload ? exportErrorText(error) : errorText(error)}</p>}
      {busy && <p className="cert-notice cert-notice-info" role="status">{t(`npm.write.${action.kind}.busy`)}</p>}
      <div className="dialog-actions">
        <button type="button" data-autofocus={action.kind === "renew" || action.kind === "delete" || undefined} onClick={onClose}>
          {t(busy ? "common.close" : "common.cancel")}
        </button>
        <button type="submit" className={action.kind === "delete" ? "cert-danger" : "cert-primary"} disabled={blocked || busy} aria-busy={busy}>
          {t(`npm.write.${action.kind}.submit`)}
        </button>
      </div>
    </form>
  </dialog>;
}
