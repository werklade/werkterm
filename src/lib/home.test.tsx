import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Home } from "../components/Home";
import { TabBar } from "../components/TabBar";
import { Toolbar } from "../components/Toolbar";
import { createMenus } from "./actions";
import { restoreLabels, searchSessions, terminalDescriptors, type LastTab } from "./history";
import { parseQuickConnect } from "./quickConnect";
import { normalizeSettings, defaultSettings } from "./settings";
import { shortcutList } from "./menu";
import type { SavedSession } from "./sessions";
const session: SavedSession = { id: "a", kind: "ssh", name: "Production", host: "server.example", user: "alice", port: 22, folder: "Work/Servers", auth: { type: "ask" }, source: null };
const noop = () => {};
const definitions = (isLinux = false) => createMenus({ savedSessions: [session], settings: defaultSettings, hasWsl: false, activeId: 0, multiExec: true, isLinux });
describe("Home search", () => {
  it("filters case-insensitively by name, host and user", () => {
    for (const query of ["PROD", "example", "Alice", "  server  "]) expect(searchSessions([session], query)).toEqual([session]);
    expect(searchSessions([session], "missing")).toEqual([]);
    expect(searchSessions([session], " ")).toEqual([]);
    expect(searchSessions([{ ...session, user: null }], "alice")).toEqual([]);
  });
  it("recognizes targets with optional user and port and rejects credentials", () => {
    for (const target of ["host", "user@host:2222", "[::1]:22"]) expect(parseQuickConnect(target)).not.toBeNull();
    for (const target of ["user:password@host", "host:65536", "host:0", "ssh://host", "not a host"]) expect(parseQuickConnect(target)).toBeNull();
  });
  it("hides deleted saved recents and disables empty restoration", () => {
    const html = renderToStaticMarkup(<Home sessions={[session]} recents={[{ kind: "saved", sessionId: "deleted", name: "Deleted", at: 0 }, { kind: "saved", sessionId: "a", name: "Old name", at: 1 }]} canRestore={false} restoreLabels={[]} onLocal={noop} onRestore={noop} onSaved={noop} onQuick={noop}/>);
    expect(html).not.toContain("Deleted"); expect(html).not.toContain("Old name"); expect(html).toContain("Production");
    expect(html).toContain('disabled=""');
  });
  it("always renders the first Home tab without a close control", () => {
    const html = renderToStaticMarkup(<TabBar tabs={[]} activeId={0} hasWsl={false} onColor={noop} onRename={noop} onSelect={noop} onClose={noop} onOpen={noop}/>);
    expect(html).toContain('id="tab-home"'); expect(html).toContain('aria-selected="true"'); expect(html).not.toContain('tab-close');
  });
});
describe("Restore preview", () => {
  it("labels restorable tabs in order and skips unavailable tabs", () => {
    const tabs: readonly LastTab[] = [
      { type: "local" }, { type: "saved", sessionId: "deleted" }, { type: "local", profile: "cmd" },
      { type: "wsl" }, { type: "saved", sessionId: "a" }, { type: "quick", target: "admin@build.example.test" }, { type: "quick", target: "  " },
    ];
    const context = { sessions: [{ ...session, name: "db-backup" }], profiles: [], shellName: "zsh" };
    expect(restoreLabels(tabs, { ...context, hasWsl: false })).toEqual(["zsh", "Eingabeaufforderung", "db-backup", "admin@build.example.test"]);
    expect(restoreLabels(tabs, { ...context, hasWsl: true })).toEqual(["zsh", "Eingabeaufforderung", "WSL", "db-backup", "admin@build.example.test"]);
  });
  it("labels quick targets like the opened tab and skips targets connect rejects", () => {
    const quick = (target: string): LastTab => ({ type: "quick", target });
    const tabs = [quick("admin@web1.example.test:2222"), quick("telnet://switch.example.test"), quick("serial://COM3@9600"), quick("web2.example.test"), quick("ssh://host"), quick("host:0")];
    expect(restoreLabels(tabs, { sessions: [], hasWsl: false, profiles: [], shellName: "zsh" })).toEqual(["admin@web1.example.test", "switch.example.test:23", "COM3@9600", "web2.example.test"]);
  });
  const render = (canRestore: boolean, labels: readonly string[]) => renderToStaticMarkup(<Home sessions={[]} recents={[]} canRestore={canRestore} restoreLabels={labels} onLocal={noop} onRestore={noop} onSaved={noop} onQuick={noop}/>);
  it("shows three names and the remaining count with all names in the button title", () => {
    const html = render(true, ["web1", "db-backup", "admin@build.example.test", "web2"]);
    expect(html).toContain('aria-describedby="home-restore-summary"');
    expect(html).toContain('title="web1, db-backup, admin@build.example.test, web2"');
    expect(html).toContain('</div><p id="home-restore-summary" class="home-restore-summary">Öffnet 4 Tabs: <span class="home-restore-name">web1</span>, <span class="home-restore-name">db-backup</span>, <span class="home-restore-name">admin@build.example.test</span> +1</p>');
  });
  it("uses the singular form for one tab", () => {
    expect(render(true, ["web1"])).toContain('Öffnet 1 Tab: <span class="home-restore-name">web1</span></p>');
  });
  it("omits the summary and button attributes when there is no preview", () => {
    for (const html of [render(false, ["web1"]), render(true, [])]) {
      expect(html).not.toContain("home-restore-summary"); expect(html).not.toContain("aria-describedby="); expect(html).not.toContain("title=");
    }
  });
});
describe("View preferences and shared action definitions", () => {
  it("keeps at least one bar configured outside compact mode", () => {
    for (const bars of [null, false, "none", "", {}, "menu", "toolbar", "both"]) {
      const result = normalizeSettings({ bars, compact: false }); expect(["menu", "toolbar", "both"]).toContain(result.bars);
    }
    expect(normalizeSettings({ bars: "toolbar", sidebarRight: true, tabNumbers: true, tabClose: false })).toMatchObject({ bars: "toolbar", sidebarRight: true, tabNumbers: true, tabClose: false });
  });
  it("assigns shortcuts without collisions and uses registered actions", () => {
    const all = definitions().flatMap(m => m.items).filter(i => i.shortcut);
    expect(new Set(all.map(i => i.shortcut)).size).toBe(all.length);
    expect(new Set(all.map(i => i.action)).size).toBe(all.length);
    expect(all.map(i => i.action).sort()).toEqual(shortcutList().map(i => i.action).sort());
  });
  it("groups sessions and restricts root and processes to Linux while sharing hardware with Windows", () => {
    expect(definitions().find(m => m.id === "sessions")?.items.find(item => item.heading)).toMatchObject({ label: "Work/Servers", heading: true });
    expect(definitions().flatMap(m => m.items).some(i => i.action === "root")).toBe(false);
    expect(definitions(true).flatMap(m => m.items).some(i => i.action === "root")).toBe(true);
    for (const isLinux of [false, true]) {
      const tools = definitions(isLinux).find(menu => menu.id === "tools")!.items;
      expect(tools.filter(item => item.action === "hardware")).toEqual([{ label: "Hardware anzeigen", action: "hardware" }]);
      expect(tools.some(item => item.action === "processes")).toBe(isLinux);
    }
    expect(definitions().find(m => m.id === "split")?.items.filter(i => !i.disabled).map(i => i.action)).toEqual([]);
  });
  it("activates all split layouts and local tools outside MultiExec", () => {
    const menus = createMenus({ savedSessions: [], settings: defaultSettings, hasWsl: false, activeId: 1, multiExec: false, isLinux: true });
    expect(menus.find(menu => menu.id === "split")?.items.filter(item => !item.disabled).map(item => item.action)).toEqual(["single", "split:columns", "split:rows", "split:quad"]);
    for (const action of ["ascii", "ports", "keygen"]) expect(menus.flatMap(menu => menu.items).find(item => item.action === action)?.disabled).not.toBe(true);
    expect(menus.flatMap(menu => menu.items).filter(item => ["ascii", "ports", "keygen"].includes(item.action))).toHaveLength(3);
  });
  it("renders toolbar order, pressed state, enabled macro menu and shell tooltip", () => {
    const html = renderToStaticMarkup(<Toolbar hasWsl={false} menus={definitions()} shellName="zsh" multiExec={true} onAction={noop}/>);
    const labels = ["Sitzung", "Sitzungen", "Lokales Terminal", "Werkzeuge", "Ansicht", "Teilen", "MultiExec", "Einstellungen", "Hilfe", "Makros", "Beenden"];
    const positions = labels.map(label => html.indexOf(`>${label}</span>`));
    expect(positions.every(i => i >= 0)).toBe(true); expect(positions).toEqual([...positions].sort((a, b) => a - b));
    expect(html).toContain('title="zsh"'); expect(html).toContain('aria-pressed="true"'); expect(html).toContain('title="Makros"'); expect(html).not.toContain("Makros folgen");
    expect(definitions().find(menu => menu.id === "macros")?.items.map(item => item.action)).toContain("macro:record");
  });
});

