import { invoke } from "@tauri-apps/api/core";
import { emitTo, listen } from "@tauri-apps/api/event";
import type { Design } from "./designs";
import { normalizeSettings, type Settings } from "./settings";
import type { SavedSession } from "./sessions";
import type { ToolName } from "./toolTabs";
import type { Tunnel, TunnelStatus } from "./tunnels";

export type ToolLabel = `tool-${ToolName}`;
export const toolLabel = (tool: ToolName): ToolLabel => `tool-${tool}`;
export const certificateSourceEvent = "werkterm-certificate-source";

type AppearanceSettings = Pick<Settings, "design" | "language" | "uiScale" | "iconSet">;
export type CertificateSettings = Pick<Settings, "certStoreFolder" | "certOrgProfiles" | "certOverviewView" | "npmConnections">;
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
    const { certStoreFolder, certOrgProfiles, certOverviewView, npmConnections } = settings;
    return { tool, settings: { ...appearance, certStoreFolder, certOrgProfiles, certOverviewView, npmConnections }, design, sessions };
  }
  if (tool === "tunnels") return { tool, settings: appearance, design, sessions, tunnels, tunnelStatuses };
  return { tool, settings: appearance, design };
}

export function toolSettingsPatch(base: CertificateSettings, next: CertificateSettings): ToolSettingsPatch {
  const patch: ToolSettingsPatch = {};
  if (base.certStoreFolder !== next.certStoreFolder) patch.certStoreFolder = next.certStoreFolder;
  if (JSON.stringify(base.certOrgProfiles) !== JSON.stringify(next.certOrgProfiles)) patch.certOrgProfiles = next.certOrgProfiles;
  if (JSON.stringify(base.certOverviewView) !== JSON.stringify(next.certOverviewView)) patch.certOverviewView = next.certOverviewView;
  if (JSON.stringify(base.npmConnections) !== JSON.stringify(next.npmConnections)) patch.npmConnections = next.npmConnections;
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
  | { kind: "settings"; patch: ToolSettingsPatch }
  | { kind: "reload-tunnels" }
  | { kind: "dock" };
export type ToolNotification = ToolMessage | { kind: "closed" };

type MainMessage =
  | { kind: "snapshot"; revision: number; snapshot: ToolSnapshot }
  | { kind: "closing" }
  | { kind: "reopen" }
  | { kind: "dock-failed"; error: string };

const syncEvent = "werkterm-tool-sync";
const toolMessageEvent = "werkterm-tool-message";

// Windows share one origin and localStorage. Capabilities and allows_command enforce the boundary, independently of event filters.
export function sendToolMessage(message: ToolMessage) {
  return invoke<void>("tool_window_message", { message });
}

export function listenToolMessages(receive: (message: ToolNotification, source: ToolLabel) => void) {
  return listen<{ source: ToolLabel; message: ToolNotification }>(toolMessageEvent, ({ payload }) => {
    receive(payload.message, payload.source);
  }, { target: { kind: "WebviewWindow", label: "main" } });
}

export function sendToTool(target: ToolLabel, message: MainMessage) {
  return emitTo(target, syncEvent, { source: "main", message });
}

export function listenMainMessages(label: ToolLabel, receive: (message: MainMessage) => void) {
  return listen<{ source: string; message: MainMessage }>(syncEvent, ({ payload }) => {
    // Tauri events expose no emitter identity. Only main has the frontend emit permissions.
    if (payload?.source === "main" && payload.message) receive(payload.message);
  }, { target: { kind: "WebviewWindow", label } });
}
