import { useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Settings } from "./settings";

// Asked once per window; false until the answer is there and when it fails.
let detected = false, asked = false;
const listeners = new Set<() => void>();
function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  if (!asked) {
    asked = true;
    void invoke<boolean>("virtual_machine").then(value => { detected = value === true; listeners.forEach(notify => notify()); }).catch(() => { /* Treated as a real computer. */ });
  }
  return () => { listeners.delete(listener); };
}
/** Whether Werkterm runs in a virtual machine under Linux (#90). */
export const useVirtualMachine = (): boolean => useSyncExternalStore(subscribe, () => detected);
/** Whether the Tux walker may start by itself after the idle time: in a virtual machine only when the user allows it (#90). */
export const tuxStartsByItself = (settings: Pick<Settings, "tuxEnabled" | "tuxInVm">, virtualMachine: boolean): boolean => settings.tuxEnabled && (!virtualMachine || settings.tuxInVm);
