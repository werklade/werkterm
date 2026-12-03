import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { join } from "@tauri-apps/api/path";
import { open, save } from "@tauri-apps/plugin-dialog";
import { errorText } from "../lib/backendError";
import {
  addSan, createCsr, DEFAULT_KEY_CHOICE, emptyCsrForm, generateKey, KEY_CHOICES, loadKey, MAX_SANS, removeSan, saveCsr, saveKey, saveWithOverwrite,
  type CertStart, type CsrField, type CsrForm, type CsrInfo, type CsrTarget, type KeyInfo, type SanKind, type SanRow,
} from "../lib/certs";
import { useT, type TextKey } from "../i18n";
import { PasswordField } from "./PasswordField";
import { UnencryptedKeyDialog } from "./ToolDialog";
import { useModal } from "./useModal";
import "./CertificateTool.css";

const csrFields: { field: CsrField; label: TextKey }[] = [
  { field: "common_name", label: "cert.csr.commonName" },
  { field: "organization", label: "cert.csr.organization" },
  { field: "organizational_unit", label: "cert.csr.organizationalUnit" },
  { field: "locality", label: "cert.csr.locality" },
  { field: "state", label: "cert.csr.state" },
  { field: "country", label: "cert.csr.country" },
  { field: "email", label: "cert.csr.email" },
];
const sanKinds: { kind: SanKind; label: TextKey }[] = [
  { kind: "dns", label: "cert.san.dns" }, { kind: "ip", label: "cert.san.ip" }, { kind: "email", label: "cert.san.email" },
];

function CertOverwriteDialog({ onAnswer }: { onAnswer(answer: boolean): void }) {
  const t = useT();
  const dialog = useModal();
  return <dialog ref={dialog} className="ssh-dialog" aria-modal="true" aria-labelledby="cert-overwrite-title" onCancel={event => { event.preventDefault(); onAnswer(false); }}>
    <h2 id="cert-overwrite-title">{t("cert.overwrite.title")}</h2>
    <p>{t("cert.overwrite.text")}</p>
    <div className="dialog-actions"><button autoFocus data-autofocus onClick={() => onAnswer(false)}>{t("common.cancel")}</button><button onClick={() => onAnswer(true)}>{t("keygen.overwrite.confirm")}</button></div>
  </dialog>;
}

function TextInput({ id, label, value, error, maxLength, onChange }: { id: string; label: string; value: string; error?: string; maxLength?: number; onChange(value: string): void }) {
  return <div className="cert-input">
    <label htmlFor={id}>{label}</label>
    <input id={id} value={value} maxLength={maxLength} aria-invalid={error ? true : undefined} aria-describedby={error ? `${id}-error` : undefined} onChange={event => onChange(event.target.value)} />
    {error && <p id={`${id}-error`} className="cert-field-error" role="alert">{error}</p>}
  </div>;
}

/** List editor for subject alternative names; `invalidKinds` marks rows after the backend rejected a kind. */
export function SanEditor({ rows, onChange, error, invalidKinds = [] }: { rows: SanRow[]; onChange(rows: SanRow[]): void; error?: string; invalidKinds?: SanKind[] }) {
  const t = useT();
  const [kind, setKind] = useState<SanKind>("dns");
  const [value, setValue] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const full = rows.length >= MAX_SANS;
  const add = () => { if (!value.trim() || full) return; onChange(addSan(rows, kind, value)); setValue(""); input.current?.focus(); };
  return <fieldset className="cert-sans-editor">
    <legend>{t("cert.csr.sans")}</legend>
    <div className="cert-san-add">
      <label>{t("cert.csr.sanType")}<select value={kind} disabled={full} onChange={event => setKind(event.target.value as SanKind)}>{sanKinds.map(item => <option key={item.kind} value={item.kind}>{t(item.label)}</option>)}</select></label>
      <label className="cert-san-value">{t("cert.csr.sanValue")}
        <input id="cert-san-value" ref={input} value={value} disabled={full} aria-invalid={error ? true : undefined} aria-describedby={error ? "cert-san-error" : undefined}
          onChange={event => setValue(event.target.value)} onKeyDown={event => { if (event.key === "Enter") { event.preventDefault(); add(); } }} /></label>
      <button type="button" disabled={full || !value.trim()} onClick={add}>{t("cert.csr.sanAdd")}</button>
    </div>
    {full && <p className="cert-muted" role="status">{t("cert.csr.sanLimit", { max: MAX_SANS })}</p>}
    {error && <p id="cert-san-error" className="cert-field-error" role="alert">{error}</p>}
    {rows.length === 0 ? <p className="cert-muted">{t("cert.csr.sanEmpty")}</p>
      : <ul className="cert-san-rows">{rows.map((row, index) => <li key={`${row.kind}:${row.value}`} className={invalidKinds.includes(row.kind) ? "cert-san-invalid" : undefined}>
        <span className="cert-san-kind">{t(sanKinds.find(item => item.kind === row.kind)!.label)}</span><span className="cert-san-text">{row.value}</span>
        <button type="button" className="cert-small-button" aria-label={t("cert.csr.sanRemove", { value: row.value })} onClick={() => { onChange(removeSan(rows, index)); input.current?.focus(); }}>×</button></li>)}</ul>}
  </fieldset>;
}

