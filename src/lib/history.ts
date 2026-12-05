import { invoke } from "@tauri-apps/api/core";
import type { BrowserTab } from "../components/FileBrowser";
import type { ToolTab } from "./toolTabs";
import type { SavedSession } from "./sessions";
import type { ShellProfile } from "./pty";
import { profileTitle } from "./shellProfiles";
import { quickTab } from "./connection";
export type Recent = { kind: "saved"; sessionId: string; name: string; at: number } | { kind: "quick"; target: string; at: number };
export type LastTab = { type: "local" | "wsl"; profile?: string } | { type: "saved"; sessionId: string } | { type: "quick"; target: string };
export const recentList = () => invoke<Recent[]>("recent_list");
export const lastTabsList = () => invoke<LastTab[]>("last_tabs_list");
export function searchSessions(items: SavedSession[], query: string): SavedSession[] {
  const needle = query.trim().toLocaleLowerCase();
  return needle ? items.filter(s => [s.name, s.host, s.serial?.device ?? "", s.user ?? ""].some(value => value.toLocaleLowerCase().includes(needle))) : [];
}

/**
 * Titles of the tabs the restore in App would open, in order; skips what it skips (deleted sessions,
 * WSL without WSL, invalid quick targets). Quick targets without a user show the target, as the user is asked first.
 */
export function restoreLabels(tabs: readonly LastTab[], { sessions, hasWsl, profiles, shellName }: { sessions: readonly SavedSession[]; hasWsl: boolean; profiles: readonly ShellProfile[]; shellName: string }): string[] {
  return tabs.flatMap(tab => {
    switch (tab.type) {
      case "local": return [tab.profile ? profileTitle(tab.profile, profiles) : shellName];
      case "wsl": return hasWsl ? [tab.profile ? profileTitle(tab.profile, profiles) : "WSL"] : [];
      case "saved": { const session = sessions.find(s => s.id === tab.sessionId); return session ? [session.name] : []; }
      case "quick": { const quick = quickTab(tab.target); return !quick ? [] : [!quick.parsed.kind && !quick.parsed.user ? tab.target.trim() : quick.title]; }
    }
  });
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
