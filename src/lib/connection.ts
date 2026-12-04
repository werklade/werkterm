import { defaultSerial, type SerialConfig } from "./sessions";
import { parseQuickConnect } from "./quickConnect";
import { t } from "../i18n";
export function connectionTitle(kind: string, target: string, config?: SerialConfig | null, name?: string): string {
  if (name) return name;
  if (kind === "serial") return `${config?.device ?? ""}@${config?.baud ?? 115200}`;
  const parsed = parseQuickConnect(target);
  if (!parsed) return target;
  return kind === "telnet" ? `${parsed.host.includes(":") ? `[${parsed.host}]` : parsed.host}:${parsed.port}` : `${parsed.user ?? ""}@${parsed.host}`;
}
/** What a quick-connect target opens: kind, serial settings and tab title; null when connect rejects the target. */
export function quickTab(target: string) {
  const parsed = parseQuickConnect(target);
  if (!parsed) return null;
  const kind = parsed.kind ?? "ssh";
  const serial: SerialConfig | undefined = kind === "serial" ? { ...defaultSerial, device: parsed.host, baud: parsed.baud ?? 115200 } : undefined;
  return { parsed, kind, serial, title: connectionTitle(kind, target, serial) };
}
export function connectionStatus(kind: string, config?: SerialConfig | null): string {
  if (kind === "telnet") return t("connection.telnetUnencrypted");
  if (kind !== "serial" || !config) return "";
  return `${config.device} ${config.baud} ${config.data_bits}${({ none: "N", odd: "O", even: "E" })[config.parity]}${config.stop_bits}`;
}
