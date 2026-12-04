import { expect, it, vi } from "vitest";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { listenMainMessages, listenToolMessages, sendToolMessage, toolSettingsPatch, toolSnapshotFor, updateToolSettings } from "./windowSync";
import { getDesign } from "./designs";
import { defaultSettings } from "./settings";
import type { NpmConnection } from "./npm";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(), emitTo: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

it("delivers closing and reopening only on the main-to-tool channel", async () => {
  const receive = vi.fn();
  await listenMainMessages("tool-certificates", receive);
  const [event, dispatch, options] = vi.mocked(listen).mock.lastCall!;
  const closing = { kind: "closing" };
  const reopen = { kind: "reopen" };
  for (const source of ["tool-certificates", "tool-ports", "main"]) {
    dispatch({ event, id: 1, payload: { message: closing, source } });
  }
  dispatch({ event, id: 1, payload: { message: reopen, source: "main" } });
  expect(options?.target).toEqual({ kind: "WebviewWindow", label: "tool-certificates" });
  expect(receive.mock.calls).toEqual([[closing], [reopen]]);
});

it("routes tool messages through Rust without a caller-supplied label", async () => {
  await sendToolMessage({ kind: "dock" });
  expect(invoke).toHaveBeenCalledWith("tool_window_message", { message: { kind: "dock" } });
  await listenToolMessages(vi.fn());
  expect(vi.mocked(listen).mock.lastCall?.[0]).toBe("werkterm-tool-message");
});

it("sends only certificate settings that changed", () => {
  const next = { ...defaultSettings, certStoreFolder: "/certs", uiScale: 125 };
  expect(toolSettingsPatch(defaultSettings, { ...defaultSettings })).toEqual({});
  expect(toolSettingsPatch(defaultSettings, next)).toEqual({ certStoreFolder: "/certs" });
});

it("sends each tool only the settings and collections it uses", () => {
  const design = getDesign(defaultSettings.design);
  for (const tool of ["ascii", "ports", "keygen", "tunnels", "certificates"] as const) {
    const snapshot = toolSnapshotFor(tool, defaultSettings, design, [], [], []);
    expect(Object.keys(snapshot.settings).sort()).toEqual((tool === "certificates"
      ? ["design", "language", "uiScale", "iconSet", "certStoreFolder", "certOrgProfiles", "certOverviewView", "npmConnections"]
      : ["design", "language", "uiScale", "iconSet"]).sort());
    expect("sessions" in snapshot).toBe(tool === "certificates" || tool === "tunnels");
    expect("tunnels" in snapshot).toBe(tool === "tunnels");
    expect("tunnelStatuses" in snapshot).toBe(tool === "tunnels");
  }
});

it("keeps a second array update across snapshots that only acknowledge the first", () => {
  const connection: NpmConnection = {
    id: "local", name: "Local", transport: "https", host: "npm.example.test", port: 81,
    email: "admin@example.test", sessionId: null, pinnedSha256: null, allowHttp: false,
  };
  const pin = "a".repeat(64);
  const first = updateToolSettings(defaultSettings, {}, current => ({
    npmConnections: [...current.npmConnections, connection],
  }));
  const second = updateToolSettings(defaultSettings, first.pending, current => ({
    npmConnections: current.npmConnections.map(profile => ({ ...profile, pinnedSha256: pin })),
  }));
  expect(second.patch.npmConnections).toEqual([{ ...connection, pinnedSha256: pin }]);
  const firstSnapshot = { ...defaultSettings, ...first.patch };
  expect(toolSettingsPatch(firstSnapshot, { ...firstSnapshot, ...second.pending })).toEqual(second.patch);
  const secondSnapshot = { ...firstSnapshot, ...second.patch };
  expect(toolSettingsPatch(secondSnapshot, { ...secondSnapshot, ...second.pending })).toEqual({});
});
