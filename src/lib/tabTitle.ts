import type { ConnectionKind } from "./kindIcon";

export function cleanTabTitle(value: string): string | undefined {
  const cleaned = value.replace(/\s+/gu, " ").replace(/[\x00-\x1f\x7f-\x9f\u200e\u200f\u202a-\u202e\u2066-\u2069]/gu, "").replace(/ +/g, " ").trim();
  return Array.from(cleaned).slice(0, 100).join("").trimEnd() || undefined;
}

export function displayTitle(tab: { title: string; customTitle?: string }): string {
  return tab.customTitle ?? tab.title;
}

export function isTerminalTab(tab: { kind: ConnectionKind }): boolean {
  return tab.kind !== "editor" && tab.kind !== "diff" && tab.kind !== "folderDiff" && tab.kind !== "tool";
}
