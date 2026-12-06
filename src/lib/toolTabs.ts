import { createToolDraft, type DraftFields } from "./toolDraft";
import type { CertSource } from "./certs";

export const toolIcons = {
  ascii: "edit",
  keygen: "permissions",
  certificates: "shield",
  ports: "globe",
  tunnels: "jump",
} as const;

/** Tools that can also live in their own window (the window machinery is keyed by this type). */
export type ToolName = keyof typeof toolIcons;

/** The manual is tab-only: it has no window, no draft transfer and no entry in `toolIcons`. */
export const tabToolIcons = { ...toolIcons, manual: "help" } as const;
export type TabToolName = keyof typeof tabToolIcons;

export interface ToolTab {
  id: number;
  kind: "tool";
  tool: TabToolName;
  title: string;
  titleKey: `menu.tools.${ToolName}` | "menu.help.manual";
  exited: boolean;
  draft: ReturnType<typeof createToolDraft>;
  certificateRequest?: { key: number; source: CertSource };
  manualRequest?: { key: number; page: string };
}

/** Opens the manual tab or reuses it; every call asks the view to navigate to `page`. */
export function getOrOpenManualTab(
  openTabs: Map<TabToolName, ToolTab>, allocateId: () => number, page: string,
): ToolTab {
  const existing = openTabs.get("manual");
  const tab: ToolTab = existing ?? {
    id: allocateId(), kind: "tool", tool: "manual", title: "", titleKey: "menu.help.manual",
    exited: false, draft: createToolDraft(),
  };
  const next = { ...tab, manualRequest: { key: (tab.manualRequest?.key ?? 0) + 1, page } };
  openTabs.set("manual", next);
  return next;
}

export function getOrOpenToolTab(
  openTabs: Map<TabToolName, ToolTab>,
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

export function forgetToolTab(openTabs: Map<TabToolName, ToolTab>, id: number) {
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
