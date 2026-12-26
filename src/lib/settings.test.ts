import { afterEach, describe, expect, it, vi } from "vitest";
import { builtInDesigns, normalizeDesign, registerUserDesign, unregisterUserDesign } from "./designs";
import { defaultSettings, interpretLoaded, loadSettings, mergeSettings, normalizeSettings, saveSettings, selectedTheme, serializeSettings, uiScales, type Settings } from "./settings";
it("normalizes Tux settings with defaults and finite minute bounds", () => {
  expect(normalizeSettings({})).toMatchObject({ tuxEnabled: true, tuxIdleMinutes: 10 });
  expect(normalizeSettings({ tuxEnabled: false, tuxIdleMinutes: 121 })).toMatchObject({ tuxEnabled: false, tuxIdleMinutes: 120 });
  expect(normalizeSettings({ tuxIdleMinutes: -1 }).tuxIdleMinutes).toBe(1);
  expect(normalizeSettings({}).tuxCount).toBe(4);
  expect(normalizeSettings({ tuxCount: 12 }).tuxCount).toBe(8);
  expect(normalizeSettings({ tuxCount: 0 }).tuxCount).toBe(1);
  // Performance mode (#90): normal by default, unknown values fall back.
  expect(normalizeSettings({}).tuxPerformance).toBe("normal");
  expect(normalizeSettings({ tuxPerformance: "low" }).tuxPerformance).toBe("low");
  expect(normalizeSettings({ tuxPerformance: "turbo" }).tuxPerformance).toBe("normal");
  // Per device: not written to the shared settings file.
  expect(JSON.parse(serializeSettings({ ...defaultSettings, tuxPerformance: "low" }))).not.toHaveProperty("tuxPerformance");
  // Start in a virtual machine (#90): off by default, per device.
  expect(normalizeSettings({}).tuxInVm).toBe(false);
  expect(normalizeSettings({ tuxInVm: true }).tuxInVm).toBe(true);
  expect(normalizeSettings({ tuxInVm: "yes" }).tuxInVm).toBe(false);
  expect(JSON.parse(serializeSettings({ ...defaultSettings, tuxInVm: true }))).not.toHaveProperty("tuxInVm");
  expect(normalizeSettings({ tuxIdleMinutes: 1.6 }).tuxIdleMinutes).toBe(2);
  for (const value of [NaN, Infinity, "5", null]) expect(normalizeSettings({ tuxEnabled: "false", tuxIdleMinutes: value })).toMatchObject({ tuxEnabled: true, tuxIdleMinutes: 10 });
});
it("defaults, normalizes and syncs Tux tuning", () => {
  const defaults = { tuxSpeed: "normal", tuxFall: "normal", tuxDig: "normal" };
  expect(defaultSettings).toMatchObject(defaults);
  expect(normalizeSettings({})).toMatchObject(defaults);
  expect(normalizeSettings({ tuxSpeed: "turbo", tuxFall: null, tuxDig: 0 })).toMatchObject(defaults);
  const tuning = { tuxSpeed: "faster", tuxFall: "slow", tuxDig: "off" } as const;
  expect(normalizeSettings(tuning)).toMatchObject(tuning);
  expect(JSON.parse(serializeSettings({ ...defaultSettings, ...tuning }))).toMatchObject(tuning);
  expect(mergeSettings(defaultSettings, defaultSettings, { ...defaultSettings, ...tuning })).toMatchObject(tuning);
});
describe("settings validation and migration", () => {
  afterEach(() => vi.unstubAllGlobals());
  it("validates remembered paste choices", () => {
    expect(normalizeSettings({}).pasteRemember).toEqual({ global: null, sessions: {} });
    expect(normalizeSettings({ pasteRemember: "x" }).pasteRemember).toEqual({ global: null, sessions: {} });
    const valid = { global: { action: "paste", trim: true }, sessions: { a: { action: "single-line", trim: false }, b: { action: "bad", trim: false } } };
    expect(normalizeSettings({ pasteRemember: valid }).pasteRemember).toEqual({ global: { action: "paste", trim: true }, sessions: { a: { action: "single-line", trim: false } } });
    expect(normalizeSettings(normalizeSettings({ pasteRemember: valid }))).toEqual(normalizeSettings({ pasteRemember: valid }));
  });
  it("defaults invalid and old settings without losing existing booleans", () => {
    for (const input of [null, [], "invalid", 42]) expect(normalizeSettings(input)).toEqual(defaultSettings);
    expect(normalizeSettings({ followTerminalFolder: false, sshPromptCommand: false })).toEqual({ ...defaultSettings, design: "Werkterm Dunkel", iconSet: "Standard", theme: "Werkterm Dunkel", followTerminalFolder: false, sshPromptCommand: false });
  });
  it("clamps bounds and rejects invalid values", () => {
    const value = normalizeSettings({ fontSize: 99, editorFontSize: -1, lineHeight: 9, scrollback: -5, cursorStyle: "invalid", editorTabSize: 3, theme: "toString", monitoring: "false" });
    expect(value).toMatchObject({ fontSize: 32, editorFontSize: 8, lineHeight: 2, scrollback: 1000, cursorStyle: "block", editorTabSize: 4, monitoring: true, theme: defaultSettings.theme });
    expect(normalizeSettings({ fontSize: NaN, scrollback: Infinity, fontFamily: " " })).toEqual({ ...defaultSettings, design: "Werkterm Dunkel", iconSet: "Standard", theme: "Werkterm Dunkel" });
    expect(normalizeSettings({ fontSize: 8, editorFontSize: 32, lineHeight: 1, scrollback: 100000, editorTabSize: 8 })).toMatchObject({ fontSize: 8, editorFontSize: 32, lineHeight: 1, scrollback: 100000, editorTabSize: 8 });
  });
  it("reads the stored settings and tolerates storage errors", () => {
    const getItem = vi.fn((key: string) => key === "werkterm.settings" ? '{"shellIntegration":false}' : null);
    vi.stubGlobal("localStorage", { getItem, setItem: vi.fn() });
    expect(loadSettings().shellIntegration).toBe(false);
    vi.stubGlobal("localStorage", { getItem: () => { throw Error("denied"); }, setItem: () => { throw Error("quota"); } });
    expect(loadSettings()).toEqual(defaultSettings);
    expect(() => saveSettings(defaultSettings)).not.toThrow();
  });
  it("persists and validates the selected split layout", () => {
    let stored = "";
    vi.stubGlobal("localStorage", { getItem: () => stored, setItem: (_key: string, value: string) => { stored = value; } });
    saveSettings({ ...defaultSettings, splitMode: "quad" });
    expect(loadSettings().splitMode).toBe("quad");
    for (const value of [null, 4, "invalid"]) expect(normalizeSettings({ splitMode: value }).splitMode).toBe("single");
  });
  it("validates logging and paste preferences", () => {
    expect(normalizeSettings({ logAllSessions: true, logStripAnsi: false, logFolder: "D:/Logs", pasteConfirm: "never" })).toMatchObject({ logAllSessions: true, logStripAnsi: false, logFolder: "D:/Logs", pasteConfirm: "never" });
    expect(normalizeSettings({ logAllSessions: "true", logStripAnsi: null, logFolder: 123, pasteConfirm: "unknown" })).toMatchObject({ logAllSessions: false, logStripAnsi: true, logFolder: "", pasteConfirm: "multiline" });
  });
  it("validates and preserves imported themes", () => {
    const settings = normalizeSettings({ theme: "MobaXterm (importiert)", importedTheme: { red: "#123abc", blue: "invalid", background: "#eeeeee" } });
    expect(selectedTheme(settings).red).toBe("#123abc");
    expect(selectedTheme(settings).blue).toBe("#1769ff");
    expect(selectedTheme(settings).background).toBe("#eeeeee");
    expect(normalizeSettings({ theme: "MobaXterm (importiert)" }).theme).toBe(defaultSettings.theme);
  });
});

