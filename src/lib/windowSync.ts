import { emitTo, listen } from "@tauri-apps/api/event";
import type { Design } from "./designs";
import type { Settings } from "./settings";
import type { SavedSession } from "./sessions";
import type { ToolName } from "./toolTabs";
import type { Tunnel, TunnelStatus } from "./tunnels";

export type WindowLabel = "main" | `tool-${ToolName}`;
export type ToolLabel = Exclude<WindowLabel, "main">;
export const toolLabel = (tool: ToolName): ToolLabel => `tool-${tool}`;
export const certificateSourceEvent = "werkterm-certificate-source";

export interface ToolSnapshot {
  settings: Settings;
  design: Design;
  sessions: SavedSession[];
  tunnels: Tunnel[];
  tunnelStatuses: TunnelStatus[];
}

export type ToolSettingsPatch = Partial<Pick<Settings, "certStoreFolder" | "certOrgProfiles" | "certOverviewView" | "npmConnections">>;

export function toolSettingsPatch(base: Settings, next: Settings): ToolSettingsPatch {
  const patch: ToolSettingsPatch = {};
  if (base.certStoreFolder !== next.certStoreFolder) patch.certStoreFolder = next.certStoreFolder;
  if (JSON.stringify(base.certOrgProfiles) !== JSON.stringify(next.certOrgProfiles)) patch.certOrgProfiles = next.certOrgProfiles;
  if (JSON.stringify(base.certOverviewView) !== JSON.stringify(next.certOverviewView)) patch.certOverviewView = next.certOverviewView;
  if (JSON.stringify(base.npmConnections) !== JSON.stringify(next.npmConnections)) patch.npmConnections = next.npmConnections;
  return patch;
}

export type SyncMessage =
  | { kind: "ready" }
  | { kind: "snapshot"; revision: number; snapshot: ToolSnapshot }
  | { kind: "settings"; patch: ToolSettingsPatch }
  | { kind: "reload-tunnels" }
  | { kind: "dock" }
  | { kind: "dock-failed"; error: string };

const syncEvent = "werkterm-tool-sync";
interface Envelope { source: WindowLabel; message: SyncMessage }

export function sendWindowMessage(source: WindowLabel, target: WindowLabel, message: SyncMessage) {
  return emitTo(target, syncEvent, { source, message } satisfies Envelope);
}

export function listenWindowMessages(label: WindowLabel, receive: (message: SyncMessage, source: WindowLabel) => void) {
  return listen<Envelope>(syncEvent, ({ payload }) => {
    if (payload?.source === label || !payload?.message) return;
    if ((label === "main") === (payload.source === "main")) return;
    receive(payload.message, payload.source);
  }, { target: { kind: "WebviewWindow", label } });
}
