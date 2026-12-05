import type { ToolDraft } from "./toolDraft";
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { CertSource } from "./certs";
import type { Design } from "./designs";
import { normalizeSettings, type Settings } from "./settings";
import type { SavedSession } from "./sessions";
import type { ToolName } from "./toolTabs";
import type { Tunnel, TunnelStatus } from "./tunnels";

export type ToolLabel = `tool-${ToolName}`;
export const toolLabel = (tool: ToolName): ToolLabel => `tool-${tool}`;
export interface CertificateRequest { source: CertSource; key: number }

type AppearanceSettings = Pick<Settings, "design" | "language" | "uiScale" | "iconSet">;
export type CertificateSettings = Pick<Settings, "certStoreFolder" | "certOrgProfiles" | "certProfileAssignments" | "certOverviewView" | "npmConnections" | "serverConnections">;
export type ToolSettingsPatch = Partial<CertificateSettings>;

export type ToolSnapshot = { design: Design } & (
  | { tool: "certificates"; settings: AppearanceSettings & CertificateSettings; sessions: SavedSession[] }
  | { tool: "tunnels"; settings: AppearanceSettings; sessions: SavedSession[]; tunnels: Tunnel[]; tunnelStatuses: TunnelStatus[] }
  | { tool: Exclude<ToolName, "certificates" | "tunnels">; settings: AppearanceSettings }
);

export function toolSnapshotFor(
  tool: ToolName, settings: Settings, design: Design, sessions: SavedSession[],
  tunnels: Tunnel[], tunnelStatuses: TunnelStatus[],
): ToolSnapshot {
  const appearance = { design: settings.design, language: settings.language, uiScale: settings.uiScale, iconSet: settings.iconSet };
  if (tool === "certificates") {
    const { certStoreFolder, certOrgProfiles, certProfileAssignments, certOverviewView, npmConnections, serverConnections } = settings;
    return { tool, settings: { ...appearance, certStoreFolder, certOrgProfiles, certProfileAssignments, certOverviewView, npmConnections, serverConnections }, design, sessions };
  }
  if (tool === "tunnels") return { tool, settings: appearance, design, sessions, tunnels, tunnelStatuses };
  return { tool, settings: appearance, design };
}

export function toolSettingsPatch(base: CertificateSettings, next: CertificateSettings): ToolSettingsPatch {
  const patch: ToolSettingsPatch = {};
  if (base.certStoreFolder !== next.certStoreFolder) patch.certStoreFolder = next.certStoreFolder;
  if (JSON.stringify(base.certOrgProfiles) !== JSON.stringify(next.certOrgProfiles)) patch.certOrgProfiles = next.certOrgProfiles;
  if (JSON.stringify(base.certProfileAssignments) !== JSON.stringify(next.certProfileAssignments)) patch.certProfileAssignments = next.certProfileAssignments;
  if (JSON.stringify(base.certOverviewView) !== JSON.stringify(next.certOverviewView)) patch.certOverviewView = next.certOverviewView;
  if (JSON.stringify(base.npmConnections) !== JSON.stringify(next.npmConnections)) patch.npmConnections = next.npmConnections;
  if (JSON.stringify(base.serverConnections) !== JSON.stringify(next.serverConnections)) patch.serverConnections = next.serverConnections;
  return patch;
}

export function updateToolSettings(
  base: CertificateSettings,
  pending: ToolSettingsPatch,
  update: (current: CertificateSettings) => ToolSettingsPatch,
) {
  const current = { ...base, ...pending };
  const patch = toolSettingsPatch(current, normalizeSettings({ ...current, ...update(current) }));
  return { patch, pending: { ...pending, ...patch } };
}

type ToolMessage =
  | { kind: "ready" }
  | { kind: "draft-applied" }
  | { kind: "draft-ignored" }
  | { kind: "settings"; patch: ToolSettingsPatch }
  | { kind: "reload-tunnels" }
  | { kind: "dock"; draft: ToolDraft | null };
export type ToolNotification = ToolMessage | { kind: "closed" };

export function rollbackToolSettings(
  pending: ToolSettingsPatch, versions: Map<keyof ToolSettingsPatch, symbol>, failed: ToolSettingsPatch, version: symbol,
): ToolSettingsPatch {
  const remaining = { ...pending };
  for (const field of Object.keys(failed) as (keyof ToolSettingsPatch)[]) {
    if (versions.get(field) === version) {
      delete remaining[field];
      versions.delete(field);
    }
  }
  return remaining;
}

type MainMessage =
  | { kind: "draft"; draft: ToolDraft | null }
  | { kind: "snapshot"; revision: number; snapshot: ToolSnapshot }
  | { kind: "certificate-source"; request: CertificateRequest }
  | { kind: "closing" }
  | { kind: "reopen" }
  | { kind: "dock-failed"; error: string };

const toolMessageEvent = "werkterm-tool-message";

// Tool windows are incognito (no shared localStorage) and receive data only through their own IPC channel. Capabilities and allows_command enforce the boundary, independently of event filters.
export function sendToolMessage(message: ToolMessage) {
  return invoke<void>("tool_window_message", { message });
}

interface QueuedToolMessage { source: ToolLabel; generation: string; message: ToolNotification }

export async function listenToolMessages(
  receive: (message: ToolNotification, source: ToolLabel, generation: string) => void,
  reportError: (reason: unknown) => void,
) {
  let disposed = false;
  let pulling = false;
  let notified = false;
  const drain = async () => {
    notified = true;
    if (pulling || disposed) return;
    pulling = true;
    try {
      while (notified && !disposed) {
        notified = false;
        const batch = await invoke<QueuedToolMessage[]>("tool_window_pull");
        if (!disposed) for (const { message, source, generation } of batch) receive(message, source, generation);
      }
    } catch (reason) {
      if (!disposed) reportError(reason);
    } finally {
      pulling = false;
      if (notified && !disposed) void drain();
    }
  };
  const unlisten = await listen(toolMessageEvent, () => { void drain(); }, {
    target: { kind: "WebviewWindow", label: "main" },
  });
  // Cover messages queued before the listener was registered.
  void drain();
  return () => { disposed = true; unlisten(); };
}

/** Every message names the window generation it is meant for, so a newer window never receives it. */
export function sendToTool(target: ToolLabel, message: MainMessage, generation: string) {
  return invoke<void>("tool_window_send", { target, message, generation });
}

// Errors of tool_window_send (src-tauri/src/tool_windows.rs) when the target window no longer exists.
const goneErrors = ["Tool window is closed", "Tool window has changed"];
/** True when a send failed only because its window was closed or replaced in the meantime. */
export function isToolWindowGone(reason: unknown) {
  const text = typeof reason === "string" ? reason : reason instanceof Error ? reason.message : "";
  return goneErrors.includes(text);
}

export function listenMainMessages(receive: (message: MainMessage) => void) {
  return invoke<void>("tool_window_subscribe", { channel: new Channel<MainMessage>(receive) });
}
