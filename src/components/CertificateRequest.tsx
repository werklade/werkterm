import { useToolDraft } from "../lib/toolDraft";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { errorText } from "../lib/backendError";
import {
  addExtraName, createLatestGuard, createRequest, DEFAULT_KEY_CHOICE, defaultProfile, emptyOrg, finishAttempt, isCountryCode, KEY_CHOICES, listProjects, localDate, matchingProfiles, pathSeparator, MAX_EXTRA_NAMES, nameProblemText, profileForProject, profileNameProblem, profileOrg,
  removeExtraName, requestDomain, requestFolderName, requestNames, setDefaultProfile, sortProfiles, validateName, type OrgForm, type ProfileChange, type RequestKind, type RequestResult,
} from "../lib/certs";
import { maxCertOrgProfiles, type CertOrgProfile } from "../lib/settings";
import { useT, type TextKey } from "../i18n";
import { NewProjectForm, projectOptions } from "./CertificateProjects";
import { CertSetupPanel, chooseCertFolder } from "./CertificateSetup";
import { PasswordField } from "./PasswordField";
import "./CertificateTool.css";

const kinds: { id: RequestKind; label: TextKey }[] = [
  { id: "single", label: "cert.req.kind.single" }, { id: "multi", label: "cert.req.kind.multi" }, { id: "wildcard", label: "cert.req.kind.wildcard" },
];
type ErrorField = "domain" | "extra" | "country" | "key" | "baseDir" | "repeat" | "organization" | "locality" | "state" | "passphrase" | "project";
const fieldIds: Record<ErrorField, string> = {
  domain: "cert-req-domain", extra: "cert-req-extra", country: "cert-req-country", key: "cert-req-key", baseDir: "cert-req-folder-change", repeat: "cert-req-repeat",
  organization: "cert-req-organization", locality: "cert-req-locality", state: "cert-req-state", passphrase: "cert-req-passphrase", project: "cert-req-project",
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

/** Key handler for a group of inputs inside a form: Enter in a text input runs `action` and never reaches the form's own submit. */
export const actOnEnter = (action: () => void) => (event: { key: string; target: unknown; preventDefault(): void }): void => {
  if (event.key !== "Enter" || (event.target as { tagName?: string } | null)?.tagName !== "INPUT") return;
  event.preventDefault();
  action();
};

/** Edits the fields, the name and the project link of one saved profile. Not a <form>: it sits inside the request form. */
function ProfileEditor({ profile, profiles, projects, onSave, onCancel }: { profile: CertOrgProfile; profiles: readonly CertOrgProfile[]; projects: readonly string[]; onSave(next: CertOrgProfile): void; onCancel(): void }) {
  const t = useT();
  const [name, setName] = useState(profile.name);
  const [fields, setFields] = useState<OrgForm>(profileOrg(profile));
  const [project, setProject] = useState(profile.project ?? "");
  const [errors, setErrors] = useState<{ name?: string; country?: string }>({});
  useEffect(() => { document.getElementById("cert-profile-edit-name")?.focus(); }, []);
  const setField = (field: keyof OrgForm, value: string) => setFields(current => ({ ...current, [field]: value }));
  const save = () => {
    const problem = profileNameProblem(name, profiles, profile.name);
    const next: { name?: string; country?: string } = {};
    if (problem) next.name = problem === "required" ? t("cert.req.profile.nameRequired") : t("cert.req.profile.duplicate");
    if (!isCountryCode(fields.country)) next.country = t("cert.req.error.country");
    if (next.name || next.country) { setErrors(next); document.getElementById(next.name ? "cert-profile-edit-name" : "cert-profile-edit-country")?.focus(); return; }
    const { project: _link, ...base } = profile;
    onSave({
      ...base, name: name.trim().slice(0, 64), organization: fields.organization.trim(), locality: fields.locality.trim(), state: fields.state.trim(), country: fields.country.trim().toUpperCase(),
      ...(project ? { project } : {}),
    });
  };
  return <fieldset className="cert-profile-editor" onKeyDown={actOnEnter(save)}>
    <legend>{t("cert.req.profile.edit")}</legend>
    <div className="cert-form-grid">
      <Input id="cert-profile-edit-name" label={t("cert.req.profile.name")} value={name} maxLength={64} error={errors.name} onChange={value => { setName(value); setErrors(({ name: _n, ...rest }) => rest); }} />
      <Input id="cert-profile-edit-organization" label={t("cert.req.org.organization")} value={fields.organization} maxLength={64} onChange={value => setField("organization", value)} />
      <Input id="cert-profile-edit-locality" label={t("cert.req.org.locality")} value={fields.locality} maxLength={64} onChange={value => setField("locality", value)} />
      <Input id="cert-profile-edit-state" label={t("cert.req.org.state")} value={fields.state} maxLength={64} onChange={value => setField("state", value)} />
      <Input id="cert-profile-edit-country" label={t("cert.req.org.country")} value={fields.country} maxLength={2} error={errors.country} onChange={value => { setField("country", value); setErrors(({ country: _c, ...rest }) => rest); }} />
      <div className="cert-input">
        <label htmlFor="cert-profile-edit-project">{t("cert.req.profile.project")}</label>
        <select id="cert-profile-edit-project" value={project} onChange={event => setProject(event.target.value)}>
          <option value="">{t("cert.project.none")}</option>
          {projectOptions(projects, [profile.project]).map(item => <option key={item} value={item}>{item}</option>)}
        </select>
      </div>
    </div>
    <div className="cert-row">
      <button type="button" onClick={save}>{t("common.save")}</button>
      <button type="button" onClick={onCancel}>{t("common.cancel")}</button>
    </div>
  </fieldset>;
}

export interface RequestSectionProps {
  /** Main folder; empty shows the setup panel instead of the form. */
  folder: string;
  /** True while the tab is shown; the project list is reloaded each time it becomes active. */
  active?: boolean;
  /** Projects known before the first load (the list is then replaced by the loaded one). */
  initialProjects?: string[];
  profiles: CertOrgProfile[];
  /** `change` tells a rename or delete, so assignments of that profile can be updated in the same step. */
  onProfilesChange(profiles: CertOrgProfile[], change?: ProfileChange): void;
  onChooseFolder(path: string): void;
  /** Copies to the clipboard and reports whether it worked. */
  onCopy(value: string): Promise<boolean>;
  onOverview(): void;
}

/** Antrag: creates folder, key and CSR in one step through the backend. */
export function RequestSection({ folder, active = true, initialProjects = [], profiles, onProfilesChange, onChooseFolder, onCopy, onOverview }: RequestSectionProps) {
  const t = useT();
  const mounted = useRef(true);
  // True once the user picked a profile by hand; from then on a project choice no longer switches the profile.
  const profileTouched = useRef(false);
  // True while the selected profile was picked by matching typed data (not by hand).
  const autoSelected = useRef(false);
  const inFlight = useRef(false);
  const focusId = useRef<string | null>(null);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const resultBox = useRef<HTMLElement>(null);
  const profileInput = useRef<HTMLInputElement>(null);
  const [kind, setKind] = useToolDraft<RequestKind>("request.kind", "single");
  const [domain, setDomain] = useToolDraft("request.domain", "");
  const [includeWww, setIncludeWww] = useToolDraft("request.includeWww", true);
  const [extraNames, setExtraNames] = useToolDraft<string[]>("request.extraNames", []);
  const [extraInput, setExtraInput] = useToolDraft("request.extraInput", "");
  const [extraInvalid, setExtraInvalid] = useState<number | null>(null);
  // The default profile is preselected when the form opens.
  const preset = defaultProfile(profiles);
  const [org, setOrg] = useToolDraft<OrgForm>("request.org", preset ? profileOrg(preset) : emptyOrg());
  const [profile, setProfile] = useToolDraft("request.profile", preset?.name ?? "");
  const [projectsGuard] = useState(createLatestGuard);
  const [projects, setProjects] = useState<string[]>(initialProjects);
  // False until a list of the current folder has arrived: a missing project is only reported against a known list.
  const [projectsKnown, setProjectsKnown] = useState(false);
  const [project, setProject] = useToolDraft("request.project", "");
  const [creatingProject, setCreatingProject] = useState(false);
  const [projectStatus, setProjectStatus] = useState("");
  const [editingProfile, setEditingProfile] = useState(false);
  const [savingProfile, setSavingProfile] = useState(false);
  const [profileName, setProfileName] = useState("");
  const [profileError, setProfileError] = useState("");
  const [profileStatus, setProfileStatus] = useState("");
  const [keyId, setKeyId] = useToolDraft("request.keyId", DEFAULT_KEY_CHOICE);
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
  // Existing projects: dropped at once when the folder changes, reloaded whenever the tab becomes active (the overview may have created some).
  // Only the newest answer counts, so a slow answer of the old folder never fills the new one's list.
  const reloadProjects = () => {
    if (!folder) return;
    const current = projectsGuard.next();
    listProjects(folder).then(list => {
      if (!mounted.current || !projectsGuard.isCurrent(current)) return;
      setProjects(list); setProjectsKnown(true);
    }).catch(() => undefined);
  };
  const reloadRef = useRef(reloadProjects);
  reloadRef.current = reloadProjects;
  const lastFolder = useRef(folder);
  useEffect(() => {
    if (lastFolder.current === folder) return;
    lastFolder.current = folder;
    projectsGuard.invalidate();
    setProjects([]); setProjectsKnown(false); setProject(""); setCreatingProject(false); setProjectStatus("");
  }, [folder]);
  useEffect(() => { if (folder && active) reloadRef.current(); }, [folder, active]);

  const clearError = (field: ErrorField) => setErrors(({ [field]: _removed, ...rest }) => rest);
  const names = requestNames(kind, domain, includeWww, extraNames);
  const domainProblem = validateName(requestDomain(kind, domain));
  const sortedProfiles = sortProfiles(profiles);
  const selectedProfile = profiles.some(item => item.name === profile) ? profile : "";
  const selectedIsDefault = !!selectedProfile && defaultProfile(profiles)?.name === selectedProfile;
  // The chosen project stays selected even if it vanished from the folder; then it is reported and submitting is blocked until another choice is made.
  const projectChoices = projectOptions(projects, [project]);
  const projectMissing = project !== "" && projectsKnown && !projects.includes(project);
  const projectError = errors.project ?? (projectMissing ? t("cert.project.error.missing") : undefined);
  const extraFull = extraNames.length >= MAX_EXTRA_NAMES;

  const addExtra = () => {
    if (extraFull || !extraInput.trim()) return;
    const problem = validateName(extraInput, true);
    if (problem) { setErrors(current => ({ ...current, extra: nameProblemText(problem) })); return; }
    setExtraNames(addExtraName(extraNames, extraInput)); setExtraInput(""); setExtraInvalid(null); clearError("extra");
    document.getElementById(fieldIds.extra)?.focus();
  };
  const applyProfile = (name: string) => {
    autoSelected.current = false;
    setProfile(name); setProfileStatus(""); setEditingProfile(false);
    const entry = profiles.find(item => item.name === name);
    if (entry) { setOrg(profileOrg(entry)); clearError("country"); }
  };
  const chooseProfile = (name: string) => { profileTouched.current = true; applyProfile(name); };
  // A project linked to a profile preselects that profile, unless the user chose a profile by hand.
  const chooseProject = (name: string) => {
    setProject(name); setProjectStatus(""); clearError("project");
    const linked = profileTouched.current ? undefined : profileForProject(profiles, name);
    if (linked) applyProfile(linked.name);
  };
  const toggleDefault = () => {
    if (!selectedProfile) return;
    onProfilesChange(setDefaultProfile(profiles, selectedIsDefault ? null : selectedProfile));
    setProfileStatus(selectedIsDefault ? t("cert.req.profile.defaultUnset") : t("cert.req.profile.defaultSet", { name: selectedProfile }));
  };
  const updateProfile = (next: CertOrgProfile) => {
    onProfilesChange(profiles.map(item => item.name === selectedProfile ? next : item), next.name !== selectedProfile ? { kind: "rename", from: selectedProfile, to: next.name } : undefined);
    autoSelected.current = false; setProfile(next.name); setOrg(profileOrg(next)); clearError("country");
    setEditingProfile(false); setProfileStatus(t("cert.req.profile.updated", { name: next.name }));
    document.getElementById("cert-req-profile")?.focus();
  };
  const startSaveProfile = () => { setProfileName(selectedProfile || org.organization.trim().slice(0, 64)); setProfileError(""); setProfileStatus(""); setSavingProfile(true); };
  const saveProfile = () => {
    const name = profileName.trim().slice(0, 64);
    if (!name) { setProfileError(t("cert.req.profile.nameRequired")); return; }
    if (!isCountryCode(org.country)) { setProfileError(t("cert.req.error.country")); return; }
    const index = profiles.findIndex(item => item.name.toLowerCase() === name.toLowerCase());
    if (index < 0 && profiles.length >= maxCertOrgProfiles) { setProfileError(t("cert.req.profile.limit", { max: maxCertOrgProfiles })); return; }
    // An existing profile keeps its default flag and project link.
    const entry: CertOrgProfile = { ...(index >= 0 ? profiles[index] : {}), name: index >= 0 ? profiles[index].name : name, organization: org.organization.trim(), locality: org.locality.trim(), state: org.state.trim(), country: org.country.trim().toUpperCase() };
    onProfilesChange(index >= 0 ? profiles.map((item, position) => position === index ? entry : item) : [...profiles, entry]);
    autoSelected.current = false; setProfile(entry.name); setSavingProfile(false); setProfileError(""); setProfileStatus(t("cert.req.profile.saved", { name: entry.name }));
    document.getElementById("cert-req-profile")?.focus();
  };
  const deleteProfile = () => {
    if (!selectedProfile) return;
    onProfilesChange(profiles.filter(item => item.name !== selectedProfile), { kind: "delete", name: selectedProfile });
    autoSelected.current = false; setProfile(""); setEditingProfile(false); setProfileStatus(t("cert.req.profile.deleted", { name: selectedProfile }));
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
    if (projectMissing) next.project = t("cert.project.error.missing");
    const first = (["domain", "project", "country", "repeat"] as const).find(field => next[field]);
    if (first) { focusId.current = fieldIds[first]; setErrors(next); return; }
    inFlight.current = true;
    setBusy(true); setErrors({}); setExtraInvalid(null); setError(""); setResult(null); setCopied(false);
    try {
      // The passphrase never outlives an attempt, successful or not.
      const outcome = await finishAttempt(() => createRequest({
        baseDir: folder, kind, domain, includeWww, extraNames, org, key: KEY_CHOICES.find(item => item.id === keyId) ?? KEY_CHOICES[0], passphrase, project: project || null,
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
  const setOrgField = (field: keyof OrgForm, value: string) => {
    const next = { ...org, [field]: value };
    setOrg(next); clearError(field);
    // Typed data that fits a profile selects it (the typed fields stay as they are), unless the user chose a profile by hand.
    // A profile selected this way is re-evaluated on every edit: another match replaces it, no match clears it again.
    if (!profileTouched.current && (selectedProfile === "" || autoSelected.current)) {
      const match = matchingProfiles(next, profiles, project)[0];
      if (match) { autoSelected.current = true; setProfile(match.name); setProfileStatus(t("cert.req.profile.autoSelected", { name: match.name })); }
      else if (autoSelected.current) { autoSelected.current = false; setProfile(""); setProfileStatus(""); }
    }
  };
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
          <div className="cert-row">
            <div className="cert-input">
              <label htmlFor={fieldIds.project}>{t("cert.project.label")}</label>
              <select id={fieldIds.project} value={project} aria-invalid={projectError ? true : undefined} aria-describedby={projectError ? "cert-req-project-error" : undefined} onChange={event => chooseProject(event.target.value)}>
                <option value="">{t("cert.project.none")}</option>
                {projectChoices.map(item => <option key={item} value={item}>{item}</option>)}
              </select>
            </div>
            <button id="cert-req-project-new-button" type="button" aria-expanded={creatingProject} aria-controls={creatingProject ? "cert-req-project-new-box" : undefined} onClick={() => setCreatingProject(value => !value)}>{t("cert.project.new")}</button>
          </div>
          {projectError && <p id="cert-req-project-error" className="cert-field-error" role="alert">{projectError}</p>}
          {projectStatus && <p className="cert-muted" role="status">{projectStatus}</p>}
          {creatingProject && <div id="cert-req-project-new-box">
            <NewProjectForm baseDir={folder} id="cert-req-project-new" returnFocusId="cert-req-project-new-button"
              onCancel={() => setCreatingProject(false)}
              onCreated={name => { setProjects(current => projectOptions(current, [name])); chooseProject(name); setCreatingProject(false); setProjectStatus(t("cert.project.created", { name })); reloadProjects(); }} />
          </div>}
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
                {sortedProfiles.map(item => <option key={item.name} value={item.name}>{item.isDefault ? t("cert.req.profile.defaultOption", { name: item.name }) : item.name}</option>)}
              </select>
            </div>
            <button type="button" onClick={startSaveProfile}>{t("cert.req.profile.save")}</button>
            <button type="button" disabled={!selectedProfile} aria-expanded={editingProfile} onClick={() => setEditingProfile(value => !value)}>{t("cert.req.profile.edit")}</button>
            <button type="button" disabled={!selectedProfile} onClick={toggleDefault}>{selectedIsDefault ? t("cert.req.profile.unsetDefault") : t("cert.req.profile.default")}</button>
            <button type="button" disabled={!selectedProfile} onClick={deleteProfile}>{t("cert.req.profile.delete")}</button>
          </div>
          {editingProfile && selectedProfile && <ProfileEditor key={selectedProfile} profile={profiles.find(item => item.name === selectedProfile)!} profiles={profiles} projects={projects} onSave={updateProfile}
            onCancel={() => { setEditingProfile(false); document.getElementById("cert-req-profile")?.focus(); }} />}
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
          <p>{t("cert.req.preview.folder", { folder: project ? `${project}${pathSeparator(folder)}${requestFolderName(kind, domain, localDate())}` : requestFolderName(kind, domain, localDate()) })}</p>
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
