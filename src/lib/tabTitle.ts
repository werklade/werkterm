import type { ConnectionKind } from "./kindIcon";
import type { SavedSession } from "./sessions";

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

export interface LocalIdentity { user: string | null; host: string | null }

export function localTabTitle(tab: { kind: ConnectionKind; startCommand?: string; title: string; tooltip: string }, enabled: boolean, identity: LocalIdentity | null): { title: string; tooltip: string } {
  if (!enabled || tab.kind !== "local" || tab.startCommand || !identity?.host) return { title: tab.title, tooltip: tab.tooltip };
  const title = identity.user ? `${identity.user}@${identity.host}` : identity.host;
  return { title, tooltip: [tab.tooltip, title].join(" – ") };
}

export function sessionTabTitle(tab: { kind: ConnectionKind; title: string; tooltip: string; target?: string }, enabled: boolean, session: SavedSession | undefined, remoteHost?: string): { title: string; tooltip: string } {
  if (!enabled || !session || (tab.kind !== "ssh" && tab.kind !== "telnet")) return { title: tab.title, tooltip: tab.tooltip };

  const host = session.host.includes(":") && !session.host.startsWith("[") ? `[${session.host}]` : session.host;
  // The open connection's target wins over the saved session, which may have been edited since.
  const target = tab.target?.replace(/^telnet:\/\//, "").replace(/:\d+$/, "");
  const address = target || (tab.kind === "telnet" ? host : session.user ? `${session.user}@${host}` : host);
  const userEnd = address.indexOf("@");
  const title = tab.kind === "ssh" && remoteHost ? address.slice(0, userEnd + 1) + remoteHost : address;
  const prefix = `${tab.title} – `;
  const extras = tab.tooltip === tab.title ? "" : tab.tooltip.startsWith(prefix) ? tab.tooltip.slice(prefix.length) : tab.tooltip;
  const parts = [session.name, title, address, extras].filter((part, index, all) => part && all.indexOf(part) === index);
  return { title, tooltip: parts.join(" – ") };
}
