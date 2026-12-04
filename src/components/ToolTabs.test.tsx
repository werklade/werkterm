import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { t } from "../i18n";
import type { CertSource } from "../lib/certs";
import { terminalDescriptors } from "../lib/history";
import { defaultSettings } from "../lib/settings";
import { isTerminalTab } from "../lib/tabTitle";
import { getOrOpenToolTab, toolIcons, type ToolName, type ToolTab } from "../lib/toolTabs";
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
      onRename={noop} onOpen={noop} onClose={noop} onSelect={noop} />);
    expect(html).toMatch(/id="tab-1" aria-controls="tool-1" aria-selected="true"/);
    expect(html).toContain(t(first.titleKey));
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
    const page = tool === "certificates" ? <CertificateTool variant="page" settings={defaultSettings} onSettingsChange={noop} />
      : tool === "tunnels" ? <TunnelDialog variant="page" sessions={[]} tunnels={[]} statuses={[]} reload={asyncNoop} start={asyncNoop} />
      : <ToolDialog variant="page" kind={tool} />;
    const html = renderToStaticMarkup(page);
    expect(html).toContain('<section class="tool-page ');
    expect(html).toContain("<h2");
    expect(html).not.toMatch(/<dialog|role="dialog"|aria-modal|backdrop/);
    expect(html).not.toContain(`>${t("common.close")}</button>`);
  });
});
