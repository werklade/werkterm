export type QuoteShell = "posix" | "powershell" | "cmd";

/** Quote a single shell argument, or return null if it cannot be inserted. */
export function shellQuote(path: string, shell: QuoteShell): string | null {
  if (/[\x00-\x1f\x7f-\x9f]/.test(path)) return null;

  // cmd expands %VAR% (and !VAR! with delayed expansion) even inside double quotes.
  if (shell === "cmd") return /["%!]/.test(path) ? null : `"${path}"`;
  if (shell === "powershell") return `'${path.replace(/['‘’‚‛]/g, quote => quote + quote)}'`;

  const argument = path.startsWith("-") ? "./" + path : path;
  return /^[A-Za-z0-9_./+:@%,=\-]+$/.test(argument) ? argument : `'${argument.replace(/'/g, "'\\''")}'`;
}
