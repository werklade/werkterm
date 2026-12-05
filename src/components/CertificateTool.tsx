import { useToolDraft } from "../lib/toolDraft";
import { useContext, useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Channel } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { writeClipboardText } from "../lib/clipboard";
import { errorText } from "../lib/backendError";
import { dropAssignmentKeys, dropProfileAssignments, fetchChain, fetchHostError, moveAssignmentKey, openCertView, parsePort, renameAssignedProfile, setProfileAssignment, sourceLabel, type CertSource, type CertView, type FetchResult, type ProfileChange } from "../lib/certs";
import { useT, type TextKey } from "../i18n";
import { CertViewResult, FetchResultView, type ProfileProps } from "./CertificateCard";
import { RequestSection } from "./CertificateRequest";
import { CertificateOverview } from "./CertificateOverview";
import { npmDisconnectAll, type NpmPromptChannel } from "../lib/npm";
import { serverDisconnectAll } from "../lib/servers";
import type { SavedSession } from "../lib/sessions";
import type { SshPrompt } from "../lib/ssh";
import { PasswordField } from "./PasswordField";
import { ModalScope } from "./useModal";
import { ToolFrame, type ToolPresentation } from "./ToolFrame";
import type { CertOrgProfile } from "../lib/settings";
import type { CertificateSettings } from "../lib/windowSync";
import "./CertificateTool.css";

type Tab = "overview" | "request" | "view" | "server";
const tabs: { id: Tab; label: TextKey }[] = [
  { id: "overview", label: "cert.tab.overview" }, { id: "request", label: "cert.tab.request" }, { id: "view", label: "cert.tab.view" }, { id: "server", label: "cert.tab.server" },
];
const certificateExtensions = ["pem", "crt", "cer", "der", "p12", "pfx", "csr", "req"];

/**
 * Certificate tool: overview of the main folder, request creation, file view, server check.
 * `source` (from the file browser) opens the view tab on that file; otherwise the overview is shown.
 */
