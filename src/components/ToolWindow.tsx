import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { resolveLanguage, setLanguage, useT } from "../i18n";
import { errorText } from "../lib/backendError";
import { applyDesign, getDesign } from "../lib/designs";
import { loadSettings, type Settings } from "../lib/settings";
import { activateIconSet } from "../lib/iconSets";
import { answerHostKey, answerSecret, type SshPrompt } from "../lib/ssh";
import { isToolName, type ToolName } from "../lib/toolTabs";
import { uiScaler } from "../lib/uiScale";
import { certificateSourceEvent, listenWindowMessages, sendWindowMessage, toolLabel, toolSettingsPatch, type ToolSnapshot } from "../lib/windowSync";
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
  const [snapshot, setSnapshot] = useState<ToolSnapshot | null>(null);
  const [request, setRequest] = useState<CertificateRequest>();
  const [error, setError] = useState("");
  const [prompts, setPrompts] = useState<SshPrompt[]>([]);
  const [confirmation, setConfirmation] = useState<((accepted: boolean) => void) | null>(null);
  const pendingDock = useRef(false);
  const settings = snapshot?.settings ?? cached;
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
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
    const subscription = listenWindowMessages(label, message => {
      if (disposed) return;
      if (message.kind === "dock-failed") {
        pendingDock.current = false;
        reportError(message.error);
      }
      if (message.kind !== "snapshot" || message.revision <= revision) return;
      revision = message.revision;
      setSnapshot(message.snapshot);
    });
    void subscription.then(() => {
      if (!disposed) return sendWindowMessage(label, "main", { kind: "ready" });
    }).catch(reportError);
    return () => { disposed = true; void subscription.then(unlisten => unlisten()).catch(() => undefined); };
  }, [label]);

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

  const changeSettings = (next: Settings) => {
    const patch = toolSettingsPatch(settingsRef.current, next);
    settingsRef.current = next;
    if (Object.keys(patch).length) void sendWindowMessage(label, "main", { kind: "settings", patch }).catch(reportError);
  };
  const relocate = {
    destination: "tab" as const,
    run: () => {
      if (pendingDock.current) return;
      pendingDock.current = true;
      void sendWindowMessage(label, "main", { kind: "dock" }).catch(reason => {
        pendingDock.current = false;
        reportError(reason);
      });
    },
  };
  const promptChannel = () => {
    const channel = new Channel<SshPrompt>();
    channel.onmessage = prompt => setPrompts(current => [...current, prompt]);
    return channel;
  };
  const prompt = prompts[0];
  const answer = (value: boolean | string | null) => {
    if (!prompt) return;
    setPrompts(current => current.filter(item => item.requestId !== prompt.requestId));
    const reply = prompt.type === "hostKey"
      ? answerHostKey(prompt.requestId, value === true)
      : answerSecret(prompt.requestId, typeof value === "string" ? value : null);
    void reply.catch(reportError);
  };
  const start = async (tunnel: Tunnel) => {
    const publicBinding = !isLoopback(tunnel.bind_address);
    if (publicBinding && !await new Promise<boolean>(resolve => setConfirmation(() => resolve))) return;
    await invoke("tool_tunnel_start", { id: tunnel.id, allowPublic: publicBinding });
  };

  return <main className="tool-window">
    {tool === "certificates" ? <CertificateTool variant="page" relocate={relocate} requestKey={request?.key} source={request?.source}
      settings={settings} sessions={snapshot?.sessions} npmPromptChannel={promptChannel} onSettingsChange={changeSettings} />
      : tool === "tunnels" ? <TunnelDialog variant="page" relocate={relocate} sessions={snapshot?.sessions ?? []}
        tunnels={snapshot?.tunnels ?? []} statuses={snapshot?.tunnelStatuses ?? []} start={start}
        reload={() => sendWindowMessage(label, "main", { kind: "reload-tunnels" })} />
      : <ToolDialog variant="page" relocate={relocate} kind={tool} />}
    {error && <p className="tool-window-error" role="alert">{error}</p>}
    {confirmation && <TunnelConfirmDialog onAnswer={accepted => { setConfirmation(null); confirmation(accepted); }} />}
    {prompt?.type === "hostKey" && <HostKeyDialog key={prompt.requestId} prompt={prompt} onAnswer={answer} />}
    {prompt?.type === "secret" && <SecretDialog key={prompt.requestId} prompt={prompt} onAnswer={answer} />}
  </main>;
}
