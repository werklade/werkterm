import { useEffect, useRef, useState, type FormEvent } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { errorText } from "../lib/backendError";
import {
  addExtraName, createRequest, DEFAULT_KEY_CHOICE, emptyOrg, finishAttempt, isCountryCode, KEY_CHOICES, localDate, MAX_EXTRA_NAMES, nameProblemText, removeExtraName,
  requestDomain, requestFolderName, requestNames, validateName, type OrgForm, type RequestKind, type RequestResult,
} from "../lib/certs";
import { maxCertOrgProfiles, type CertOrgProfile } from "../lib/settings";
import { useT, type TextKey } from "../i18n";
import { CertSetupPanel, chooseCertFolder } from "./CertificateSetup";
import { PasswordField } from "./PasswordField";
import "./CertificateTool.css";

const kinds: { id: RequestKind; label: TextKey }[] = [
  { id: "single", label: "cert.req.kind.single" }, { id: "multi", label: "cert.req.kind.multi" }, { id: "wildcard", label: "cert.req.kind.wildcard" },
];
type ErrorField = "domain" | "extra" | "country" | "key" | "baseDir" | "repeat" | "organization" | "locality" | "state" | "passphrase";
const fieldIds: Record<ErrorField, string> = {
  domain: "cert-req-domain", extra: "cert-req-extra", country: "cert-req-country", key: "cert-req-key", baseDir: "cert-req-folder-change", repeat: "cert-req-repeat",
  organization: "cert-req-organization", locality: "cert-req-locality", state: "cert-req-state", passphrase: "cert-req-passphrase",
};
type FieldErrors = Partial<Record<ErrorField, string>>;

function Input({ id, label, value, error, maxLength, hint, onChange }: { id: string; label: string; value: string; error?: string; maxLength?: number; hint?: string; onChange(value: string): void }) {
  const described = [error ? `${id}-error` : "", hint ? `${id}-hint` : ""].filter(Boolean).join(" ") || undefined;
  return <div className="cert-input">
    <label htmlFor={id}>{label}</label>
    <input id={id} value={value} maxLength={maxLength} spellCheck={false} autoComplete="off" aria-invalid={error ? true : undefined} aria-describedby={described} onChange={event => onChange(event.target.value)} />
    {hint && !error && <p id={`${id}-hint`} className="cert-muted cert-hint">{hint}</p>}
    {error && <p id={`${id}-error`} className="cert-field-error" role="alert">{error}</p>}
  </div>;
}

export interface RequestSectionProps {
  /** Main folder; empty shows the setup panel instead of the form. */
  folder: string;
  profiles: CertOrgProfile[];
  onProfilesChange(profiles: CertOrgProfile[]): void;
  onChooseFolder(path: string): void;
  /** Copies to the clipboard and reports whether it worked. */
  onCopy(value: string): Promise<boolean>;
  onOverview(): void;
}

