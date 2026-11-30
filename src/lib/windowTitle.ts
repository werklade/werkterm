import { t } from "../i18n/core";
import type { UpdateChannelSetting } from "./settings";

interface WindowTitleDeps {
  getVersion: () => Promise<string>;
  updateInfo: (setting: UpdateChannelSetting) => Promise<{ channel: string }>;
  setTitle: (title: string) => Promise<void>;
}

export function formatWindowTitle(version: string, channel: string): string {
  return t("window.title", { version, channel });
}

export async function applyWindowTitle(
  setting: UpdateChannelSetting,
  deps: WindowTitleDeps,
  isCurrent: () => boolean,
): Promise<void> {
  let version: string;
  try {
    version = await deps.getVersion();
  } catch {
    return;
  }

  let channel: string = setting;
  try {
    channel = (await deps.updateInfo(setting)).channel;
  } catch {
    // Keep the configured channel if update info is unavailable.
  }

  if (!isCurrent()) return;
  try {
    await deps.setTitle(formatWindowTitle(version, channel));
  } catch {
    // The native title update is best effort.
  }
}
