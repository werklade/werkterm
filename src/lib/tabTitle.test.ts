import { expect, it } from "vitest";
import { cleanTabTitle, displayTitle, localTabTitle, sessionTabTitle } from "./tabTitle";
import { sessionTarget, type SavedSession } from "./sessions";

it("removes C0, DEL and C1 controls and collapses whitespace", () => {
  expect(cleanTabTitle("  A\x00\x1bB\t\n\r  C\x7f\x80\x9f D  ")).toBe("AB C D");
});

it("limits names to 100 code points without splitting an emoji", () => {
  expect(cleanTabTitle("a".repeat(99) + "🔧b")).toBe("a".repeat(99) + "🔧");
  expect(cleanTabTitle("🔧".repeat(101))).toBe("🔧".repeat(100));
  expect(cleanTabTitle("a".repeat(99) + " b")).toBe("a".repeat(99));
});

it.each(["", " \t\n ", "\x00\x7f\x9f"])("resets a name with no visible text (%j)", value => {
  expect(cleanTabTitle(value)).toBeUndefined();
});

it("uses the automatic title again after reset", () => {
  const title = "Automatic";
  expect(displayTitle({ title, customTitle: cleanTabTitle(" Custom ") })).toBe("Custom");
  expect(displayTitle({ title, customTitle: cleanTabTitle(" ") })).toBe(title);
});

it("removes bidirectional controls but keeps joined emoji", () => {
  expect(cleanTabTitle("a\u202eb\u2066c\u200fd")).toBe("abcd");
  expect(cleanTabTitle("\u{1F468}\u200d\u{1F4BB} dev")).toBe("\u{1F468}\u200d\u{1F4BB} dev");
});

const identity = { user: "marc", host: "WS-01" };
const shellTab = { kind: "local", title: "bash", tooltip: "bash" } as const;

it("shows the identity and keeps the shell name in the tooltip", () => {
  expect(localTabTitle(shellTab, true, identity)).toEqual({ title: "marc@WS-01", tooltip: "bash – marc@WS-01" });
  expect(localTabTitle(shellTab, true, { ...identity, user: null }).title).toBe("WS-01");
});

it("keeps the previous title and tooltip when disabled or the host is unknown", () => {
  const previous = { title: "bash", tooltip: "bash" };
  expect(localTabTitle(shellTab, false, identity)).toEqual(previous);
  expect(localTabTitle(shellTab, true, { ...identity, host: null })).toEqual(previous);
  expect(localTabTitle(shellTab, true, null)).toEqual(previous);
});

it.each(["root", "processes", "hardware"])("keeps the title of a %s start-command tab", startCommand => {
  expect(localTabTitle({ ...shellTab, startCommand, title: startCommand }, true, identity).title).toBe(startCommand);
});

it("keeps the WSL title", () => {
  const wslTab = { kind: "wsl", profile: "wsl:Ubuntu", title: "Ubuntu", tooltip: "Ubuntu" } as const;
  expect(localTabTitle(wslTab, true, identity)).toEqual({ title: "Ubuntu", tooltip: "Ubuntu" });
});

it("uses the identity for an administrator shell profile and restores it after a custom name", () => {
  const profileTab = { ...shellTab, profile: "admin:powershell", title: "PowerShell (Administrator)", tooltip: "PowerShell (Administrator)" };
  const named = { ...profileTab, ...localTabTitle(profileTab, true, identity), customTitle: "Custom" };
  expect(named.profile).toBe("admin:powershell");
  expect(named.tooltip).toBe("PowerShell (Administrator) – marc@WS-01");
  expect(displayTitle(named)).toBe("Custom");
  expect(displayTitle({ ...named, customTitle: undefined })).toBe("marc@WS-01");
});

const savedSession: SavedSession = {
  kind: "ssh", id: "production", name: "Production", folder: "", host: "server.test",
  port: 2200, user: "alice", auth: { type: "default" }, source: null,
};
const savedTab = { kind: "ssh", title: savedSession.name, tooltip: "Production – via Gateway" } as const;

