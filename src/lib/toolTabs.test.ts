import { describe, expect, it, vi } from "vitest";
import type { CertSource } from "./certs";
import { defaultSettings, normalizeSettings } from "./settings";
import { openToolInPreferredLocation } from "./toolTabs";

describe("opening tools", () => {
  const targets = (tab = false, window = false) => ({
    hasTab: vi.fn(() => tab),
    showTab: vi.fn(),
    showWindow: vi.fn(async (_tool, create: boolean) => window || create),
  });

  it("defaults to a tab and asks the window API for an existing instance first", async () => {
    const api = targets();
    expect(normalizeSettings({}).toolOpening).toBe("tab");
    expect(normalizeSettings({ toolOpening: "invalid" }).toolOpening).toBe("tab");
    await openToolInPreferredLocation(api, "ascii", defaultSettings.toolOpening, null);
    expect(api.showWindow).toHaveBeenCalledWith("ascii", false, null);
    expect(api.showTab).toHaveBeenCalledWith("ascii", null);
  });

  it("creates a native window when the preference is window", async () => {
    const api = targets();
    const settings = normalizeSettings({ toolOpening: "window" });
    await openToolInPreferredLocation(api, "ports", settings.toolOpening, null);
    expect(api.showWindow).toHaveBeenCalledWith("ports", true, null);
    expect(api.showTab).not.toHaveBeenCalled();
  });

  it("focuses an existing tab regardless of the preference", async () => {
    const api = targets(true);
    await openToolInPreferredLocation(api, "keygen", "window", null);
    expect(api.showWindow).not.toHaveBeenCalled();
    expect(api.showTab).toHaveBeenCalledWith("keygen", null);
  });

  const sources: CertSource[] = [
    { kind: "remote", id: 8, path: "/etc/cert.pem" },
    { kind: "wsl", distro: "Debian", path: "/etc/cert.pem" },
    { kind: "file", path: "/tmp/cert.pem" },
  ];
  it.each(sources)("focuses the existing window for a $kind certificate source", async source => {
    const api = targets(false, true);
    await openToolInPreferredLocation(api, "certificates", "tab", source);
    expect(api.showWindow).toHaveBeenCalledWith("certificates", false, source);
    expect(api.showTab).not.toHaveBeenCalled();
  });
});
