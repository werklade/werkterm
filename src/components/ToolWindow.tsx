import { collectToolDraft, createToolDraft, normalizeToolDraft, ToolDraftProvider, type ToolDraft } from "../lib/toolDraft";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { resolveLanguage, setLanguage, useT } from "../i18n";
import { errorText } from "../lib/backendError";
import { applyDesign, getDesign } from "../lib/designs";
import { loadSettings } from "../lib/settings";
import { activateIconSet } from "../lib/iconSets";
import { answerHostKey, answerSecret, ownedPrompts, type HostKeyDecision, type SshPrompt } from "../lib/ssh";
import { isToolName, type ToolName } from "../lib/toolTabs";
import { uiScaler } from "../lib/uiScale";
import { listenMainMessages, rollbackToolSettings, sendToolMessage, toolLabel, toolSettingsPatch, updateToolSettings, type CertificateRequest, type CertificateSettings, type ToolSettingsPatch, type ToolSnapshot } from "../lib/windowSync";
import { isLoopback, type Tunnel } from "../lib/tunnels";
import { CertificateTool } from "./CertificateTool";
import { ToolDialog } from "./ToolDialog";
import { TunnelConfirmDialog, TunnelDialog } from "./TunnelDialog";
import { HostKeyDialog } from "./HostKeyDialog";
import { SecretDialog } from "./SecretDialog";
import { ModalScope } from "./useModal";

export function ToolWindow({ tool }: { tool: string }) {
  const t = useT();
  return isToolName(tool) ? <StandaloneTool key={tool} tool={tool} /> : <p role="alert">{t("tool.unknown")}</p>;
}