it("normalizes terminal selection and right-click settings", () => {
  expect(normalizeSettings({})).toMatchObject({ copyOnSelect: true, rightClick: "menu" });
  expect(normalizeSettings({ copyOnSelect: false, rightClick: "paste" })).toMatchObject({ copyOnSelect: false, rightClick: "paste" });
  expect(normalizeSettings({ copyOnSelect: "false", rightClick: "invalid" })).toMatchObject({ copyOnSelect: true, rightClick: "menu" });
});

describe("design settings migration", () => {
  afterEach(() => vi.unstubAllGlobals());
  it("uses Werklade with design terminal colors only for new installs", () => {
    vi.stubGlobal("localStorage", { getItem: () => null });
    expect(loadSettings()).toMatchObject({ design: "Werklade Dunkel", theme: "design" });
    vi.stubGlobal("localStorage", { getItem: (key: string) => key === "werkterm.settings" ? "{}" : null });
    expect(loadSettings()).toMatchObject({ design: "Werkterm Dunkel", iconSet: "Standard", theme: "Werkterm Dunkel" });
    expect(normalizeSettings({ theme: "Solarized Dark" })).toMatchObject({ design: "Werkterm Dunkel", iconSet: "Standard", theme: "Solarized Dark" });
  });
  it("takes terminal colors from the active built-in or user design", () => {
    const settings = normalizeSettings({ design: "Werklade Hell", theme: "design" });
    expect(selectedTheme(settings)).toEqual(builtInDesigns["Werklade Hell"].terminal);
    const user = normalizeDesign({ name: "User colors", terminal: { background: "#123456" } });
    registerUserDesign("user-colors", user);
    expect(selectedTheme({ ...settings, design: user.name }).background).toBe("#123456");
    unregisterUserDesign("user-colors");
    expect(selectedTheme({ ...settings, design: "unknown" })).toEqual(builtInDesigns["Werklade Dunkel"].terminal);
  });
});

