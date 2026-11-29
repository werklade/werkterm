import { describe, expect, it } from "vitest";
import type { BrowserTab } from "../components/FileBrowser";
import { terminalDescriptors } from "./history";
import { kindIcon } from "./kindIcon";
import type { ShellProfile } from "./pty";
import { baseProfileId, groupProfiles, isElevatedProfile, profileFromAction, profileKind, profileMenuItems, profileMenuLabel, profileTitle, wslDistroFromProfile } from "./shellProfiles";

const profile = (id: string, label: string, isDefault = false): ShellProfile => ({ id, kind: id.startsWith("wsl:") ? "wsl" : "local", label, version: null, isDefault, elevated: id.startsWith("admin:") });
const profiles = [profile("pwsh:C:\\Program Files\\PowerShell\\7\\pwsh.exe", "PowerShell 7.4"), profile("powershell", "Windows PowerShell"), profile("cmd", "cmd"), profile("wsl:Ubuntu-24.04", "Ubuntu-24.04", true), profile("wsl:Debian", "Debian")];

describe("shell profiles", () => {
  it("derives the WSL distribution and the tab kind from the profile id", () => {
    expect(wslDistroFromProfile("wsl:Ubuntu-24.04")).toBe("Ubuntu-24.04");
    expect(wslDistroFromProfile("wsl:")).toBeNull();
    expect(wslDistroFromProfile("cmd")).toBeNull();
    expect(wslDistroFromProfile(undefined)).toBeNull();
    expect(profileKind("wsl:Debian")).toBe("wsl");
    expect(profileKind("powershell")).toBe("local");
  });
  it("names tabs and menu entries", () => {
    expect(profileTitle("cmd", profiles)).toBe("Eingabeaufforderung");
    expect(profileTitle("wsl:Debian", profiles)).toBe("WSL: Debian");
    expect(profileTitle("pwsh:C:\\Program Files\\PowerShell\\7\\pwsh.exe", profiles)).toBe("PowerShell 7.4");
    expect(profileTitle("pwsh:gone", [])).toBe("PowerShell");
    expect(profileTitle("powershell", [])).toBe("Windows PowerShell");
    expect(profileMenuLabel(profiles[3])).toBe("WSL: Ubuntu-24.04 (Standard)");
    expect(profileMenuLabel(profiles[4])).toBe("WSL: Debian");
    expect(profileMenuLabel(profiles[2])).toBe("Eingabeaufforderung");
  });
  it("groups PowerShell, Eingabeaufforderung and WSL in backend order", () => {
    const groups = groupProfiles(profiles);
    expect(groups.powershell.map(p => p.id)).toEqual([profiles[0].id, "powershell"]);
    expect(groups.cmd.map(p => p.id)).toEqual(["cmd"]);
    expect(groups.wsl.map(p => p.id)).toEqual(["wsl:Ubuntu-24.04", "wsl:Debian"]);
  });
  it("builds menu entries with one separator before WSL and round-trips the action", () => {
    const items = profileMenuItems(profiles);
    expect(items.map(i => i.separator ? "-" : profileFromAction(i.action))).toEqual([profiles[0].id, "powershell", "cmd", "-", "wsl:Ubuntu-24.04", "wsl:Debian"]);
    expect(profileMenuItems(profiles.slice(0, 3)).some(i => i.separator)).toBe(false);
    expect(profileFromAction("local")).toBeNull();
  });
  it("picks tab icons by profile", () => {
    expect(kindIcon("local", "PowerShell", "pwsh:x")).toBe("powershell");
    expect(kindIcon("local", "", "powershell")).toBe("powershell");
    expect(kindIcon("local", "PowerShell", "cmd")).toBe("terminal");
    expect(kindIcon("wsl", "", "wsl:Debian")).toBe("tux");
  });
});

