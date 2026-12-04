import type { CertSource } from "./certs";

export const toolIcons = {
  ascii: "edit",
  keygen: "permissions",
  certificates: "shield",
  ports: "globe",
  tunnels: "jump",
} as const;

export type ToolName = keyof typeof toolIcons;

export interface ToolTab {
  id: number;
  kind: "tool";
  tool: ToolName;
  title: string;
  titleKey: `menu.tools.${ToolName}`;
  browserPath: string;
  exited: boolean;
  certificateRequest?: { key: number; source: CertSource };
}

export function getOrOpenToolTab(
  openTabs: Map<ToolName, ToolTab>,
  tool: ToolName,
  allocateId: () => number,
  source: CertSource | null,
): ToolTab {
  const existing = openTabs.get(tool);
  if (existing && !source) return existing;
  const titleKey = `menu.tools.${tool}` as const;
  const tab: ToolTab = existing ?? { id: allocateId(), kind: "tool", tool, title: "", titleKey, browserPath: "", exited: false };
  const next = tool === "certificates" && source
    ? { ...tab, certificateRequest: { key: (tab.certificateRequest?.key ?? 0) + 1, source } }
    : tab;
  openTabs.set(tool, next);
  return next;
}