describe("merging the settings file with the localStorage cache", () => {
  it("prefers the file and ignores the cache", () => {
    const outcome = interpretLoaded('{"fontSize":20}', '{"fontSize":9}');
    expect(outcome).toMatchObject({ ok: true, migrated: false });
    expect(outcome.ok && outcome.settings.fontSize).toBe(20);
  });
  it("adopts the cache once when the file is absent (migration)", () => {
    const outcome = interpretLoaded(null, '{"shellIntegration":false,"fontSize":18}');
    expect(outcome).toMatchObject({ ok: true, migrated: true });
    expect(outcome.ok && outcome.settings).toMatchObject({ shellIntegration: false, fontSize: 18 });
  });
  it("starts with defaults and does not migrate without any cache or with a damaged cache", () => {
    for (const cache of [null, "{broken", "null", "[]"]) {
      const outcome = interpretLoaded(null, cache);
      expect(outcome).toEqual({ ok: true, settings: defaultSettings, migrated: false });
    }
  });
  it("never replaces an unreadable file with defaults", () => {
    for (const text of ["", "{broken", "[]", "42", "null"]) expect(interpretLoaded(text, '{"fontSize":18}').ok).toBe(false);
  });
  it("validates file content like any other input", () => {
    const outcome = interpretLoaded('{"fontSize":99,"cursorStyle":"x"}', null);
    expect(outcome.ok && outcome.settings).toMatchObject({ fontSize: 32, cursorStyle: "block" });
  });
  it("serializes normalized settings as a JSON object", () => {
    const text = serializeSettings({ ...defaultSettings, fontSize: 500 });
    expect(JSON.parse(text)).toMatchObject({ fontSize: 32, design: "Werklade Dunkel" });
  });
});