export function CertificateTool({ source, settings, sessions = [], npmPromptChannel = () => new Channel<SshPrompt>(), onSettingsChange, requestKey, ...presentation }: {
  source?: CertSource | null;
  settings: CertificateSettings;
  sessions?: SavedSession[];
  npmPromptChannel?: NpmPromptChannel;
  onSettingsChange(update: (current: CertificateSettings) => Partial<CertificateSettings>): void;
  requestKey?: number;
} & ToolPresentation) {
  const t = useT();
  const toolActive = useContext(ModalScope);
  const initialTab: Tab = source ? "view" : "overview";
  const [tab, setTab] = useToolDraft<Tab>("tab", initialTab);
  const [viewRequest, setViewRequest] = useState<{ source: CertSource; nonce: number } | null>(null);
  const [status, setStatus] = useState("");
  const changeSettings = (patch: Partial<CertificateSettings>) => onSettingsChange(() => patch);
  // A renamed or deleted profile updates the stored choices in the same settings step (two separate updates could overwrite each other).
  const setProfiles = (certOrgProfiles: CertOrgProfile[], change?: ProfileChange) => onSettingsChange(current => ({
    certOrgProfiles,
    ...(change ? { certProfileAssignments: change.kind === "rename" ? renameAssignedProfile(current.certProfileAssignments, change.from, change.to) : dropProfileAssignments(current.certProfileAssignments, change.name) } : {}),
  }));
  const assign = (key: string, value: string | undefined) => onSettingsChange(current => ({ certProfileAssignments: setProfileAssignment(current.certProfileAssignments, key, value) }));
  const dropAssignments = (keys: string[]) => onSettingsChange(current => ({ certProfileAssignments: dropAssignmentKeys(current.certProfileAssignments, keys) }));
  const moveAssignment =(from: string, to: string) => onSettingsChange(current => ({ certProfileAssignments: moveAssignmentKey(current.certProfileAssignments, from, to) }));
  const setFolder = (certStoreFolder: string) => changeSettings({ certStoreFolder: certStoreFolder.trim() });
  // The stored value may carry spaces typed in the settings dialog; the tool always works with the trimmed path.
  const folder = settings.certStoreFolder.trim();
  const showInView = (next: CertSource) => { setViewRequest(current => ({ source: next, nonce: (current?.nonce ?? 0) + 1 })); setTab("view"); };
  const handledRequest = useRef(requestKey);
  useEffect(() => {
    if (handledRequest.current === requestKey) return;
    handledRequest.current = requestKey;
    if (source) showInView(source);
  }, [requestKey, source]);
  const mounted = useRef(true);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      clearTimeout(copyTimer.current);
      // Strict Mode immediately replays effects on the same instance.
      queueMicrotask(() => {
        if (mounted.current) return;
        void npmDisconnectAll().catch(() => undefined);
        void serverDisconnectAll().catch(() => undefined);
      });
    };
  }, []);
  const copy = async (value: string): Promise<boolean> => {
    try {
      await writeClipboardText(value);
      if (!mounted.current) return false;
      clearTimeout(copyTimer.current);
      setStatus(t("tool.copied"));
      copyTimer.current = setTimeout(() => setStatus(""), 3000);
      return true;
    } catch {
      if (!mounted.current) return false;
      clearTimeout(copyTimer.current);
      setStatus(t("clipboard.unavailable"));
      return false;
    }
  };
  const choose = (next: Tab) => setTab(next);
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (!step && event.key !== "Home" && event.key !== "End") return;
    event.preventDefault();
    const index = event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : (tabs.findIndex(item => item.id === tab) + step + tabs.length) % tabs.length;
    choose(tabs[index].id);
    document.getElementById(`cert-tab-${tabs[index].id}`)?.focus();
  };
  return <ToolFrame className="cert-tool" title={t("menu.tools.certificates")} {...presentation}>
    <div className="cert-tabs" role="tablist" aria-label={t("cert.tabs.label")} onKeyDown={onKeyDown}>
      {tabs.map(item => <button key={item.id} id={`cert-tab-${item.id}`} type="button" role="tab" aria-selected={tab === item.id} aria-controls={`cert-panel-${item.id}`} tabIndex={tab === item.id ? 0 : -1} onClick={() => choose(item.id)}>{t(item.label)}</button>)}
    </div>
    <div className="cert-body">
      <div id="cert-panel-overview" role="tabpanel" aria-labelledby="cert-tab-overview" hidden={tab !== "overview"}>
        <ModalScope.Provider value={toolActive && tab === "overview"}>
          <CertificateOverview folder={folder} active={tab === "overview"} onChooseFolder={setFolder} onView={showInView} view={settings.certOverviewView}
            onViewChange={certOverviewView => changeSettings({ certOverviewView })} onCopy={copy}
            serverConnections={settings.serverConnections}
            onServerChange={update => onSettingsChange(current => ({ serverConnections: update(current.serverConnections) }))}
            profiles={settings.certOrgProfiles} onProfilesChange={setProfiles} assignments={settings.certProfileAssignments} onAssign={assign} onAssignmentMove={moveAssignment} onAssignmentsDrop={dropAssignments}
            npmConnections={settings.npmConnections} sessions={sessions} npmPromptChannel={npmPromptChannel}
            onNpmChange={update => onSettingsChange(current => ({ npmConnections: update(current.npmConnections) }))} />
        </ModalScope.Provider>
      </div>
      <div id="cert-panel-request" role="tabpanel" aria-labelledby="cert-tab-request" hidden={tab !== "request"}>
        <RequestSection folder={folder} active={tab === "request"} profiles={settings.certOrgProfiles} onProfilesChange={setProfiles} onChooseFolder={setFolder} onCopy={copy} onOverview={() => setTab("overview")} /></div>
      <div id="cert-panel-view" role="tabpanel" aria-labelledby="cert-tab-view" hidden={tab !== "view"}><ViewSection initial={source ?? null} request={viewRequest} onCopy={copy} profiles={settings.certOrgProfiles} onProfilesChange={setProfiles} /></div>
      <div id="cert-panel-server" role="tabpanel" aria-labelledby="cert-tab-server" hidden={tab !== "server"}><ServerSection onCopy={copy} /></div>
    </div>
    {status && <p role="status">{status}</p>}
  </ToolFrame>;
}

