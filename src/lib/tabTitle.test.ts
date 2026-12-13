import { expect, it } from "vitest";
import { cleanTabTitle, displayTitle, localTabTitle } from "./tabTitle";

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