describe("device-local settings and migration permission", () => {
  it("keeps logFolder out of the file text and takes it from the cache when loading", () => {
    expect(JSON.parse(serializeSettings({ ...defaultSettings, logFolder: "D:/Logs" }))).not.toHaveProperty("logFolder");
    const outcome = interpretLoaded('{"logFolder":"/from/other/device","fontSize":20}', '{"logFolder":"/mine"}');
    expect(outcome.ok && outcome.settings).toMatchObject({ logFolder: "/mine", fontSize: 20 });
    const without = interpretLoaded('{"logFolder":"/from/other/device"}', null);
    expect(without.ok && without.settings.logFolder).toBe("");
  });
  it("does not migrate the cache into a missing file unless allowed", () => {
    const cache = '{"fontSize":18,"logFolder":"/mine"}';
    const denied = interpretLoaded(null, cache, false);
    expect(denied).toMatchObject({ ok: true, migrated: false });
    expect(denied.ok && denied.settings).toMatchObject({ fontSize: defaultSettings.fontSize, logFolder: "/mine" });
    expect(interpretLoaded(null, cache, true)).toMatchObject({ ok: true, migrated: true });
  });
});

describe("mergeSettings (write conflict)", () => {
  const choice = { action: "paste", trim: true } as const;
  const base: Settings = { ...defaultSettings, pasteRemember: { global: null, sessions: { a: choice } } };
  it("keeps keys changed here and takes everything else from the current file", () => {
    const mine = { ...base, fontSize: 16 };
    const theirs = { ...base, tuxCount: 7, cursorStyle: "bar" as const };
    expect(mergeSettings(base, mine, theirs)).toMatchObject({ fontSize: 16, tuxCount: 7, cursorStyle: "bar" });
  });
  it("lets the local change win when both sides changed the same key", () => {
    expect(mergeSettings(base, { ...base, fontSize: 16 }, { ...base, fontSize: 22 }).fontSize).toBe(16);
  });
  it("adopts the file unchanged when nothing was changed here", () => {
    const theirs = { ...base, fontSize: 22, tuxCount: 3 };
    expect(mergeSettings(base, base, theirs)).toEqual(normalizeSettings(theirs));
  });
  it("merges pasteRemember per session entry", () => {
    const mine: Settings = { ...base, pasteRemember: { global: null, sessions: { b: choice } } };
    const theirs: Settings = { ...base, pasteRemember: { global: choice, sessions: { a: choice, c: choice } } };
    const merged = mergeSettings(base, mine, theirs).pasteRemember;
    expect(merged.global).toEqual(choice);
    expect(Object.keys(merged.sessions).sort()).toEqual(["b", "c"]);
  });
  it("lets a local global choice win and clamps through normalization", () => {
    const mine: Settings = { ...base, pasteRemember: { global: { action: "single-line", trim: false }, sessions: base.pasteRemember.sessions } };
    expect(mergeSettings(base, mine, base).pasteRemember.global).toEqual({ action: "single-line", trim: false });
  });
  it("treats every key that differs from the file as changed here when the base is unknown", () => {
    expect(mergeSettings(null, { ...defaultSettings, fontSize: 16 }, { ...defaultSettings, fontSize: 22, tuxCount: 7 })).toMatchObject({ fontSize: 16, tuxCount: defaultSettings.tuxCount });
  });
  it("always keeps the local logFolder", () => {
    expect(mergeSettings(base, { ...base, logFolder: "/mine" }, { ...base, logFolder: "/theirs" }).logFolder).toBe("/mine");
  });
  it("always keeps the local language", () => {
    expect(mergeSettings(base, { ...base, language: "en" }, { ...base, language: "de" }).language).toBe("en");
  });
  it("always keeps the local update channel", () => {
    expect(mergeSettings(base, { ...base, updateChannel: "test" }, { ...base, updateChannel: "stable" }).updateChannel).toBe("test");
    expect(mergeSettings(base, { ...base, updateChannel: "stable" }, { ...base, updateChannel: "test" }).updateChannel).toBe("stable");
  });
});

