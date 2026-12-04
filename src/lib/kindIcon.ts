export type ConnectionKind = "ssh" | "telnet" | "serial" | "local" | "wsl" | "editor" | "diff" | "folderDiff" | "tool";
export function kindIcon(kind: string, shell = "", profile?: string): "ssh" | "telnet" | "serial" | "powershell" | "windows" | "tux" | "edit" | "terminal" {
  if (kind === "ssh" || kind === "telnet" || kind === "serial") return kind;
  if (kind === "editor" || kind === "diff" || kind === "folderDiff") return "edit";
  if (kind === "wsl") return "tux";
  if (kind === "local" && profile) {
    const base = profile.startsWith("admin:") ? profile.slice("admin:".length) : profile;
    if (base === "powershell" || base.startsWith("pwsh:")) return "powershell";
    if (base === "cmd") return "terminal";
  }
  if (kind === "local") {
    if (/powershell|pwsh/i.test(shell)) return "powershell";
    if (/(^|[/\\])cmd(?:\.exe)?$/i.test(shell)) return "windows";
    if (/bash/i.test(shell)) return "tux";
  }
  return "terminal";
}
