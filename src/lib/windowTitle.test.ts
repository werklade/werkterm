import { afterEach, expect, it, vi } from "vitest";
import { setLanguage } from "../i18n/core";
import { applyWindowTitle, formatWindowTitle } from "./windowTitle";

afterEach(() => setLanguage("de"));

function titleDeps() {
  return {
    getVersion: vi.fn().mockResolvedValue("1.2.3"),
    updateInfo: vi.fn().mockResolvedValue({ channel: "stable", channelFromEnv: false }),
    setTitle: vi.fn().mockResolvedValue(undefined),
  };
}

it.each([
  ["de", "stable", "Werkterm v1.2.3 [Kanal: stable]"],
  ["en", "test", "Werkterm v1.2.3 [Channel: test]"],
] as const)("formats the %s title", (language, channel, expected) => {
  setLanguage(language);
  expect(formatWindowTitle("1.2.3", channel)).toBe(expected);
});

it.each([["stable", "test"], ["test", "stable"]] as const)("shows the effective channel: setting %s, environment %s", async (setting, channel) => {
  const deps = titleDeps();
  deps.updateInfo.mockResolvedValue({ channel, channelFromEnv: true });
  await applyWindowTitle(setting, deps, () => true);
  expect(deps.updateInfo).toHaveBeenCalledWith(setting);
  expect(deps.setTitle).toHaveBeenCalledWith(`Werkterm v1.2.3 [Kanal: ${channel}]`);
});

it("falls back to the setting when update info fails", async () => {
  const deps = titleDeps();
  deps.updateInfo.mockRejectedValue(new Error("Update info unavailable"));
  await applyWindowTitle("test", deps, () => true);
  expect(deps.setTitle).toHaveBeenCalledWith("Werkterm v1.2.3 [Kanal: test]");
});

it("leaves the title unchanged when the version lookup fails", async () => {
  const deps = titleDeps();
  deps.getVersion.mockRejectedValue(new Error("Version unavailable"));
  await applyWindowTitle("stable", deps, () => true);
  expect(deps.setTitle).not.toHaveBeenCalled();
});

it("skips a result that becomes stale while resolving the channel", async () => {
  const deps = titleDeps();
  let current = true;
  deps.updateInfo.mockImplementation(async () => {
    current = false;
    return { channel: "stable" };
  });
  await applyWindowTitle("stable", deps, () => current);
  expect(deps.setTitle).not.toHaveBeenCalled();
});

it("swallows a native title rejection", async () => {
  const deps = titleDeps();
  deps.setTitle.mockRejectedValue(new Error("Window unavailable"));
  await expect(applyWindowTitle("stable", deps, () => true)).resolves.toBeUndefined();
  expect(deps.setTitle).toHaveBeenCalledOnce();
});