describe("update channel setting", () => {
  it("defaults to stable and accepts only stable or test", () => {
    expect(defaultSettings.updateChannel).toBe("stable");
    expect(normalizeSettings({}).updateChannel).toBe("stable");
    expect(normalizeSettings(null).updateChannel).toBe("stable");
    for (const updateChannel of ["stable", "test"] as const) expect(normalizeSettings({ updateChannel }).updateChannel).toBe(updateChannel);
    for (const updateChannel of ["beta", "", "TEST", " test", null, 1, true, {}, ["test"]]) expect(normalizeSettings({ updateChannel }).updateChannel).toBe("stable");
  });
  it("stays per device: not written to the file, taken from the cache when loading", () => {
    expect(JSON.parse(serializeSettings({ ...defaultSettings, updateChannel: "test" }))).not.toHaveProperty("updateChannel");
    const outcome = interpretLoaded('{"updateChannel":"stable","fontSize":20}', '{"updateChannel":"test"}');
    expect(outcome.ok && outcome.settings).toMatchObject({ updateChannel: "test", fontSize: 20 });
    const without = interpretLoaded('{"updateChannel":"test"}', null);
    expect(without.ok && without.settings.updateChannel).toBe("stable");
  });
});

describe("interface size setting", () => {
  it("defaults to 100 and accepts only the offered percentages", () => {
    expect(defaultSettings.uiScale).toBe(100);
    expect(normalizeSettings({}).uiScale).toBe(100);
    expect(normalizeSettings(null).uiScale).toBe(100);
    for (const uiScale of uiScales) expect(normalizeSettings({ uiScale }).uiScale).toBe(uiScale);
    for (const uiScale of [0, 80, 95, 120, 200, 100.5, -100, "125", "", null, true, {}, [125], Number.NaN]) expect(normalizeSettings({ uiScale }).uiScale).toBe(100);
  });
  it("stays per device: not written to the file, taken from the cache when loading", () => {
    expect(JSON.parse(serializeSettings({ ...defaultSettings, uiScale: 125 }))).not.toHaveProperty("uiScale");
    const outcome = interpretLoaded('{"uiScale":90,"fontSize":20}', '{"uiScale":150}');
    expect(outcome.ok && outcome.settings).toMatchObject({ uiScale: 150, fontSize: 20 });
    const without = interpretLoaded('{"uiScale":125}', null);
    expect(without.ok && without.settings.uiScale).toBe(100);
    const unreadableCache = interpretLoaded("{}", "not json");
    expect(unreadableCache.ok && unreadableCache.settings.uiScale).toBe(100);
  });
  it("always keeps the local interface size when merging", () => {
    const base = normalizeSettings({});
    expect(mergeSettings(base, { ...base, uiScale: 125 }, { ...base, uiScale: 90 }).uiScale).toBe(125);
    expect(mergeSettings(base, base, { ...base, uiScale: 150 }).uiScale).toBe(100);
  });
});

describe("language setting", () => {
  it("defaults to the system language and accepts only known values", () => {
    expect(defaultSettings.language).toBe("system");
    expect(normalizeSettings({}).language).toBe("system");
    for (const language of ["system", "de", "en"] as const) expect(normalizeSettings({ language }).language).toBe(language);
    for (const language of ["fr", "", "EN", null, 1, {}]) expect(normalizeSettings({ language }).language).toBe("system");
  });
  it("stays per device: not written to the file, taken from the cache when loading", () => {
    expect(JSON.parse(serializeSettings({ ...defaultSettings, language: "en" }))).not.toHaveProperty("language");
    const outcome = interpretLoaded('{"language":"de","fontSize":20}', '{"language":"en"}');
    expect(outcome.ok && outcome.settings).toMatchObject({ language: "en", fontSize: 20 });
    const without = interpretLoaded('{"language":"en"}', null);
    expect(without.ok && without.settings.language).toBe("system");
  });
});

