import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { tp, useT } from "../i18n";
import { buildProfileFromSubject, orgSaveProblem, orgSummary, PROFILE_FIELD_MAX, resolveEntryProfile, sortProfiles, type NewProfileResult, type SubjectOrg } from "../lib/certs";
import { maxCertOrgProfiles, type CertOrgProfile } from "../lib/settings";
import { Badge } from "./CertificateCard";
import "./CertificateTool.css";

type Mode = "view" | "change" | "save";
type FocusTarget = "change" | "save" | "value";
const AUTO = "auto";
const NONE = "none";
const PROFILE_PREFIX = "profile:";

export interface ProfileFieldProps {
  /** Organisation data of the certificate or CSR; undefined or all empty means "no data". */
  subject: SubjectOrg | undefined;
  profiles: readonly CertOrgProfile[];
  onProfilesChange(profiles: CertOrgProfile[]): void;
  /** Project of the entry; a profile linked to it wins over other matches. */
  project?: string | null;
  /** Stored choice: profile name, "" = explicitly none, undefined = automatic. */
  assignment?: string;
  /** Stores a choice (same coding as `assignment`). Without it the row offers no "Ändern". */
  onAssign?(value: string | undefined): void;
  /** Shows the result only, without any button (archived entries). */
  readOnly?: boolean;
}

