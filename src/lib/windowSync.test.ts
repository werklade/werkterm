import { expect, it, vi } from "vitest";
import { listen } from "@tauri-apps/api/event";
import { listenWindowMessages, toolSettingsPatch } from "./windowSync";
import { defaultSettings } from "./settings";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(), emitTo: vi.fn() }));

it("ignores echoes and other tool windows while accepting messages from main", async () => {
  const receive = vi.fn();
  await listenWindowMessages("tool-certificates", receive);
  const [, dispatch, options] = vi.mocked(listen).mock.calls[0];
  const message = { kind: "ready" };
  for (const source of ["tool-certificates", "tool-ports", "main"]) {
    dispatch({ event: "werkterm-tool-sync", id: 1, payload: { message, source } });
  }
  expect(options?.target).toEqual({ kind: "WebviewWindow", label: "tool-certificates" });
  expect(receive.mock.calls).toEqual([[message, "main"]]);
});

it("sends only certificate settings that changed", () => {
  expect(toolSettingsPatch(defaultSettings, { ...defaultSettings })).toEqual({});
  expect(toolSettingsPatch(defaultSettings, { ...defaultSettings, certStoreFolder: "/certs", uiScale: 125 }))
    .toEqual({ certStoreFolder: "/certs" });
});