describe("certificate store folder setting", () => {
  it("defaults to empty and accepts only strings", () => {
    expect(defaultSettings.certStoreFolder).toBe("");
    expect(normalizeSettings({}).certStoreFolder).toBe("");
    // Not trimmed: a controlled input would lose typed spaces. Consumers trim.
    expect(normalizeSettings({ certStoreFolder: " D:/Certs " }).certStoreFolder).toBe(" D:/Certs ");
    expect(normalizeSettings({ certStoreFolder: "x".repeat(2000) }).certStoreFolder).toHaveLength(1024);
    for (const certStoreFolder of [1, null, true, {}, ["x"]]) expect(normalizeSettings({ certStoreFolder }).certStoreFolder).toBe("");
  });
  it("stays per device: not written to the file, taken from the cache when loading", () => {
    expect(JSON.parse(serializeSettings({ ...defaultSettings, certStoreFolder: "D:/Certs" }))).not.toHaveProperty("certStoreFolder");
    const outcome = interpretLoaded('{"certStoreFolder":"/other","fontSize":20}', '{"certStoreFolder":"/mine"}');
    expect(outcome.ok && outcome.settings).toMatchObject({ certStoreFolder: "/mine", fontSize: 20 });
    const without = interpretLoaded('{"certStoreFolder":"/other"}', null);
    expect(without.ok && without.settings.certStoreFolder).toBe("");
  });
  it("always keeps the local folder when merging", () => {
    const base = normalizeSettings({});
    expect(mergeSettings(base, { ...base, certStoreFolder: "/mine" }, { ...base, certStoreFolder: "/theirs" }).certStoreFolder).toBe("/mine");
  });
});

describe("certificate organisation profiles setting", () => {
  const profile = { name: "Firma", organization: "Example GmbH", locality: "Berlin", state: "Berlin", country: "DE" };
  it("defaults to an empty list and is synced", () => {
    expect(defaultSettings.certOrgProfiles).toEqual([]);
    expect(normalizeSettings({ certOrgProfiles: "x" }).certOrgProfiles).toEqual([]);
    expect(JSON.parse(serializeSettings({ ...defaultSettings, certOrgProfiles: [profile] })).certOrgProfiles).toEqual([profile]);
  });
  it("trims, limits and drops malformed entries", () => {
    const long = "x".repeat(200);
    const result = normalizeSettings({ certOrgProfiles: [
      { name: "  Firma  ", organization: " Example ", locality: 5, state: null, country: "de-extra" },
      { name: "firma", organization: "duplicate" }, { name: "  " }, "text", null, [], { organization: "no name" },
      { name: long, organization: long },
    ] }).certOrgProfiles;
    expect(result).toHaveLength(2);
    expect(result[0]).toEqual({ name: "Firma", organization: "Example", locality: "", state: "", country: "" });
    expect(result[1].name).toHaveLength(64);
    expect(result[1].organization).toHaveLength(64);
  });
  it("keeps only two-letter country codes, uppercased", () => {
    const countries = ["de", " at ", "D", "DEU", "1A", "ü€", ""].map((country, index) => ({ name: `P${index}`, country }));
    expect(normalizeSettings({ certOrgProfiles: countries }).certOrgProfiles.map(item => item.country)).toEqual(["DE", "AT", "", "", "", "", ""]);
  });
  it("strips control characters from every field", () => {
    const [item] = normalizeSettings({ certOrgProfiles: [{ name: "Fir\nma\u0000", organization: "Ex\r\nample\u007f", locality: "Ber\tlin", state: "\u001bState", country: "D\nE" }] }).certOrgProfiles;
    expect(item).toEqual({ name: "Firma", organization: "Example", locality: "Berlin", state: "State", country: "DE" });
  });
  it("keeps at most 50 profiles", () => {
    const many = Array.from({ length: 80 }, (_, index) => ({ name: `P${index}`, organization: "O", locality: "", state: "", country: "" }));
    expect(normalizeSettings({ certOrgProfiles: many }).certOrgProfiles).toHaveLength(50);
  });
  it("keeps at most one default profile, the first one", () => {
    const result = normalizeSettings({ certOrgProfiles: [
      { name: "A", isDefault: false }, { name: "B", isDefault: true }, { name: "C", isDefault: true }, { name: "D", isDefault: "yes" },
    ] }).certOrgProfiles;
    expect(result.map(item => item.isDefault === true)).toEqual([false, true, false, false]);
    expect(result[0]).not.toHaveProperty("isDefault");
  });
  it("keeps a valid project link and drops an invalid one", () => {
    const result = normalizeSettings({ certOrgProfiles: [
      { name: "ok", project: " Kunde A " }, { name: "slash", project: "a/b" }, { name: "reserved", project: "CON" }, { name: "dot", project: "x." },
      { name: "long", project: "x".repeat(65) }, { name: "number", project: 5 }, { name: "empty", project: "  " },
    ] }).certOrgProfiles;
    expect(result[0].project).toBe("Kunde A");
    for (const item of result.slice(1)) expect(item).not.toHaveProperty("project");
  });
  it("round-trips default flag and project link through the shared file", () => {
    const linked = { name: "Firma", organization: "Example", locality: "", state: "", country: "DE", isDefault: true, project: "Kunde A" };
    expect(JSON.parse(serializeSettings({ ...defaultSettings, certOrgProfiles: [linked] })).certOrgProfiles).toEqual([linked]);
  });
});

