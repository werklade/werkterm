import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { resolveLanguage, setLanguage, useT } from "../i18n";
import { errorText } from "../lib/backendError";
import { applyDesign, getDesign } from "../lib/designs";
import { loadSettings } from "../lib/settings";
import { activateIconSet } from "../lib/iconSets";
import { answerHostKey, answerSecret, ownedPrompts, type SshPrompt } from "../lib/ssh";
import { isToolName, type ToolName } from "../lib/toolTabs";
import { uiScaler } from "../lib/uiScale";
import { certificateSourceEvent, listenMainMessages, sendToolMessage, toolLabel, toolSettingsPatch, updateToolSettings, type CertificateSettings, type ToolSettingsPatch, type ToolSnapshot } from "../lib/windowSync";
import type { CertSource } from "../lib/certs";
import { isLoopback, type Tunnel } from "../lib/tunnels";
import { CertificateTool } from "./CertificateTool";
import { ToolDialog } from "./ToolDialog";
import { TunnelConfirmDialog, TunnelDialog } from "./TunnelDialog";
import { HostKeyDialog } from "./HostKeyDialog";
import { SecretDialog } from "./SecretDialog";

interface CertificateRequest { source: CertSource; key: number }

export function ToolWindow({ tool }: { tool: string }) {
  const t = useT();
  return isToolName(tool) ? <StandaloneTool tool={tool} /> : <p role="alert">{t("tool.unknown")}</p>;
}

function StandaloneTool({ tool }: { tool: ToolName }) {
  const t = useT();
  const label = toolLabel(tool);
  const [cached] = useState(loadSettings);
  const [{ snapshot, pending }, setSync] = useState<{ snapshot: ToolSnapshot | null; pending: ToolSettingsPatch }>({ snapshot: null, pending: {} });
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
    const subscription = listenMainMessages(label, message => {
      if (disposed) return;
      if (message.kind === "dock-failed") {
        pendingDock.current = false;
        reportError(message.error);
      }
      if (message.kind === "closing" || message.kind === "reopen") {
        closingRef.current = message.kind === "closing";
        setClosing(closingRef.current);
        if (!closingRef.current) updateSync({ ...syncRef.current, pending: {} });
      }
      if (message.kind !== "snapshot" || message.revision <= revision || message.snapshot.tool !== tool) return;
      revision = message.revision;
      const base = message.snapshot.tool === "certificates" ? message.snapshot.settings : cached;
      const pending = toolSettingsPatch(base, { ...base, ...syncRef.current.pending });
      updateSync({ snapshot: message.snapshot, pending });
    });
    void subscription.then(() => {
      if (!disposed) return sendToolMessage({ kind: "ready" });
    }).catch(reportError);
    return () => { disposed = true; void subscription.then(unlisten => unlisten()).catch(() => undefined); };
  }, [cached, label, tool]);

  useEffect(() => {
    if (tool !== "certificates") return;
    let disposed = false;
    const apply = (next: CertificateRequest | null) => {
      if (!disposed && next) setRequest(previous => !previous || next.key > previous.key ? next : previous);
    };
    const subscription = listen<CertificateRequest>(certificateSourceEvent, event => apply(event.payload), {
      target: { kind: "WebviewWindow", label },
    });
    void subscription.then(async () => {
      if (!disposed) apply(await invoke<CertificateRequest | null>("get_certificate_source"));
    }).catch(reportError);
    return () => { disposed = true; void subscription.then(unlisten => unlisten()).catch(() => undefined); };
  }, [label, tool]);

  const changeSettings = (update: (current: CertificateSettings) => ToolSettingsPatch) => {
    if (closingRef.current) return;
    const { snapshot, pending } = syncRef.current;
    const base = snapshot?.tool === "certificates" ? snapshot.settings : cached;
    const next = updateToolSettings(base, pending, update);
    const { patch } = next;
    if (!Object.keys(patch).length) return;
    updateSync({ snapshot, pending: next.pending });
    void sendToolMessage({ kind: "settings", patch }).catch(reportError);
  };
  const relocate = {
    destination: "tab" as const,
    run: () => {
      if (closingRef.current || pendingDock.current) return;
      pendingDock.current = true;
      void sendToolMessage({ kind: "dock" }).catch(reason => {
        pendingDock.current = false;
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
  const answer = (value: boolean | string | null) => {
    if (!prompt) return;
    updatePrompts(current => current.filter(item => item.requestId !== prompt.requestId));
    const reply = prompt.type === "hostKey"
      ? answerHostKey(prompt.requestId, value === true)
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

  return <main className="tool-window" inert={closing}>
    {tool === "certificates" ? <CertificateTool relocate={relocate} requestKey={request?.key} source={request?.source}
      settings={certificateSettings} sessions={snapshot?.tool === "certificates" ? snapshot.sessions : undefined} npmPromptChannel={promptChannel} onSettingsChange={changeSettings} />
      : tool === "tunnels" ? <TunnelDialog relocate={relocate} sessions={snapshot?.tool === "tunnels" ? snapshot.sessions : []}
        tunnels={snapshot?.tool === "tunnels" ? snapshot.tunnels : []} statuses={snapshot?.tool === "tunnels" ? snapshot.tunnelStatuses : []} start={start}
        reload={() => sendToolMessage({ kind: "reload-tunnels" })} />
      : <ToolDialog relocate={relocate} kind={tool} />}
    {error && <p className="tool-window-error" role="alert">{error}</p>}
    {confirmation && <TunnelConfirmDialog onAnswer={accepted => { setConfirmation(null); confirmation(accepted); }} />}
    {prompt?.type === "hostKey" && <HostKeyDialog key={prompt.requestId} prompt={prompt} onAnswer={answer} />}
    {prompt?.type === "secret" && <SecretDialog key={prompt.requestId} prompt={prompt} onAnswer={answer} />}
  </main>;
}