function StandaloneTool({ tool }: { tool: ToolName }) {
  const t = useT();
  const label = toolLabel(tool);
  const [cached] = useState(loadSettings);
  const [{ snapshot, pending }, setSync] = useState<{ snapshot: ToolSnapshot | null; pending: ToolSettingsPatch }>({ snapshot: null, pending: {} });
  const patchVersions = useRef(new Map<keyof ToolSettingsPatch, symbol>());
  const syncRef = useRef({ snapshot, pending });
  const updateSync = (next: typeof syncRef.current) => {
    syncRef.current = next;
    setSync(next);
  };
  const [closing, setClosing] = useState(false);
  const closingRef = useRef(false);
  const [request, setRequest] = useState<CertificateRequest>();
  const [error, setError] = useState("");
  const [prompts, setPrompts] = useState<SshPrompt[]>([]);
  const promptsRef = useRef(prompts);
  const updatePrompts = (update: (current: SshPrompt[]) => SshPrompt[]) => {
    promptsRef.current = update(promptsRef.current);
    setPrompts(promptsRef.current);
  };
  const [confirmation, setConfirmation] = useState<((accepted: boolean) => void) | null>(null);
  const pendingDock = useRef(false);
  const [docking, setDocking] = useState(false);
  const [draft, setDraftState] = useState<{ instance: ReturnType<typeof createToolDraft>; key: number }>();
  // Current draft outside render, and whether main's draft was applied (false while showing the fallback).
  const draftRef = useRef<ReturnType<typeof createToolDraft>>(undefined);
  const acknowledged = useRef(false);
  // Any user interaction in the window. Only blocks replacing the fallback; dock still follows `edited`.
  const touched = useRef(false);
  const touch = () => { touched.current = true; };
  const setDraft = (instance: ReturnType<typeof createToolDraft>) => {
    draftRef.current = instance;
    // A new key remounts the tool body, so its fields seed from the new draft.
    setDraftState(current => ({ instance, key: (current?.key ?? 0) + 1 }));
  };
  const settings = snapshot?.settings ?? cached;
  const certificateSettings = { ...(snapshot?.tool === "certificates" ? snapshot.settings : cached), ...pending };
  const title = `Werkterm – ${t(`menu.tools.${tool}`)}`;
  const reportError = (reason: unknown) => setError(errorText(reason));

  useLayoutEffect(() => { setLanguage(resolveLanguage(settings.language)); }, [settings.language]);
  useLayoutEffect(() => { applyDesign(snapshot?.design ?? getDesign(settings.design)); }, [snapshot?.design, settings.design]);
  useEffect(() => { void getCurrentWindow().setTitle(title).catch(reportError); }, [title]);
  useEffect(() => { void uiScaler.apply(settings.uiScale).catch(reportError); }, [settings.uiScale]);
  useEffect(() => { void activateIconSet(settings.iconSet).catch(reportError); }, [settings.iconSet]);

  useEffect(() => {
    let disposed = false;
    let revision = 0;
    let receivedDraft = false;
    const fallback = setTimeout(() => { if (!draftRef.current) setDraft(createToolDraft()); }, 3000);
    let retry: ReturnType<typeof setTimeout>;
    const ready = () => { void sendToolMessage({ kind: "ready" }).catch(reportError); };
    void Promise.resolve().then(async () => {
      if (disposed) return;
      await listenMainMessages(message => {
        if (disposed) return;
        if (message.kind === "certificate-source" && tool === "certificates") {
          const { request } = message;
          setRequest(previous => !previous || request.key > previous.key ? request : previous);
        }
        if (message.kind === "draft") {
          receivedDraft = true;
          clearTimeout(fallback);
          // Main keeps the transfer until "draft-applied". A late draft replaces only an untouched fallback:
          // the remount would drop state outside the draft (passwords, results, dialogs, running work).
          // Otherwise "draft-ignored" leaves the transfer to dock or close.
          const current = draftRef.current;
          if (acknowledged.current || (current && (current.edited || touched.current))) {
            if (message.draft) void sendToolMessage({ kind: "draft-ignored" }).catch(reportError);
          } else {
            acknowledged.current = true;
            const fields = normalizeToolDraft(tool, message.draft)?.fields;
            if (!current || fields) setDraft(createToolDraft(fields));
            void sendToolMessage({ kind: "draft-applied" }).catch(reportError);
          }
        }
        if (message.kind === "dock-failed") {
          pendingDock.current = false;
          setDocking(false);
          reportError(message.error);
        }
        if (message.kind === "closing" || message.kind === "reopen") {
          closingRef.current = message.kind === "closing";
          setClosing(closingRef.current);
          if (!closingRef.current) {
            patchVersions.current.clear();
            updateSync({ ...syncRef.current, pending: {} });
          }
        }
        if (message.kind !== "snapshot" || message.revision <= revision || message.snapshot.tool !== tool) return;
        revision = message.revision;
        const base = message.snapshot.tool === "certificates" ? message.snapshot.settings : cached;
        const pending = toolSettingsPatch(base, { ...base, ...syncRef.current.pending });
        updateSync({ snapshot: message.snapshot, pending });
      });
      if (!disposed) {
        ready();
        retry = setTimeout(() => { if (!receivedDraft) ready(); }, 1000);
      }
    }).catch(reportError);
    return () => { disposed = true; clearTimeout(fallback); clearTimeout(retry); };
  }, [cached, tool]);

  const changeSettings = (update: (current: CertificateSettings) => ToolSettingsPatch) => {
    if (closingRef.current) return;
    const { snapshot, pending } = syncRef.current;
    const base = snapshot?.tool === "certificates" ? snapshot.settings : cached;
    const next = updateToolSettings(base, pending, update);
    const { patch } = next;
    if (!Object.keys(patch).length) return;
    const version = Symbol();
    for (const field of Object.keys(patch) as (keyof ToolSettingsPatch)[]) patchVersions.current.set(field, version);
    updateSync({ snapshot, pending: next.pending });
    void sendToolMessage({ kind: "settings", patch }).catch(reason => {
      const current = syncRef.current;
      updateSync({ ...current, pending: rollbackToolSettings(current.pending, patchVersions.current, patch, version) });
      reportError(reason);
    });
  };
  const relocate = {
    destination: "tab" as const,
    run: () => {
      if (closingRef.current || pendingDock.current) return;
      // An untouched fallback has nothing of its own; null lets main use the pending transfer draft.
      const current = draftRef.current;
      let own: ToolDraft | null;
      try {
        own = acknowledged.current || current?.edited ? collectToolDraft(tool, current) : null;
      } catch (reason) {
        reportError(reason);
        return;
      }
      pendingDock.current = true;
      setDocking(true);
      void sendToolMessage({ kind: "dock", draft: own }).catch(reason => {
        pendingDock.current = false;
        setDocking(false);
        reportError(reason);
      });
    },
  };
  useEffect(() => {
    if (tool !== "certificates") return;
    let disposed = false;
    const subscription = listen("tunnel-prompt-closed", () => {
      const previous = new Set(promptsRef.current.map(prompt => prompt.requestId));
      void ownedPrompts().then(({ ids }) => {
        if (!disposed) updatePrompts(current => current.filter(prompt => !previous.has(prompt.requestId) || ids.includes(prompt.requestId)));
      }).catch(reportError);
    }, { target: { kind: "WebviewWindow", label } });
    void subscription.catch(reportError);
    return () => { disposed = true; void subscription.then(unlisten => unlisten()).catch(() => undefined); };
  }, [label, tool]);

  const promptChannel = () => {
    const channel = new Channel<SshPrompt>();
    channel.onmessage = prompt => updatePrompts(current => [...current, prompt]);
    return channel;
  };
  const prompt = prompts[0];
  const answer = (value: { decision: HostKeyDecision } | string | null) => {
    if (!prompt) return;
    updatePrompts(current => current.filter(item => item.requestId !== prompt.requestId));
    const reply = prompt.type === "hostKey"
      ? answerHostKey(prompt.requestId, typeof value === "object" && value ? value.decision : "reject")
      : answerSecret(prompt.requestId, typeof value === "string" ? value : null);
    void reply.catch(reportError);
  };
  const start = async (tunnel: Tunnel) => {
    if (closingRef.current) return;
    const publicBinding = !isLoopback(tunnel.bind_address);
    if (publicBinding && !await new Promise<boolean>(resolve => setConfirmation(() => resolve))) return;
    if (closingRef.current) return;
    await invoke("tool_tunnel_start", { id: tunnel.id, allowPublic: publicBinding });
  };

  return <main className="tool-window" inert={closing || docking}
    onInputCapture={touch} onChangeCapture={touch} onPointerDownCapture={touch} onKeyDownCapture={touch}>
    <ModalScope.Provider value={!closing && !docking}>
      {draft ? <ToolDraftProvider key={draft.key} instance={draft.instance}>
        {tool === "certificates" ? <CertificateTool relocate={relocate} requestKey={request?.key} source={request?.source}
          settings={certificateSettings} sessions={snapshot?.tool === "certificates" ? snapshot.sessions : undefined} npmPromptChannel={promptChannel} onSettingsChange={changeSettings} />
          : tool === "tunnels" ? <TunnelDialog relocate={relocate} sessions={snapshot?.tool === "tunnels" ? snapshot.sessions : []}
            tunnels={snapshot?.tool === "tunnels" ? snapshot.tunnels : []} statuses={snapshot?.tool === "tunnels" ? snapshot.tunnelStatuses : []} start={start}
            reload={() => sendToolMessage({ kind: "reload-tunnels" })} />
          : <ToolDialog relocate={relocate} kind={tool} />}
      </ToolDraftProvider> : <p role="status">{t("app.loading")}</p>}
      {error && <p className="tool-window-error" role="alert">{error}</p>}
      {confirmation && <TunnelConfirmDialog onAnswer={accepted => { setConfirmation(null); confirmation(accepted); }} />}
      {prompt?.type === "hostKey" && <HostKeyDialog key={prompt.requestId} prompt={prompt} onAnswer={decision => answer({ decision })} />}
      {prompt?.type === "secret" && <SecretDialog key={prompt.requestId} prompt={prompt} onAnswer={answer} />}
    </ModalScope.Provider>
  </main>;
}