describe("certificate profile assignments setting", () => {
  const assignments = { "Kunde A/example.com-2026-12-03": "Firma", "plain-folder": "" };
  it("defaults to an empty object", () => {
    expect(defaultSettings.certProfileAssignments).toEqual({});
    for (const input of ["x", null, 5, [], ["a"]]) expect(normalizeSettings({ certProfileAssignments: input }).certProfileAssignments).toEqual({});
  });
  it("stays per device: not written to the file, taken from the cache when loading", () => {
    expect(JSON.parse(serializeSettings({ ...defaultSettings, certProfileAssignments: assignments }))).not.toHaveProperty("certProfileAssignments");
    const cache = JSON.stringify({ certProfileAssignments: assignments });
    const outcome = interpretLoaded('{"certProfileAssignments":{"other":"X"},"fontSize":20}', cache);
    expect(outcome.ok && outcome.settings).toMatchObject({ certProfileAssignments: assignments, fontSize: 20 });
    const without = interpretLoaded('{"certProfileAssignments":{"other":"X"}}', null);
    expect(without.ok && without.settings.certProfileAssignments).toEqual({});
  });
  it("always keeps the local assignments when merging", () => {
    const base = normalizeSettings({});
    expect(mergeSettings(base, { ...base, certProfileAssignments: assignments }, { ...base, certProfileAssignments: { other: "X" } }).certProfileAssignments).toEqual(assignments);
  });
  it("keeps string pairs including the empty value and drops everything else", () => {
    const result = normalizeSettings({ certProfileAssignments: { a: "Firma", b: "", c: 5, d: null, e: ["x"], f: { name: "x" }, g: true } }).certProfileAssignments;
    expect(result).toEqual({ a: "Firma", b: "" });
  });
  it("limits key and value length", () => {
    const result = normalizeSettings({ certProfileAssignments: {
      [`${"k".repeat(512)}`]: "ok", [`${"k".repeat(513)}`]: "too long key", short: "v".repeat(64), other: "v".repeat(65), "": "empty key",
    } }).certProfileAssignments;
    expect(Object.keys(result).sort()).toEqual(["k".repeat(512), "short"]);
    expect(result.short).toHaveLength(64);
  });
  it("drops pairs with control characters", () => {
    const result = normalizeSettings({ certProfileAssignments: { "a\nb": "x", ok: "x\u0000", "c\u007f": "x", fine: "Firma" } }).certProfileAssignments;
    expect(result).toEqual({ fine: "Firma" });
  });
  it("keeps at most 2000 entries, the newest ones", () => {
    const many = Object.fromEntries(Array.from({ length: 2500 }, (_, index) => [`folder-${index}`, "Firma"]));
    const keys = Object.keys(normalizeSettings({ certProfileAssignments: many }).certProfileAssignments);
    expect(keys).toHaveLength(2000);
    expect(keys[0]).toBe("folder-500");
    expect(keys[keys.length - 1]).toBe("folder-2499");
  });
  it("treats a __proto__ key as plain data", () => {
    const result = normalizeSettings(JSON.parse('{"certProfileAssignments":{"__proto__":"Firma"}}')).certProfileAssignments;
    expect(Object.getPrototypeOf(result)).toBe(Object.prototype);
    expect(Object.keys(result)).toEqual(["__proto__"]);
  });
});

