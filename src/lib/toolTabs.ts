import { createToolDraft, type DraftFields } from "./toolDraft";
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
  exited: boolean;
  draft: ReturnType<typeof createToolDraft>;
  certificateRequest?: { key: number; source: CertSource };
}

export function getOrOpenToolTab(
  openTabs: Map<ToolName, ToolTab>,
  tool: ToolName,
  allocateId: () => number,
  source: CertSource | null,
  initialDraft?: DraftFields,
): ToolTab {
  const existing = openTabs.get(tool);
  if (existing && !source) return existing;
  const titleKey = `menu.tools.${tool}` as const;
  const tab: ToolTab = existing ?? { id: allocateId(), kind: "tool", tool, title: "", titleKey, exited: false, draft: createToolDraft(initialDraft) };
  const next = tool === "certificates" && source
    ? { ...tab, certificateRequest: { key: (tab.certificateRequest?.key ?? 0) + 1, source } }
    : tab;
  openTabs.set(tool, next);
  return next;
}

export function forgetToolTab(openTabs: Map<ToolName, ToolTab>, id: number) {
  for (const [tool, tab] of openTabs) {
    if (tab.id === id) { openTabs.delete(tool); return; }
  }
}

export function isToolName(value: unknown): value is ToolName {
  return typeof value === "string" && Object.prototype.hasOwnProperty.call(toolIcons, value);
}

interface ToolOpenTargets {
  hasTab(tool: ToolName): boolean;
  showTab(tool: ToolName, source: CertSource | null): void;
  // Returns false only when there is no window and creation was not requested.
  showWindow(tool: ToolName, create: boolean, source: CertSource | null): Promise<boolean>;
}

export async function openToolInPreferredLocation(
  targets: ToolOpenTargets, tool: ToolName, preference: "tab" | "window", source: CertSource | null,
) {
  if (!targets.hasTab(tool) && await targets.showWindow(tool, preference === "window", source)) return;
  targets.showTab(tool, source);
}