function ViewSection({ initial, request: external, onCopy, profiles, onProfilesChange }: { initial: CertSource | null; request: { source: CertSource; nonce: number } | null; onCopy(value: string): void } & ProfileProps) {
  const t = useT();
  const mounted = useRef(true);
  const request = useRef(0);
  const passwordInput = useRef<HTMLInputElement>(null);
  const [source, setSource] = useToolDraft<CertSource | null>("view.source", initial, value => value !== null && typeof value === "object");
  const [view, setView] = useState<CertView | null>(null);
  const [error, setError] = useState("");
  const [prompt, setPrompt] = useState<{ wrong: boolean } | null>(null);
  const [password, setPassword] = useState("");
  const [visible, setVisible] = useState(false);
  const [busy, setBusy] = useState(false);

  const run = async (next: CertSource, secret?: string) => {
    const current = ++request.current;
    setBusy(true); setError(""); setSource(next);
    const outcome = await openCertView(next, secret);
    if (!mounted.current || current !== request.current) return;
    setBusy(false); setPassword("");
    setView(outcome.kind === "ok" ? outcome.view : null);
    setPrompt(outcome.kind === "password" ? { wrong: outcome.wrong } : null);
    if (outcome.kind === "error") setError(outcome.message);
  };
  useEffect(() => {
    mounted.current = true;
    if (!external && source) void run(source);
    return () => { mounted.current = false; };
  }, []);
  useEffect(() => { if (prompt) passwordInput.current?.focus(); }, [prompt]);
  // A file chosen in the overview (the first render is covered by `initial`).
  useEffect(() => { if (external) void run(external.source); }, [external?.nonce]);

  const chooseFile = async () => {
    try {
      const path = await open({ multiple: false, directory: false, title: t("cert.view.dialogTitle"), filters: [
        { name: t("cert.view.filterCerts"), extensions: certificateExtensions }, { name: t("cert.view.filterAll"), extensions: ["*"] },
      ] });
      if (typeof path === "string" && mounted.current) await run({ kind: "file", path });
    } catch (reason: unknown) { if (mounted.current) setError(errorText(reason)); }
  };
  return <div className="cert-section">
    <p className="cert-muted">{t("cert.view.hint")}</p>
    <div className="cert-row">
      <button type="button" className={prompt ? undefined : "cert-primary"} disabled={busy} onClick={() => void chooseFile()}>{t("cert.view.open")}</button>
      {source && <span className="cert-muted cert-source">{t("cert.view.source", { name: sourceLabel(source) })}</span>}
    </div>
    {prompt && source && <form className="cert-prompt" onSubmit={event => { event.preventDefault(); if (password) void run(source, password); }}>
      <p id="cert-password-text" role="status">{prompt.wrong ? t("cert.view.passwordWrong") : t("cert.view.passwordRequired")}</p>
      <label>{t("cert.view.password")}<PasswordField ref={passwordInput} disabled={busy} autoComplete="off" value={password} visible={visible} aria-invalid={prompt.wrong ? true : undefined} aria-describedby="cert-password-text"
        onToggle={() => setVisible(value => !value)} onChange={event => setPassword(event.target.value)} /></label>
      <button type="submit" className="cert-primary" disabled={busy || !password}>{t("cert.view.retry")}</button>
    </form>}
    {busy && <p role="status" className="cert-muted">{t("app.loading")}</p>}
    {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
    {view && <CertViewResult view={view} onCopy={onCopy} profiles={profiles} onProfilesChange={onProfilesChange} />}
    {!view && !busy && !error && !prompt && <p className="cert-muted">{t("cert.view.empty")}</p>}
  </div>;
}

function ServerSection({ onCopy }: { onCopy(value: string): void }) {
  const t = useT();
  const mounted = useRef(true);
  const request = useRef(0);
  const [host, setHost] = useToolDraft("server.host", "");
  const [port, setPort] = useToolDraft("server.port", "443");
  const [sni, setSni] = useToolDraft("server.sni", "");
  const [hostError, setHostError] = useState("");
  const [portError, setPortError] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [result, setResult] = useState<FetchResult | null>(null);
  // Late results of a fetch that outlived the dialog or was superseded are dropped.
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);

  const submit = async () => {
    const number = parsePort(port);
    const hostInvalid = host.trim() === "";
    setHostError(hostInvalid ? t("cert.server.hostRequired") : ""); setPortError(number === null ? t("cert.server.portInvalid") : "");
    if (hostInvalid || number === null) { document.getElementById(hostInvalid ? "cert-server-host" : "cert-server-port")?.focus(); return; }
    const current = ++request.current;
    setBusy(true); setError(""); setResult(null);
    try {
      const value = await fetchChain(host, number, sni);
      if (mounted.current && current === request.current) setResult(value);
    } catch (reason: unknown) {
      if (mounted.current && current === request.current) {
        const fieldError = fetchHostError(reason);
        if (fieldError) setHostError(fieldError);
        else setError(errorText(reason));
      }
    }
    finally { if (mounted.current && current === request.current) setBusy(false); }
  };
  return <div className="cert-section">
    <p className="cert-muted cert-hint">{t("cert.server.hint")}</p>
    <form className="cert-server-form" onSubmit={event => { event.preventDefault(); if (!busy) void submit(); }} noValidate>
      <div className="cert-input cert-input-host">
        <label htmlFor="cert-server-host">{t("cert.server.host")}</label>
        <input id="cert-server-host" value={host} spellCheck={false} autoComplete="off" aria-invalid={hostError ? true : undefined} aria-describedby={hostError ? "cert-server-host-error" : undefined} onChange={event => { setHost(event.target.value); setHostError(""); }} />
        {hostError && <p id="cert-server-host-error" className="cert-field-error" role="alert">{hostError}</p>}
      </div>
      <div className="cert-input cert-input-port">
        <label htmlFor="cert-server-port">{t("cert.server.port")}</label>
        <input id="cert-server-port" value={port} inputMode="numeric" maxLength={5} aria-invalid={portError ? true : undefined} aria-describedby={portError ? "cert-server-port-error" : undefined} onChange={event => { setPort(event.target.value); setPortError(""); }} />
        {portError && <p id="cert-server-port-error" className="cert-field-error" role="alert">{portError}</p>}
      </div>
      <div className="cert-input cert-input-sni">
        <label htmlFor="cert-server-sni">{t("cert.server.sni")}</label>
        <input id="cert-server-sni" value={sni} spellCheck={false} autoComplete="off" onChange={event => setSni(event.target.value)} />
      </div>
      <button type="submit" className="cert-primary" disabled={busy} aria-busy={busy}>{busy ? t("cert.server.fetching") : t("cert.server.fetch")}</button>
    </form>
    {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
    {result && <FetchResultView result={result} onCopy={onCopy} />}
  </div>;
}