describe("administrator profiles", () => {
  const pwsh = "pwsh:C:\\Program Files\\PowerShell\\7\\pwsh.exe";
  const admin = [profile(pwsh, "PowerShell 7.4"), profile(`admin:${pwsh}`, "PowerShell 7.4"), profile("powershell", "Windows PowerShell 5.1"), profile("admin:powershell", "Windows PowerShell 5.1"), profile("cmd", "cmd"), profile("admin:cmd", "cmd"), profile("wsl:Debian", "Debian")];
  it("recognises the prefix", () => {
    expect(isElevatedProfile("admin:cmd")).toBe(true);
    expect(isElevatedProfile("cmd")).toBe(false);
    expect(isElevatedProfile(undefined)).toBe(false);
    expect(baseProfileId("admin:pwsh:x")).toBe("pwsh:x");
    expect(baseProfileId("wsl:Debian")).toBe("wsl:Debian");
    expect(profileKind("admin:cmd")).toBe("local");
  });
  it("labels menu entries and tabs with (Administrator)", () => {
    expect(admin.map(profileMenuLabel)).toEqual(["PowerShell 7.4", "PowerShell 7.4 (Administrator)", "Windows PowerShell 5.1", "Windows PowerShell 5.1 (Administrator)", "Eingabeaufforderung", "Eingabeaufforderung (Administrator)", "WSL: Debian"]);
    expect(profileTitle("admin:cmd", admin)).toBe("Eingabeaufforderung (Administrator)");
    expect(profileTitle(`admin:${pwsh}`, admin)).toBe("PowerShell 7.4 (Administrator)");
    expect(profileTitle("admin:powershell", [])).toBe("Windows PowerShell (Administrator)");
    expect(profileTitle("admin:pwsh:gone", [])).toBe("PowerShell (Administrator)");
  });
  it("keeps each administrator entry next to its shell", () => {
    const groups = groupProfiles(admin);
    expect(groups.powershell.map(p => p.id)).toEqual([pwsh, `admin:${pwsh}`, "powershell", "admin:powershell"]);
    expect(groups.cmd.map(p => p.id)).toEqual(["cmd", "admin:cmd"]);
    expect(profileMenuItems(admin).map(i => i.separator ? "-" : profileFromAction(i.action))).toEqual([pwsh, `admin:${pwsh}`, "powershell", "admin:powershell", "cmd", "admin:cmd", "-", "wsl:Debian"]);
  });
  it("lists PowerShell 7 from its MSIX alias with an administrator entry (issue #44)", () => {
    const alias = "pwsh:C:\\Users\\me\\AppData\\Local\\Microsoft\\WindowsApps\\pwsh.exe";
    const msix = [profile(alias, "PowerShell 7.7.0"), profile(`admin:${alias}`, "PowerShell 7.7.0")];
    expect(msix.map(profileMenuLabel)).toEqual(["PowerShell 7.7.0", "PowerShell 7.7.0 (Administrator)"]);
    expect(profileMenuItems(msix).map(i => profileFromAction(i.action))).toEqual([alias, `admin:${alias}`]);
    expect(profileTitle(`admin:${alias}`, msix)).toBe("PowerShell 7.7.0 (Administrator)");
    expect(kindIcon("local", "", `admin:${alias}`)).toBe("powershell");
  });
  it("explains missing administrator entries with a disabled line", () => {
    const plain = admin.filter(p => !p.elevated);
    const items = profileMenuItems(plain, "profiles", true);
    const hint = items.find(i => i.action === "profiles-admin-hint");
    expect(hint).toEqual({ label: "Administrator-Tabs nur bei Installation für alle Benutzer (MSI)", action: "profiles-admin-hint", disabled: true });
    expect(items.indexOf(hint!)).toBe(items.findIndex(i => i.separator) - 1);
    expect(profileFromAction(hint!.action)).toBeNull();
    expect(profileMenuItems(plain).some(i => i.disabled)).toBe(false);
    expect(profileMenuItems([profile("wsl:Debian", "Debian")], "profiles", true).some(i => i.disabled)).toBe(false);
  });
  it("uses the shell's icon", () => {
    expect(kindIcon("local", "", "admin:powershell")).toBe("powershell");
    expect(kindIcon("local", "", `admin:${pwsh}`)).toBe("powershell");
    expect(kindIcon("local", "", "admin:cmd")).toBe("terminal");
  });
});

describe("last tabs with profile", () => {
  const base = { id: 1, title: "x", exited: false, browserPath: "" };
  it("stores the profile only when set", () => {
    const tabs: BrowserTab[] = [{ ...base, kind: "local" }, { ...base, kind: "local", profile: "cmd" }, { ...base, kind: "wsl", profile: "wsl:Debian" }];
    expect(terminalDescriptors(tabs)).toEqual([{ type: "local" }, { type: "local", profile: "cmd" }, { type: "wsl", profile: "wsl:Debian" }]);
  });
  it("does not restore administrator tabs (no UAC prompt at start-up)", () => {
    const tabs: BrowserTab[] = [{ ...base, kind: "local", profile: "admin:cmd" }, { ...base, kind: "local", profile: "cmd" }];
    expect(terminalDescriptors(tabs)).toEqual([{ type: "local", profile: "cmd" }]);
  });
});