describe("certificate overview view setting", () => {
  const custom = { sort: "expiry", direction: "desc", group: "project", onlyProblems: true, guide: "closed" } as const;
  it("defaults to the attention order without grouping or filter", () => {
    expect(defaultSettings.certOverviewView).toEqual({ sort: "attention", direction: "asc", group: "none", onlyProblems: false, guide: "auto" });
    expect(normalizeSettings({}).certOverviewView).toEqual(defaultSettings.certOverviewView);
  });
  it("accepts valid values and replaces invalid parts one by one", () => {
    expect(normalizeSettings({ certOverviewView: custom }).certOverviewView).toEqual(custom);
    expect(normalizeSettings({ certOverviewView: { sort: "nope", direction: "up", group: 3, onlyProblems: "yes", guide: "hidden" } }).certOverviewView).toEqual(defaultSettings.certOverviewView);
    expect(normalizeSettings({ certOverviewView: { ...custom, sort: "bogus" } }).certOverviewView).toEqual({ ...custom, sort: "attention" });
    for (const certOverviewView of [null, "x", 5, [], true]) expect(normalizeSettings({ certOverviewView }).certOverviewView).toEqual(defaultSettings.certOverviewView);
  });
  it("stays per device: not written to the file, taken from the cache when loading", () => {
    expect(JSON.parse(serializeSettings({ ...defaultSettings, certOverviewView: custom }))).not.toHaveProperty("certOverviewView");
    const outcome = interpretLoaded('{"certOverviewView":{"sort":"domain"},"fontSize":20}', JSON.stringify({ certOverviewView: custom }));
    expect(outcome.ok && outcome.settings).toMatchObject({ certOverviewView: custom, fontSize: 20 });
    const without = interpretLoaded('{"certOverviewView":{"sort":"domain"}}', null);
    expect(without.ok && without.settings.certOverviewView).toEqual(defaultSettings.certOverviewView);
  });
  it("always keeps the local view when merging", () => {
    const base = normalizeSettings({});
    expect(mergeSettings(base, { ...base, certOverviewView: custom }, { ...base, certOverviewView: { ...custom, sort: "domain" } }).certOverviewView).toEqual(custom);
  });
});

it("uses Werklade icons for new installs and Standard for existing settings", () => {
  expect(normalizeSettings(null).iconSet).toBe("Werklade");
  expect(normalizeSettings({}).iconSet).toBe("Standard");
  expect(normalizeSettings({ iconSet: "custom-123" }).iconSet).toBe("custom-123");
  expect(normalizeSettings({ iconSet: 3 }).iconSet).toBe("Standard");
});

it("defaults local shell identity titles on and preserves boolean preferences", () => {
  expect(defaultSettings.localHostTitle).toBe(true);
  expect(normalizeSettings({}).localHostTitle).toBe(true);
  expect(normalizeSettings({ localHostTitle: "false" }).localHostTitle).toBe(true);
  expect(normalizeSettings({ localHostTitle: false }).localHostTitle).toBe(false);
});

it("defaults saved session identity titles off and preserves boolean preferences", () => {
  expect(defaultSettings.sessionHostTitle).toBe(false);
  expect(normalizeSettings({}).sessionHostTitle).toBe(false);
  expect(normalizeSettings({ sessionHostTitle: "true" }).sessionHostTitle).toBe(false);
  expect(normalizeSettings({ sessionHostTitle: true }).sessionHostTitle).toBe(true);
  expect(normalizeSettings({ sessionHostTitle: false }).sessionHostTitle).toBe(false);
});

it("defaults, normalizes and syncs the line timestamp format", () => {
  expect(defaultSettings.lineTimeFormat).toBe("HH:mm:ss");
  expect(normalizeSettings({}).lineTimeFormat).toBe("HH:mm:ss");
  expect(normalizeSettings({ lineTimeFormat: false }).lineTimeFormat).toBe("HH:mm:ss");
  const settings = normalizeSettings({ lineTimeFormat: "  ddd HH:mm  " });
  expect(settings.lineTimeFormat).toBe("ddd HH:mm");
  expect(JSON.parse(serializeSettings(settings))).toHaveProperty("lineTimeFormat", "ddd HH:mm");
});