it("serializes terminal order without editor or runtime data", () => {
  const base = { id: 7, title: "Private title", exited: false, browserPath: "/private", sessionId: 123 };
  const descriptors = terminalDescriptors([
    { ...base, kind: "local", startCommand: "root" },
    { ...base, kind: "editor" }, { ...base, kind: "wsl" },
    { ...base, kind: "ssh", savedSessionId: "id", target: "u@host" },
    { ...base, kind: "ssh", target: "other@host:2222" },
  ]);
  expect(JSON.stringify(descriptors)).toBe('[{"type":"local"},{"type":"wsl"},{"type":"saved","sessionId":"id"},{"type":"quick","target":"other@host:2222"}]');
});

it("orders session management before imports and saved folders without a trailing separator", () => {
  const sessions = definitions().find(menu => menu.id === "sessions")!.items;
  expect(sessions.slice(0, 8).map(item => item.action)).toEqual([
    "newSession", "sessions", "sessions-transfer-separator", "exportSessions", "werkterm", "mobaxterm", "windterm", "sessions-saved-separator",
  ]);
  expect(new Set(sessions.map(item => item.action)).size).toBe(sessions.length);
  const empty = createMenus({ savedSessions: [], settings: defaultSettings, hasWsl: false, activeId: 0, multiExec: false, isLinux: true }).find(menu => menu.id === "sessions")!.items;
  expect(empty[empty.length - 1]?.action).toBe("windterm");
});

it("marks the open sidebar section in the View menu and none while the sidebar is hidden or collapsed (#94)", () => {
  const menus = (openSection?: number | null) => createMenus({ savedSessions: [], settings: defaultSettings, hasWsl: false, activeId: 0, multiExec: false, isLinux: false, openSection });
  const sections = (openSection?: number | null) => menus(openSection).find(menu => menu.id === "view")!.items.filter(item => item.action.startsWith("section:"));
  expect(sections().map(item => item.label)).toEqual(["Sitzungen", "Werkzeuge", "Makros", "SSH-Browser"]);
  expect(sections(null).some(item => item.checked)).toBe(false);
  expect(sections(3).filter(item => item.checked).map(item => item.action)).toEqual(["section:3"]);
  // Opening the saved sessions is a plain command: the section shares the sidebar with the others.
  expect(menus(0).find(menu => menu.id === "sessions")!.items.find(item => item.action === "sessions")!.checked).toBeUndefined();
});