it.each([
  [savedSession, undefined, "alice@server.test"],
  [{ ...savedSession, user: null }, undefined, "server.test"],
  [savedSession, "bob", "bob@server.test"],
  [{ ...savedSession, host: "2001:db8::1" }, undefined, "alice@[2001:db8::1]"],
] as const)("uses the actual SSH target without the port (%j, override %s)", (session, override, title) => {
  expect(sessionTabTitle({ ...savedTab, target: sessionTarget(session, override) }, true, session)).toEqual({
    title, tooltip: `Production – ${title} – via Gateway`,
  });
});

it("falls back to the saved SSH user and host when the target is missing", () => {
  expect(sessionTabTitle(savedTab, true, savedSession).title).toBe("alice@server.test");
  expect(sessionTabTitle(savedTab, true, { ...savedSession, user: null }).title).toBe("server.test");
});

it.each([
  ["bob@192.168.0.109:2200", "ct108", "bob@ct108", "Production – bob@ct108 – bob@192.168.0.109 – via Gateway"],
  ["192.168.0.109:2200", "ct108", "ct108", "Production – ct108 – 192.168.0.109 – via Gateway"],
  ["bob@ct108:2200", "ct108", "bob@ct108", "Production – bob@ct108 – via Gateway"],
  ["bob@192.168.0.109:2200", undefined, "bob@192.168.0.109", "Production – bob@192.168.0.109 – via Gateway"],
])("uses the SSH hostname and retains the connection address (%s, hostname %s)", (target, remoteHost, title, tooltip) => {
  expect(sessionTabTitle({ ...savedTab, target }, true, savedSession, remoteHost)).toEqual({ title, tooltip });
});

it("shows only the host for a saved Telnet tab", () => {
  const session = { ...savedSession, kind: "telnet", port: 23 };
  expect(sessionTabTitle({ ...savedTab, kind: "telnet", target: sessionTarget(session), tooltip: session.name }, true, session, "ct108"))
    .toEqual({ title: "server.test", tooltip: "Production – server.test" });
});

it("preserves the title and tooltip when disabled, unsaved or serial", () => {
  const previous = { title: savedTab.title, tooltip: savedTab.tooltip };
  expect(sessionTabTitle(savedTab, false, savedSession, "ct108")).toEqual(previous);
  expect(sessionTabTitle(savedTab, true, undefined)).toEqual(previous);
  expect(sessionTabTitle({ ...savedTab, kind: "serial" }, true, { ...savedSession, kind: "serial" })).toEqual(previous);
});

it("keeps the current session name in the tooltip after the session was renamed", () => {
  const openedAsIdentity = { title: "alice@server.test", tooltip: "alice@server.test – via Gateway" };
  expect(sessionTabTitle({ ...savedTab, ...openedAsIdentity }, true, savedSession))
    .toEqual({ title: "alice@server.test", tooltip: "Production – alice@server.test – via Gateway" });
  expect(sessionTabTitle(savedTab, true, { ...savedSession, name: "alice@server.test" }))
    .toEqual({ title: "alice@server.test", tooltip: "alice@server.test – via Gateway" });
});

it("names telnet tabs after the connected host, not an edited session", () => {
  expect(sessionTabTitle({ ...savedTab, kind: "telnet", target: "telnet://old.test:23" }, true, { ...savedSession, kind: "telnet", host: "new.test" }).title)
    .toBe("old.test");
  expect(sessionTabTitle({ ...savedTab, kind: "telnet", target: "telnet://[2001:db8::1]:23" }, true, { ...savedSession, kind: "telnet" }).title)
    .toBe("[2001:db8::1]");
});

it("displays the custom name until it is reset", () => {
  const tab = sessionTabTitle(savedTab, true, savedSession);
  expect(displayTitle({ ...tab, customTitle: "Custom" })).toBe("Custom");
  expect(displayTitle({ ...tab, customTitle: undefined })).toBe("alice@server.test");
});