export function KeyAndCsrSection({ onCopy }: { onCopy(value: string): void }) {
  const t = useT();
  const mounted = useRef(true);
  const [platform, setPlatform] = useState<string | null>(null);
  const [start, setStart] = useState<CertStart | null>(null);
  const [choice, setChoice] = useState(DEFAULT_KEY_CHOICE);
  const [keyInfo, setKeyInfo] = useState<KeyInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [generating, setGenerating] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const [unlock, setUnlock] = useState<{ path: string; wrong: boolean } | null>(null);
  const [unlockPass, setUnlockPass] = useState("");
  const [unlockVisible, setUnlockVisible] = useState(false);
  const unlockInput = useRef<HTMLInputElement>(null);
  const [savePass, setSavePass] = useState("");
  const [saveRepeat, setSaveRepeat] = useState("");
  const [saveVisible, setSaveVisible] = useState(false);
  const [repeatVisible, setRepeatVisible] = useState(false);
  const [unsafeOpen, setUnsafeOpen] = useState(false);
  const unsafeAnswer = useRef<((answer: boolean) => void) | null>(null);
  const [overwriteOpen, setOverwriteOpen] = useState(false);
  const overwriteAnswer = useRef<((answer: boolean) => void) | null>(null);
  const [form, setForm] = useState<CsrForm>(emptyCsrForm);
  const [sans, setSans] = useState<SanRow[]>([]);
  const [fieldErrors, setFieldErrors] = useState<Partial<Record<CsrTarget, string>>>({});
  const focusAfterError = useRef<CsrTarget | null>(null);
  const [csrBusy, setCsrBusy] = useState(false);
  const [csr, setCsr] = useState<CsrInfo | null>(null);

  useEffect(() => {
    let disposed = false;
    let id: number | undefined;
    mounted.current = true;
    void invoke<string>("platform").then(value => { if (!disposed) setPlatform(value); }).catch(() => { if (!disposed) setError(t("keygen.platformError")); });
    void invoke<CertStart>("cert_key_begin").then(value => {
      id = value.id;
      if (disposed) { void invoke("cert_key_close", { id }).catch(() => undefined); return; }
      setStart(value);
    }).catch(() => { if (!disposed) setError(t("keygen.prepareError")); });
    return () => {
      disposed = true; mounted.current = false;
      overwriteAnswer.current?.(false); overwriteAnswer.current = null; unsafeAnswer.current?.(false); unsafeAnswer.current = null;
      if (id !== undefined) void invoke("cert_key_close", { id }).catch(() => undefined);
    };
  }, []);
  useEffect(() => { if (unlock) unlockInput.current?.focus(); }, [unlock]);
  useEffect(() => {
    const target = focusAfterError.current;
    if (!target || !fieldErrors[target]) return;
    focusAfterError.current = null;
    document.getElementById(target.startsWith("sans") ? "cert-san-value" : `cert-csr-${target}`)?.focus();
  }, [fieldErrors]);

  const keyChanged = (info: KeyInfo) => { setKeyInfo(info); setCsr(null); setFieldErrors({}); setUnlock(null); setMessage(""); setError(""); };
  const ask = (answer: typeof unsafeAnswer, show: (value: boolean) => void) => new Promise<boolean>(resolve => { answer.current = resolve; show(true); });

  const generate = async () => {
    if (!start || busy) return;
    setBusy(true); setGenerating(true); setError(""); setMessage("");
    try {
      const outcome = await generateKey(start.id, KEY_CHOICES.find(item => item.id === choice) ?? KEY_CHOICES[1]);
      if (!mounted.current) return;
      if (outcome.kind === "ok") keyChanged(outcome.info); else if (outcome.kind === "error") setError(outcome.message);
    } finally { if (mounted.current) { setBusy(false); setGenerating(false); } }
  };
  const loadFrom = async (path: string, passphrase?: string) => {
    if (!start) return;
    setBusy(true); setError(""); setMessage("");
    try {
      const outcome = await loadKey(start.id, path, passphrase);
      if (!mounted.current) return;
      setUnlockPass("");
      if (outcome.kind === "ok") keyChanged(outcome.info);
      else if (outcome.kind === "passphrase") setUnlock({ path, wrong: outcome.wrong });
      else { setUnlock(null); setError(outcome.message); }
    } finally { if (mounted.current) setBusy(false); }
  };
  const chooseKeyFile = async () => {
    if (!start || busy) return;
    try {
      const path = await open({ multiple: false, directory: false, title: t("cert.key.loadDialog"), defaultPath: start.directory });
      if (typeof path === "string" && mounted.current) await loadFrom(path);
    } catch (reason: unknown) { if (mounted.current) setError(errorText(reason)); }
  };
  const saveKeyFile = async () => {
    if (!start || !keyInfo || busy || platform === null || savePass !== saveRepeat) return;
    setBusy(true); setError(""); setMessage("");
    try {
      if (platform === "windows" && savePass === "" && !await ask(unsafeAnswer, setUnsafeOpen)) return;
      if (!mounted.current) return;
      const path = await save({ title: t("cert.key.saveDialog"), defaultPath: await join(start.directory, "private-key.pem") });
      if (!path || !mounted.current) return;
      const result = await saveWithOverwrite(overwrite => saveKey(start.id, path, savePass, overwrite), () => ask(overwriteAnswer, setOverwriteOpen));
      if (result === "saved" && mounted.current) { setMessage(t("cert.key.saved")); setSavePass(""); setSaveRepeat(""); }
    } catch (reason: unknown) { if (mounted.current) setError(errorText(reason) || t("cert.key.saveError")); }
    finally { if (mounted.current) setBusy(false); }
  };

  const setField = (field: CsrField, value: string) => {
    setForm(current => ({ ...current, [field]: value }));
    if (fieldErrors[field]) setFieldErrors(({ [field]: _removed, ...rest }) => rest);
  };
  const changeSans = (rows: SanRow[]) => { setSans(rows); setFieldErrors(({ "sans.dns": _a, "sans.ip": _b, "sans.email": _c, sans: _d, ...rest }) => rest); };
  const create = async () => {
    if (!start || !keyInfo || csrBusy) return;
    setCsrBusy(true); setError(""); setMessage(""); setFieldErrors({}); setCsr(null);
    try {
      const outcome = await createCsr(start.id, form, sans);
      if (!mounted.current) return;
      if (outcome.kind === "ok") setCsr(outcome.info);
      else if (outcome.kind === "field") { focusAfterError.current = outcome.target; setFieldErrors({ [outcome.target]: outcome.message } as Partial<Record<CsrTarget, string>>); }
      else setError(outcome.message);
    } finally { if (mounted.current) setCsrBusy(false); }
  };
  const saveCsrFile = async () => {
    if (!start || !csr || busy) return;
    setBusy(true); setError(""); setMessage("");
    try {
      const path = await save({ title: t("cert.csr.saveDialog"), defaultPath: await join(start.directory, "request.csr") });
      if (!path || !mounted.current) return;
      const result = await saveWithOverwrite(overwrite => saveCsr(start.id, path, overwrite), () => ask(overwriteAnswer, setOverwriteOpen));
      if (result === "saved" && mounted.current) setMessage(t("cert.csr.saved"));
    } catch (reason: unknown) { if (mounted.current) setError(errorText(reason) || t("cert.csr.saveError")); }
    finally { if (mounted.current) setBusy(false); }
  };

  const sanTarget = (kind: SanKind) => `sans.${kind}` as CsrTarget;
  const invalidKinds = (["dns", "ip", "email"] as const).filter(kind => fieldErrors[sanTarget(kind)]);
  const sanError = fieldErrors.sans ?? invalidKinds.map(kind => fieldErrors[sanTarget(kind)]).join(" ");
  const mismatch = savePass !== saveRepeat;
  return <div className="cert-section">
    {platform === "windows" && <p className="cert-notice cert-notice-warn" role="alert">{t("keygen.windowsWarning")}</p>}
    <section className="cert-block" aria-labelledby="cert-key-heading">
      <h3 id="cert-key-heading">{t("cert.key.heading")}</h3>
      <div className="cert-row">
        <label>{t("cert.key.type")}<select disabled={busy} value={choice} onChange={event => setChoice(event.target.value)}>{KEY_CHOICES.map(item => <option key={item.id} value={item.id}>{item.label}</option>)}</select></label>
        <button type="button" disabled={!start || busy} onClick={() => void generate()}>{generating ? t("cert.key.generating") : t("cert.key.generate")}</button>
        <button type="button" disabled={!start || busy} onClick={() => void chooseKeyFile()}>{t("cert.key.load")}</button>
      </div>
      {unlock && <form className="cert-prompt" onSubmit={event => { event.preventDefault(); if (unlockPass) void loadFrom(unlock.path, unlockPass); }}>
        <p id="cert-unlock-text" role="status">{unlock.wrong ? t("cert.key.passphraseWrong") : t("cert.key.passphraseRequired")}</p>
        <label>{t("cert.key.passphrase")}<PasswordField ref={unlockInput} disabled={busy} autoComplete="off" value={unlockPass} visible={unlockVisible} aria-invalid={unlock.wrong ? true : undefined} aria-describedby="cert-unlock-text"
          onToggle={() => setUnlockVisible(value => !value)} onChange={event => setUnlockPass(event.target.value)} /></label>
        <button type="submit" disabled={busy || !unlockPass}>{t("cert.key.unlock")}</button>
      </form>}
      {keyInfo ? <>
        <dl className="cert-fields">
          <div className="cert-field"><dt>{t("cert.key.algorithm")}</dt><dd>{keyInfo.algorithm}</dd></div>
          <div className="cert-field"><dt>{t("cert.key.bits")}</dt><dd>{t("keygen.bits", { bits: keyInfo.bits })}</dd></div>
          <div className="cert-field"><dt>{t("cert.key.encrypted")}</dt><dd>{keyInfo.encrypted ? t("cert.yes") : t("cert.no")}</dd></div>
          <div className="cert-field cert-field-wide"><dt>{t("cert.key.spki")}</dt><dd><code className="cert-mono">{keyInfo.spki_sha256}</code></dd></div>
        </dl>
        <div className="cert-row">
          <label>{t("cert.key.savePassphrase")}<PasswordField disabled={busy} autoComplete="new-password" value={savePass} visible={saveVisible} onToggle={() => setSaveVisible(value => !value)} onChange={event => setSavePass(event.target.value)} /></label>
          <label>{t("keygen.repeat")}<PasswordField disabled={busy} autoComplete="new-password" value={saveRepeat} visible={repeatVisible} aria-invalid={mismatch ? true : undefined} aria-describedby={mismatch ? "cert-save-mismatch" : undefined}
            onToggle={() => setRepeatVisible(value => !value)} onChange={event => setSaveRepeat(event.target.value)} /></label>
          <button type="button" disabled={busy || platform === null || mismatch} onClick={() => void saveKeyFile()}>{t("cert.key.save")}</button>
        </div>
        {mismatch && <p id="cert-save-mismatch" className="cert-field-error" role="alert">{t("keygen.mismatch")}</p>}
      </> : <p className="cert-muted">{t("cert.key.none")}</p>}
    </section>

    <section className="cert-block" aria-labelledby="cert-csr-heading">
      <h3 id="cert-csr-heading">{t("cert.csr.heading")}</h3>
      <div className="cert-form-grid">{csrFields.map(({ field, label }) =>
        <TextInput key={field} id={`cert-csr-${field}`} label={t(label)} value={form[field]} error={fieldErrors[field]} maxLength={field === "country" ? 2 : field === "email" ? 254 : 64} onChange={value => setField(field, value)} />)}</div>
      <SanEditor rows={sans} onChange={changeSans} error={sanError || undefined} invalidKinds={invalidKinds} />
      <div className="cert-row">
        <button type="button" className="cert-primary" disabled={!start || !keyInfo || csrBusy} onClick={() => void create()}>{csrBusy ? t("cert.csr.creating") : t("cert.csr.create")}</button>
        {!keyInfo && <span className="cert-muted">{t("cert.key.none")}</span>}
      </div>
      {csr && <div className="cert-csr-result">
        <label htmlFor="cert-csr-pem">{t("cert.csr.pem")}</label>
        <textarea id="cert-csr-pem" readOnly rows={10} value={csr.pem} spellCheck={false} />
        <div className="cert-row"><button type="button" onClick={() => onCopy(csr.pem)}>{t("app.copy")}</button><button type="button" disabled={busy} onClick={() => void saveCsrFile()}>{t("cert.csr.save")}</button></div>
      </div>}
    </section>
    {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
    {message && <p role="status">{message}</p>}
    {unsafeOpen && <UnencryptedKeyDialog onAnswer={answer => { setUnsafeOpen(false); unsafeAnswer.current?.(answer); unsafeAnswer.current = null; }} />}
    {overwriteOpen && <CertOverwriteDialog onAnswer={answer => { setOverwriteOpen(false); overwriteAnswer.current?.(answer); overwriteAnswer.current = null; }} />}
  </div>;
}