/** Antrag: creates folder, key and CSR in one step through the backend. */
export function RequestSection({ folder, profiles, onProfilesChange, onChooseFolder, onCopy, onOverview }: RequestSectionProps) {
  const t = useT();
  const mounted = useRef(true);
  const inFlight = useRef(false);
  const focusId = useRef<string | null>(null);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const resultBox = useRef<HTMLElement>(null);
  const profileInput = useRef<HTMLInputElement>(null);
  const [kind, setKind] = useState<RequestKind>("single");
  const [domain, setDomain] = useState("");
  const [includeWww, setIncludeWww] = useState(true);
  const [extraNames, setExtraNames] = useState<string[]>([]);
  const [extraInput, setExtraInput] = useState("");
  const [extraInvalid, setExtraInvalid] = useState<number | null>(null);
  const [org, setOrg] = useState<OrgForm>(emptyOrg);
  const [profile, setProfile] = useState("");
  const [savingProfile, setSavingProfile] = useState(false);
  const [profileName, setProfileName] = useState("");
  const [profileError, setProfileError] = useState("");
  const [profileStatus, setProfileStatus] = useState("");
  const [keyId, setKeyId] = useState(DEFAULT_KEY_CHOICE);
  const [passphrase, setPassphrase] = useState("");
  const [repeat, setRepeat] = useState("");
  const [passVisible, setPassVisible] = useState(false);
  const [repeatVisible, setRepeatVisible] = useState(false);
  const [errors, setErrors] = useState<FieldErrors>({});
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<RequestResult | null>(null);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; clearTimeout(copyTimer.current); };
  }, []);
  useEffect(() => {
    const id = focusId.current;
    if (!id) return;
    focusId.current = null;
    document.getElementById(id)?.focus();
  }, [errors]);
  useEffect(() => { if (result) resultBox.current?.focus(); }, [result]);
  useEffect(() => { if (savingProfile) profileInput.current?.focus(); }, [savingProfile]);

  const clearError = (field: ErrorField) => setErrors(({ [field]: _removed, ...rest }) => rest);
  const names = requestNames(kind, domain, includeWww, extraNames);
  const domainProblem = validateName(requestDomain(kind, domain));
  const selectedProfile = profiles.some(item => item.name === profile) ? profile : "";
  const extraFull = extraNames.length >= MAX_EXTRA_NAMES;

  const addExtra = () => {
    if (extraFull || !extraInput.trim()) return;
    const problem = validateName(extraInput, true);
    if (problem) { setErrors(current => ({ ...current, extra: nameProblemText(problem) })); return; }
    setExtraNames(addExtraName(extraNames, extraInput)); setExtraInput(""); setExtraInvalid(null); clearError("extra");
    document.getElementById(fieldIds.extra)?.focus();
  };
  const chooseProfile = (name: string) => {
    setProfile(name); setProfileStatus("");
    const entry = profiles.find(item => item.name === name);
    if (entry) { setOrg({ organization: entry.organization, locality: entry.locality, state: entry.state, country: entry.country }); clearError("country"); }
  };
  const startSaveProfile = () => { setProfileName(selectedProfile || org.organization.trim().slice(0, 64)); setProfileError(""); setProfileStatus(""); setSavingProfile(true); };
  const saveProfile = () => {
    const name = profileName.trim().slice(0, 64);
    if (!name) { setProfileError(t("cert.req.profile.nameRequired")); return; }
    if (!isCountryCode(org.country)) { setProfileError(t("cert.req.error.country")); return; }
    const index = profiles.findIndex(item => item.name.toLowerCase() === name.toLowerCase());
    if (index < 0 && profiles.length >= maxCertOrgProfiles) { setProfileError(t("cert.req.profile.limit", { max: maxCertOrgProfiles })); return; }
    const entry: CertOrgProfile = { name: index >= 0 ? profiles[index].name : name, organization: org.organization.trim(), locality: org.locality.trim(), state: org.state.trim(), country: org.country.trim().toUpperCase() };
    onProfilesChange(index >= 0 ? profiles.map((item, position) => position === index ? entry : item) : [...profiles, entry]);
    setProfile(entry.name); setSavingProfile(false); setProfileError(""); setProfileStatus(t("cert.req.profile.saved", { name: entry.name }));
    document.getElementById("cert-req-profile")?.focus();
  };
  const deleteProfile = () => {
    if (!selectedProfile) return;
    onProfilesChange(profiles.filter(item => item.name !== selectedProfile));
    setProfile(""); setProfileStatus(t("cert.req.profile.deleted", { name: selectedProfile }));
    document.getElementById("cert-req-profile")?.focus();
  };
  const changeFolder = async () => {
    try {
      const path = await chooseCertFolder(t("cert.setup.dialogTitle"), folder);
      if (path && mounted.current) { clearError("baseDir"); onChooseFolder(path); }
    } catch (reason: unknown) { if (mounted.current) setError(errorText(reason)); }
  };

  const submit = async () => {
    if (busy || inFlight.current) return;
    const next: FieldErrors = {};
    const problem = validateName(requestDomain(kind, domain));
    if (problem) next.domain = nameProblemText(problem);
    if (!isCountryCode(org.country)) next.country = t("cert.req.error.country");
    if (passphrase !== repeat) next.repeat = t("keygen.mismatch");
    const first = (["domain", "country", "repeat"] as const).find(field => next[field]);
    if (first) { focusId.current = fieldIds[first]; setErrors(next); return; }
    inFlight.current = true;
    setBusy(true); setErrors({}); setExtraInvalid(null); setError(""); setResult(null); setCopied(false);
    try {
      // The passphrase never outlives an attempt, successful or not.
      const outcome = await finishAttempt(() => createRequest({
        baseDir: folder, kind, domain, includeWww, extraNames, org, key: KEY_CHOICES.find(item => item.id === keyId) ?? KEY_CHOICES[0], passphrase,
      }), () => { if (mounted.current) { setPassphrase(""); setRepeat(""); } });
      if (!mounted.current) return;
      if (outcome.kind === "ok") setResult(outcome.result);
      else if (outcome.kind === "field") {
        focusId.current = fieldIds[outcome.target];
        setExtraInvalid(outcome.target === "extra" && outcome.index !== undefined ? outcome.index : null);
        setErrors({ [outcome.target]: outcome.message } as FieldErrors);
      } else setError(outcome.message);
    } finally {
      inFlight.current = false;
      if (mounted.current) setBusy(false);
    }
  };
  const copyCsr = async () => {
    if (!result) return;
    const copiedOk = await onCopy(result.csrPem);
    if (!mounted.current || !copiedOk) return;
    clearTimeout(copyTimer.current);
    setCopied(true);
    copyTimer.current = setTimeout(() => setCopied(false), 3000);
  };
  const openFolder = () => { if (result) void revealItemInDir(result.csrPath).catch((reason: unknown) => { if (mounted.current) setError(errorText(reason)); }); };

  if (!folder) return <div className="cert-section"><CertSetupPanel onChosen={onChooseFolder} /></div>;
  const setOrgField = (field: keyof OrgForm, value: string) => { setOrg(current => ({ ...current, [field]: value })); clearError(field); };
  return <div className="cert-section">
    <div className="cert-row cert-req-folder">
      <span className="cert-muted cert-source">{t("cert.overview.folder", { path: folder })}</span>
      <button id={fieldIds.baseDir} type="button" className="cert-small-button" disabled={busy} aria-describedby={errors.baseDir ? "cert-req-folder-error" : undefined} onClick={() => void changeFolder()}>{t("cert.overview.change")}</button>
    </div>
    {errors.baseDir && <p id="cert-req-folder-error" className="cert-field-error" role="alert">{errors.baseDir}</p>}
    <form className="cert-section" noValidate onSubmit={(event: FormEvent) => { event.preventDefault(); void submit(); }}>
      <fieldset className="cert-plain" disabled={busy}>
        <section className="cert-block" aria-labelledby="cert-req-type-heading">
          <h3 id="cert-req-type-heading">{t("cert.req.type.heading")}</h3>
          <fieldset className="cert-radio-group">
            <legend>{t("cert.req.kind")}</legend>
            {kinds.map(item => <label key={item.id} className="cert-check"><input type="radio" name="cert-req-kind" value={item.id} checked={kind === item.id} onChange={() => setKind(item.id)} />{t(item.label)}</label>)}
          </fieldset>
          <Input id={fieldIds.domain} label={t("cert.req.domain")} value={domain} error={errors.domain} maxLength={253}
            hint={domainProblem === "punycode" ? t("cert.req.error.punycode") : undefined} onChange={value => { setDomain(value); clearError("domain"); }} />
          {kind === "single" && <div className="cert-input">
            <label className="cert-check"><input type="checkbox" checked={includeWww} aria-describedby="cert-req-www-hint" onChange={event => setIncludeWww(event.target.checked)} />{t("cert.req.www")}</label>
            <p id="cert-req-www-hint" className="cert-muted cert-hint">{t("cert.req.wwwHint")}</p>
          </div>}
          {kind === "wildcard" && <p className="cert-muted cert-hint">{t("cert.req.wildcardHint", { domain: requestDomain(kind, domain) || "example.com" })}</p>}
          {kind === "multi" && <fieldset className="cert-sans-editor">
            <legend>{t("cert.req.extra.legend")}</legend>
            <div className="cert-san-add">
              <label className="cert-san-value">{t("cert.req.extra.label")}
                <input id={fieldIds.extra} value={extraInput} disabled={extraFull} spellCheck={false} autoComplete="off" aria-invalid={errors.extra ? true : undefined} aria-describedby={errors.extra ? "cert-req-extra-error" : undefined}
                  onChange={event => { setExtraInput(event.target.value); clearError("extra"); }} onKeyDown={event => { if (event.key === "Enter") { event.preventDefault(); addExtra(); } }} /></label>
              <button type="button" disabled={extraFull || !extraInput.trim()} onClick={addExtra}>{t("cert.req.extra.add")}</button>
            </div>
            {extraFull && <p className="cert-muted" role="status">{t("cert.req.extra.limit", { max: MAX_EXTRA_NAMES })}</p>}
            {errors.extra && <p id="cert-req-extra-error" className="cert-field-error" role="alert">{errors.extra}</p>}
            {extraNames.length === 0 ? <p className="cert-muted">{t("cert.req.extra.empty")}</p>
              : <ul className="cert-san-rows">{extraNames.map((name, index) => <li key={name} className={index === extraInvalid ? "cert-san-invalid" : undefined}>
                <span className="cert-san-text">{name}</span>
                <button type="button" className="cert-small-button" aria-label={t("cert.req.extra.remove", { name })} onClick={() => { setExtraNames(removeExtraName(extraNames, index)); setExtraInvalid(null); document.getElementById(fieldIds.extra)?.focus(); }}>×</button></li>)}</ul>}
          </fieldset>}
        </section>

        <section className="cert-block" aria-labelledby="cert-req-org-heading">
          <h3 id="cert-req-org-heading">{t("cert.req.org.heading")}</h3>
          <p className="cert-muted cert-hint">{t("cert.req.org.hint")}</p>
          <div className="cert-row">
            <div className="cert-input">
              <label htmlFor="cert-req-profile">{t("cert.req.profile")}</label>
              <select id="cert-req-profile" value={selectedProfile} onChange={event => chooseProfile(event.target.value)}>
                <option value="">{t("cert.req.profile.none")}</option>
                {profiles.map(item => <option key={item.name} value={item.name}>{item.name}</option>)}
              </select>
            </div>
            <button type="button" onClick={startSaveProfile}>{t("cert.req.profile.save")}</button>
            <button type="button" disabled={!selectedProfile} onClick={deleteProfile}>{t("cert.req.profile.delete")}</button>
          </div>
          {savingProfile && <div className="cert-prompt">
            <div className="cert-input">
              <label htmlFor="cert-req-profile-name">{t("cert.req.profile.name")}</label>
              <input id="cert-req-profile-name" ref={profileInput} value={profileName} maxLength={64} autoComplete="off" aria-invalid={profileError ? true : undefined} aria-describedby={profileError ? "cert-req-profile-error" : undefined}
                onChange={event => { setProfileName(event.target.value); setProfileError(""); }} onKeyDown={event => { if (event.key === "Enter") { event.preventDefault(); saveProfile(); } }} />
            </div>
            <button type="button" onClick={saveProfile}>{t("common.save")}</button>
            <button type="button" onClick={() => { setSavingProfile(false); setProfileError(""); document.getElementById("cert-req-profile")?.focus(); }}>{t("common.cancel")}</button>
            {profileError && <p id="cert-req-profile-error" className="cert-field-error" role="alert">{profileError}</p>}
          </div>}
          {profileStatus && <p className="cert-muted" role="status">{profileStatus}</p>}
          <div className="cert-form-grid">
            <Input id={fieldIds.organization} label={t("cert.req.org.organization")} value={org.organization} maxLength={64} error={errors.organization} onChange={value => setOrgField("organization", value)} />
            <Input id={fieldIds.locality} label={t("cert.req.org.locality")} value={org.locality} maxLength={64} error={errors.locality} onChange={value => setOrgField("locality", value)} />
            <Input id={fieldIds.state} label={t("cert.req.org.state")} value={org.state} maxLength={64} error={errors.state} onChange={value => setOrgField("state", value)} />
            <Input id={fieldIds.country} label={t("cert.req.org.country")} value={org.country} maxLength={2} error={errors.country} onChange={value => setOrgField("country", value)} />
          </div>
        </section>

        <section className="cert-block" aria-labelledby="cert-req-key-heading">
          <h3 id="cert-req-key-heading">{t("cert.req.key.heading")}</h3>
          <div className="cert-input">
            <label htmlFor={fieldIds.key}>{t("cert.req.key")}</label>
            <select id={fieldIds.key} value={keyId} aria-invalid={errors.key ? true : undefined} aria-describedby={errors.key ? "cert-req-key-error" : undefined} onChange={event => { setKeyId(event.target.value); clearError("key"); }}>
              {KEY_CHOICES.map(item => <option key={item.id} value={item.id}>{item.recommended ? t("cert.req.key.recommended", { label: item.label }) : item.label}</option>)}
            </select>
            {errors.key && <p id="cert-req-key-error" className="cert-field-error" role="alert">{errors.key}</p>}
          </div>
          <p id="cert-req-pass-hint" className="cert-muted cert-hint">{t("cert.req.passphraseHint")}</p>
          <div className="cert-row">
            <label>{t("cert.req.passphrase")}<PasswordField id={fieldIds.passphrase} autoComplete="new-password" aria-invalid={errors.passphrase ? true : undefined} aria-describedby={errors.passphrase ? "cert-req-pass-hint cert-req-passphrase-error" : "cert-req-pass-hint"} value={passphrase} visible={passVisible} onToggle={() => setPassVisible(value => !value)} onChange={event => { setPassphrase(event.target.value); clearError("repeat"); clearError("passphrase"); }} /></label>
            <label>{t("keygen.repeat")}<PasswordField id={fieldIds.repeat} autoComplete="new-password" value={repeat} visible={repeatVisible} aria-invalid={errors.repeat ? true : undefined} aria-describedby={errors.repeat ? "cert-req-repeat-error" : undefined}
              onToggle={() => setRepeatVisible(value => !value)} onChange={event => { setRepeat(event.target.value); clearError("repeat"); }} /></label>
          </div>
          {errors.passphrase && <p id="cert-req-passphrase-error" className="cert-field-error" role="alert">{errors.passphrase}</p>}
          {errors.repeat && <p id="cert-req-repeat-error" className="cert-field-error" role="alert">{errors.repeat}</p>}
        </section>

        {names.length > 0 && <div className="cert-notice cert-notice-info cert-preview">
          <p>{t("cert.req.preview.names", { names: names.join(", ") })}</p>
          <p>{t("cert.req.preview.folder", { folder: requestFolderName(kind, domain, localDate()) })}</p>
        </div>}
        <div className="cert-row">
          <button type="submit" className="cert-primary" disabled={busy} aria-busy={busy}>{busy ? t("cert.req.creating") : t("cert.req.create")}</button>
        </div>
      </fieldset>
    </form>
    {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
    {result && <section ref={resultBox} tabIndex={-1} className="cert-block cert-req-result" aria-labelledby="cert-req-result-heading">
      <h3 id="cert-req-result-heading">{t("cert.req.result.heading")}</h3>
      <p role="status">{t("cert.req.result.done")}</p>
      <dl className="cert-fields">
        <div className="cert-field cert-field-wide"><dt>{t("cert.req.result.folder")}</dt><dd><code className="cert-mono">{result.folder}</code></dd></div>
        <div className="cert-field cert-field-wide"><dt>{t("cert.req.result.names")}</dt><dd><ul className="cert-sans">{result.names.map(name => <li key={name}>{name}</li>)}</ul></dd></div>
        <div className="cert-field"><dt>{t("cert.key.algorithm")}</dt><dd>{result.keyDescription.algorithm}</dd></div>
        <div className="cert-field"><dt>{t("cert.key.bits")}</dt><dd>{t("keygen.bits", { bits: result.keyDescription.bits })}</dd></div>
        <div className="cert-field"><dt>{t("cert.key.encrypted")}</dt><dd>{result.keyDescription.encrypted ? t("cert.yes") : t("cert.no")}</dd></div>
        <div className="cert-field cert-field-wide"><dt>{t("cert.key.spki")}</dt><dd><code className="cert-mono">{result.keyDescription.spkiSha256}</code></dd></div>
      </dl>
      <label htmlFor="cert-req-pem">{t("cert.csr.pem")}</label>
      <textarea id="cert-req-pem" readOnly rows={8} value={result.csrPem} spellCheck={false} />
      <div className="cert-row">
        <button type="button" onClick={() => void copyCsr()}>{copied ? t("cert.req.copied") : t("cert.req.copyCsr")}</button>
        <button type="button" onClick={openFolder}>{t("cert.overview.openFolder")}</button>
        <button type="button" onClick={onOverview}>{t("cert.req.toOverview")}</button>
      </div>
    </section>}
  </div>;
}
