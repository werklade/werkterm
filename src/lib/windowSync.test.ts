import { expect, it, vi } from "vitest";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { isToolWindowGone, listenMainMessages, listenToolMessages, rollbackToolSettings, sendToTool, sendToolMessage, toolSettingsPatch, toolSnapshotFor, updateToolSettings } from "./windowSync";
import { getDesign } from "./designs";
import { defaultSettings } from "./settings";
import type { NpmConnection } from "./npm";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  Channel: class {
    constructor(public onmessage: (message: unknown) => void) {}
  },
}));

it("delivers main messages through the subscribing window's IPC channel", async () => {
  const receive = vi.fn();
  await listenMainMessages(receive);
  const [command, args] = vi.mocked(invoke).mock.lastCall!;
  expect(command).toBe("tool_window_subscribe");
  expect(Object.keys(args!)).toEqual(["channel"]);
  const messages = [
    { kind: "closing" },
    { kind: "certificate-source", request: { key: 1, source: { type: "file", path: "/cert.pem" } } },
    { kind: "reopen" },
  ];
  for (const message of messages) {
    (args as { channel: { onmessage: (message: unknown) => void } }).channel.onmessage(message);
  }
  expect(receive.mock.calls).toEqual(messages.map(message => [message]));
  await sendToTool("tool-certificates", { kind: "closing" }, "transfer-1");
  expect(invoke).toHaveBeenLastCalledWith("tool_window_send", {
    target: "tool-certificates", message: { kind: "closing" }, generation: "transfer-1",
  });
});

it("recognizes only closed or replaced tool windows as gone", () => {
  expect(isToolWindowGone("Tool window is closed")).toBe(true);
  expect(isToolWindowGone(new Error("Tool window has changed"))).toBe(true);
  expect(isToolWindowGone("Tool window is not subscribed")).toBe(false);
  expect(isToolWindowGone("Channel closed")).toBe(false);
  expect(isToolWindowGone(undefined)).toBe(false);
});

it("pulls queued tool messages on payload-free notifications and serializes overlapping pulls", async () => {
  await sendToolMessage({ kind: "dock", draft: null });
  expect(invoke).toHaveBeenLastCalledWith("tool_window_message", { message: { kind: "dock", draft: null } });
  const unlisten = vi.fn();
  const receive = vi.fn();
  const reportError = vi.fn();
  vi.mocked(listen).mockResolvedValueOnce(unlisten);
  let resolveFirst!: (batch: unknown) => void;
  const first = new Promise<unknown>(resolve => { resolveFirst = resolve; });
  const ready = { kind: "ready" };
  const dock = { kind: "dock", draft: null };
  vi.mocked(invoke)
    .mockReturnValueOnce(first)
    .mockResolvedValueOnce([{ source: "tool-certificates", generation: "2", message: dock }]);
  const stop = await listenToolMessages(receive, reportError);
  const [event, notify, options] = vi.mocked(listen).mock.lastCall!;
  expect(event).toBe("werkterm-tool-message");
  expect(options?.target).toEqual({ kind: "WebviewWindow", label: "main" });
  expect(invoke).toHaveBeenLastCalledWith("tool_window_pull");
  const calls = vi.mocked(invoke).mock.calls.length;
  notify({ event, id: 1, payload: null });
  notify({ event, id: 1, payload: null });
  expect(invoke).toHaveBeenCalledTimes(calls);
  resolveFirst([{ source: "tool-ports", generation: "1", message: ready }]);
  await vi.waitFor(() => expect(receive.mock.calls).toEqual([[ready, "tool-ports", "1"], [dock, "tool-certificates", "2"]]));
  expect(invoke).toHaveBeenCalledTimes(calls + 1);
  expect(reportError).not.toHaveBeenCalled();
  stop();
  expect(unlisten).toHaveBeenCalledOnce();
});

it("rolls back only fields that still belong to the rejected patch", () => {
  const failed = { certStoreFolder: "/unsaved", npmConnections: [] };
  const first = Symbol();
  const second = Symbol();
  const versions = new Map<keyof typeof failed, symbol>([
    ["certStoreFolder", second], ["npmConnections", first],
  ]);
  // A newer edit can end up with the exact same value.
  expect(rollbackToolSettings(failed, versions, failed, first)).toEqual({ certStoreFolder: "/unsaved" });
  expect(rollbackToolSettings({ certStoreFolder: "/unsaved" }, versions, failed, second)).toEqual({});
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
      ? ["design", "language", "uiScale", "iconSet", "certStoreFolder", "certOrgProfiles", "certProfileAssignments", "certOverviewView", "npmConnections", "serverConnections"]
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
