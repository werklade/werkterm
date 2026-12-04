import { invoke } from "@tauri-apps/api/core";
import type { BrowserTab } from "../components/FileBrowser";
import type { ToolTab } from "./toolTabs";
import type { SavedSession } from "./sessions";
export type Recent = { kind: "saved"; sessionId: string; name: string; at: number } | { kind: "quick"; target: string; at: number };
export type LastTab = { type: "local" | "wsl"; profile?: string } | { type: "saved"; sessionId: string } | { type: "quick"; target: string };
export const recentList = () => invoke<Recent[]>("recent_list");
export const lastTabsList = () => invoke<LastTab[]>("last_tabs_list");
export function searchSessions(items: SavedSession[], query: string): SavedSession[] {
  const needle = query.trim().toLocaleLowerCase();
  return needle ? items.filter(s => [s.name, s.host, s.serial?.device ?? "", s.user ?? ""].some(value => value.toLocaleLowerCase().includes(needle))) : [];
}

/**
 * Persist only connection descriptors, never runtime IDs, editor contents or authentication.
 * Administrator tabs are left out: restoring them would open UAC prompts at start-up.
 */
export function terminalDescriptors(tabs: readonly (BrowserTab | ToolTab)[]): LastTab[] {
  return tabs.flatMap((tab): LastTab[] => {
    switch (tab.kind) {
      case "editor": case "diff": case "folderDiff": case "tool": return [];
      case "local": case "wsl": return tab.profile?.startsWith("admin:") ? [] : [tab.profile ? { type: tab.kind, profile: tab.profile } : { type: tab.kind }];
      case "telnet": case "serial": case "ssh": return tab.savedSessionId ? [{ type: "saved", sessionId: tab.savedSessionId }] : [{ type: "quick", target: tab.target ?? "" }];
    }
  });
}
