import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { t } from "../i18n";
import type { CertSource } from "../lib/certs";
import { terminalDescriptors } from "../lib/history";
import { defaultSettings } from "../lib/settings";
import { isTerminalTab } from "../lib/tabTitle";
import { forgetToolTab, getOrOpenToolTab, toolIcons, type ToolName, type ToolTab } from "../lib/toolTabs";
import { CertificateTool } from "./CertificateTool";
import { TabBar } from "./TabBar";
import { ToolDialog } from "./ToolDialog";
import { TunnelDialog } from "./TunnelDialog";

const tools = Object.keys(toolIcons) as ToolName[];
const noop = () => undefined;
const asyncNoop = async () => undefined;

describe("tool tabs", () => {
  it.each(tools)("opens one %s tab and selects that same tab when reopened", tool => {
    const openTabs = new Map<ToolName, ToolTab>();
    const allocateId = vi.fn().mockReturnValueOnce(1).mockReturnValueOnce(2);
    const first = getOrOpenToolTab(openTabs, tool, allocateId, null);
    getOrOpenToolTab(openTabs, tool === "ascii" ? "ports" : "ascii", allocateId, null);
    const reopened = getOrOpenToolTab(openTabs, tool, allocateId, null);
    expect(openTabs.size).toBe(2);
    expect(reopened).toBe(first);
    expect(allocateId).toHaveBeenCalledTimes(2);
    expect(isTerminalTab(reopened)).toBe(false);
    expect(terminalDescriptors([reopened])).toEqual([]);

    const tabs = [...openTabs.values()].map(tab => ({ ...tab, title: t(tab.titleKey) }));
    const html = renderToStaticMarkup(<TabBar tabs={tabs} activeId={reopened.id} hasWsl={false}
      onColor={noop} onRename={noop} onOpen={noop} onClose={noop} onSelect={noop} />);
    expect(html).toMatch(/id="tab-1" aria-controls="tool-1" aria-selected="true"/);
    expect(html).toContain(t(first.titleKey));
  });

  it("reopens a removed tool with a new ID and a fresh certificate request", () => {
    const openTabs = new Map<ToolName, ToolTab>();
    let nextId = 1;
    const allocateId = () => nextId++;
    const first = getOrOpenToolTab(openTabs, "certificates", allocateId, { kind: "file", path: "/old.pem" });
    const ascii = getOrOpenToolTab(openTabs, "ascii", allocateId, null);
    forgetToolTab(openTabs, first.id);
    const reopened = getOrOpenToolTab(openTabs, "certificates", allocateId, null);
    expect(reopened.id).not.toBe(first.id);
    expect(reopened.certificateRequest).toBeUndefined();
    expect(openTabs.get("ascii")).toBe(ascii);
  });

  it("reuses the certificate tab for file, remote and WSL requests, including repeated sources", () => {
    const openTabs = new Map<ToolName, ToolTab>();
    const allocateId = vi.fn(() => 1);
    const first = getOrOpenToolTab(openTabs, "certificates", allocateId, null);
    const sources: CertSource[] = [
      { kind: "file", path: "/a.pem" },
      { kind: "remote", id: 2, sessionTitle: "Host", path: "/a.pem" },
      { kind: "wsl", distro: "Debian", path: "/a.pem" },
    ];
    [...sources, sources[2]].forEach((source, index) => {
      const tab = getOrOpenToolTab(openTabs, "certificates", allocateId, source);
      expect(tab.id).toBe(first.id);
      expect(tab.certificateRequest).toEqual({ key: index + 1, source });
    });
    expect(getOrOpenToolTab(openTabs, "certificates", allocateId, null).certificateRequest?.key).toBe(4);
    expect(openTabs.size).toBe(1);
    expect(allocateId).toHaveBeenCalledTimes(1);
  });

  it.each(tools)("renders %s as a page without modal chrome", tool => {
    const page = tool === "certificates" ? <CertificateTool settings={defaultSettings} onSettingsChange={noop} />
      : tool === "tunnels" ? <TunnelDialog sessions={[]} tunnels={[]} statuses={[]} reload={asyncNoop} start={asyncNoop} />
      : <ToolDialog kind={tool} />;
    const html = renderToStaticMarkup(page);
    expect(html).toMatch(/<section class="tool-page[ "]/);
    expect(html).toContain("<h2");
    expect(html).not.toMatch(/<dialog|role="dialog"|aria-modal|backdrop/);
    expect(html).not.toContain(`>${t("common.close")}</button>`);
  });

  it("gives every mounted tool a unique heading and labels its section with it", () => {
    const html = renderToStaticMarkup(<>
      <ToolDialog kind="ascii" />
      <ToolDialog kind="keygen" />
      <ToolDialog kind="ports" />
      <CertificateTool settings={defaultSettings} onSettingsChange={noop} />
      <TunnelDialog sessions={[]} tunnels={[]} statuses={[]} reload={asyncNoop} start={asyncNoop} />
    </>);
    const ids = [...html.matchAll(/<section class="tool-page[^"]*" aria-labelledby="([^"]+)"/g)].map(match => match[1]);
    expect(ids).toHaveLength(5);
    expect(new Set(ids).size).toBe(5);
    for (const id of ids) expect(html).toContain(`<h2 id="${id}" tabindex="-1">`);
  });
});