/** Row "Profil" of a certificate card: the matching or chosen organisation profile, a way to change it and to save the data as a new profile. Renders a `<div>` for a `<dl>`. */
export function CertificateProfileField({ subject, profiles, onProfilesChange, project, assignment, onAssign, readOnly }: ProfileFieldProps) {
  const t = useT();
  const id = useId();
  const [mode, setMode] = useState<Mode>("view");
  const [choice, setChoice] = useState(AUTO);
  const [name, setName] = useState("");
  const [error, setError] = useState("");
  const [status, setStatus] = useState("");
  const focusTarget = useRef<FocusTarget | null>(null);
  const valueBox = useRef<HTMLDivElement>(null);
  const changeButton = useRef<HTMLButtonElement>(null);
  const saveButton = useRef<HTMLButtonElement>(null);
  const select = useRef<HTMLSelectElement>(null);
  const nameInput = useRef<HTMLInputElement>(null);

  // Focus follows the mode: into the opened control, back to the opener on close, to the row when the opener is gone.
  useEffect(() => {
    if (mode === "change") select.current?.focus();
    else if (mode === "save") nameInput.current?.focus();
    else if (focusTarget.current) {
      const target = focusTarget.current === "change" ? changeButton.current : focusTarget.current === "save" ? saveButton.current : null;
      (target ?? valueBox.current)?.focus();
      focusTarget.current = null;
    }
  }, [mode]);

  const resolution = resolveEntryProfile(subject, profiles, project, assignment);
  const automatic = resolveEntryProfile(subject, profiles, project, undefined);
  const canSave = !readOnly && resolution.kind === "unmatched" && resolution.canSave;
  const canChange = !readOnly && !!onAssign && (resolution.kind !== "noData" || profiles.length > 0);

  const startChange = () => {
    setChoice(assignment === undefined ? AUTO : assignment === "" ? NONE : profiles.some(item => item.name === assignment) ? PROFILE_PREFIX + assignment : AUTO);
    setStatus(""); setMode("change");
  };
  const apply = () => {
    const value = choice === AUTO ? undefined : choice === NONE ? "" : choice.slice(PROFILE_PREFIX.length);
    onAssign?.(value);
    setStatus(value === undefined ? t("cert.profile.status.auto") : value === "" ? t("cert.profile.status.none") : t("cert.profile.status.assigned", { name: value }));
    focusTarget.current = "change"; setMode("view");
  };
  const startSave = () => { setName((subject?.organization ?? "").trim().slice(0, 64)); setError(""); setStatus(""); setMode("save"); };
  const problemText = (result: Extract<NewProfileResult, { ok: false }>) =>
    result.problem === "required" ? t("cert.req.profile.nameRequired") : result.problem === "duplicate" ? t("cert.req.profile.duplicate")
      : result.problem === "country" ? t("cert.req.error.country") : result.problem === "length" ? t("cert.profile.tooLong", { max: PROFILE_FIELD_MAX })
        : t("cert.req.profile.limit", { max: maxCertOrgProfiles });
  const save = () => {
    if (!subject) return;
    const result = buildProfileFromSubject(name, subject, profiles, maxCertOrgProfiles);
    if (!result.ok) { setError(problemText(result)); nameInput.current?.focus(); return; }
    onProfilesChange([...profiles, result.profile]);
    setStatus(t("cert.req.profile.saved", { name: result.profile.name }));
    // The save button disappears once the new profile matches, so the row itself takes the focus.
    focusTarget.current = "value"; setMode("view");
  };
  const cancel = () => { focusTarget.current = mode === "save" ? "save" : "change"; setError(""); setMode("view"); };
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (mode === "view") return;
    if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); cancel(); }
    else if (event.key === "Enter" && mode === "save" && (event.target as HTMLElement).tagName === "INPUT") { event.preventDefault(); save(); }
  };

  // Data that cannot become a profile as it is: no button, but the reason.
  const saveProblem = !readOnly && mode === "view" && resolution.kind === "unmatched" && !resolution.canSave && subject ? orgSaveProblem(subject) : null;
  const hint = saveProblem === "country" ? t("cert.req.error.country") : saveProblem === "length" ? t("cert.profile.tooLong", { max: PROFILE_FIELD_MAX }) : "";
  const label = resolution.kind === "auto" || resolution.kind === "manual" ? resolution.profile.name
    : resolution.kind === "manualNone" ? t("cert.req.profile.none") : resolution.kind === "unmatched" ? t("cert.profile.unmatched") : "–";
  return <div className="cert-field cert-field-wide">
    <dt>{t("cert.req.profile")}</dt>
    <dd>
      <div ref={valueBox} tabIndex={-1} className="cert-profile-box" onKeyDown={onKeyDown}>
        {mode === "change" && <div className="cert-profile-value">
          <select ref={select} aria-label={t("cert.req.profile")} value={choice} onChange={event => setChoice(event.target.value)}>
            <option value={AUTO}>{automatic.kind === "auto" ? t("cert.profile.optionAuto", { name: automatic.profile.name }) : t("cert.profile.optionAutoNone")}</option>
            {sortProfiles(profiles).map(item => <option key={item.name} value={PROFILE_PREFIX + item.name}>{item.name}</option>)}
            <option value={NONE}>{t("cert.req.profile.none")}</option>
          </select>
          <button type="button" className="cert-small-button" onClick={apply}>{t("cert.profile.apply")}</button>
          <button type="button" className="cert-small-button" onClick={cancel}>{t("common.cancel")}</button>
        </div>}
        {mode === "save" && <fieldset className="cert-profile-editor">
          <legend>{t("cert.profile.saveAs")}</legend>
          <div className="cert-input">
            <label htmlFor={`${id}-name`}>{t("cert.req.profile.name")}</label>
            <input id={`${id}-name`} ref={nameInput} value={name} maxLength={64} autoComplete="off" aria-invalid={error ? true : undefined} aria-describedby={error ? `${id}-error` : undefined}
              onChange={event => { setName(event.target.value); setError(""); }} />
            {error && <p id={`${id}-error`} className="cert-field-error" role="alert">{error}</p>}
          </div>
          <p className="cert-muted cert-hint cert-profile-summary">{t("cert.profile.summary", { values: orgSummary(subject) })}</p>
          <div className="cert-row">
            <button type="button" onClick={save}>{t("common.save")}</button>
            <button type="button" onClick={cancel}>{t("common.cancel")}</button>
          </div>
        </fieldset>}
        {mode === "view" && <div className="cert-profile-value">
          <span className="cert-profile-name">{label}</span>
          {resolution.kind === "auto" && <Badge tone="neutral">{t("cert.profile.auto")}</Badge>}
          {resolution.kind === "auto" && resolution.more > 0 && <span className="cert-muted">{tp("cert.profile.more", resolution.more)}</span>}
          {canSave && <button ref={saveButton} type="button" className="cert-small-button" onClick={startSave}>{t("cert.profile.saveAs")}</button>}
          {canChange && <button ref={changeButton} type="button" className="cert-small-button" aria-label={t("cert.profile.changeLabel")} onClick={startChange}>{t("cert.profile.change")}</button>}
        </div>}
        {hint && <p className="cert-muted cert-hint">{hint}</p>}
        {/* Always present (empty without a message), so screen readers announce the text when it appears. */}
        <p className="cert-muted cert-hint" role="status">{status}</p>
      </div>
    </dd>
  </div>;
}
