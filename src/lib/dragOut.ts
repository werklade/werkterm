import { invoke } from "@tauri-apps/api/core";

export { localChild } from "./paths";

export function checkDragOutNames(names: string[]): Promise<void> {
  return invoke("drag_out_check_names", { names });
}

export function discardDragOut(dir: string): Promise<void> {
  return invoke("drag_out_discard", { dir });
}

export function prepareDragOut(): Promise<string> {
  return invoke("drag_out_prepare");
}

export function startDragOut(paths: string[]): Promise<void> {
  return invoke("drag_out_start", { paths });
}
