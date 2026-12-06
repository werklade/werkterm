import { describe, expect, it } from "vitest";
import { parseSerialPermission, permissionMode, type SerialPermission, type FixOptions } from "./serialPermission";
const info: SerialPermission = { device: "/dev/ttyUSB0", group: "tty", username: "alice", guessed: false, already_member: false, os_id: "debian", os_id_like: "" };
const fixes: FixOptions = { options: [], missing: ["sudo"], install_hint: "apt install sudo", root_command: "usermod -aG 'tty' 'alice'" };
describe("serial permission decisions", () => {
  it("prioritizes existing membership", () => {
    expect(permissionMode({ ...info, already_member: true }, null)).toBe("member");
    expect(permissionMode({ ...info, already_member: true }, fixes)).toBe("member");
  });
  it("distinguishes loading, options and missing tools", () => {
    expect(permissionMode(info, null)).toBe("loading");
    expect(permissionMode(info, fixes)).toBe("missing");
    expect(permissionMode(info, { ...fixes, options: [{ label: "sudo + usermod", command: "sudo usermod -aG 'tty' 'alice'", needs_root_password: false }] })).toBe("options");
  });
  it("only accepts structured permission errors", () => {
    const args = Object.fromEntries(Object.entries(info).map(([key, value]) => [key, String(value)]));
    expect(parseSerialPermission("SERIAL_PERMISSION: " + JSON.stringify({ args }))).toEqual(info);
    for (const error of ["ordinary error", "SERIAL_PERMISSION", "SERIAL_PERMISSION: {", "SERIAL_PERMISSION: {}",
      'SERIAL_PERMISSION: {"args":{"device":"COM3"}}', "SERIAL_PERMISSION: " + JSON.stringify({ args: { ...args, guessed: "maybe" } })])
      expect(parseSerialPermission(error)).toBeNull();
  });
});
