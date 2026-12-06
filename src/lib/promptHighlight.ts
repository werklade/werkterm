export type PromptSpan = { start: number; end: number };

export type PromptMatch = {
  user: PromptSpan;
  at: PromptSpan;
  host: PromptSpan;
  path: PromptSpan | null;
};

const maxPromptColumn = 512;
const identity = String.raw`([A-Za-z_][A-Za-z0-9_.-]{0,31})@([A-Za-z0-9][A-Za-z0-9.-]{0,252}|\[[0-9A-Fa-f:.]+\])`;
const terminator = String.raw`[#$%>](?= |$)`;
const colonPrompt = new RegExp(String.raw`^(\([^()]*\) )?${identity}:([^\r\n]*?)${terminator}`);
const bracketPrompt = new RegExp(String.raw`^(\[)${identity} ([^\]\r\n]+)\]${terminator}`);

export function matchPrompt(line: string): PromptMatch | null {
  return promptAt(line);
}

/**
 * Matches a prompt starting at column zero, with the prompt character strictly
 * before cursorX when supplied. Leading spaces and unbracketed space-delimited
 * prompts such as "user@host ~ %" are unsupported.
 */
export function promptAt(line: string, cursorX?: number): PromptMatch | null {
  // Include the prompt character at column 512 and one lookahead character.
  const startOfLine = line.slice(0, maxPromptColumn + 2);
  const match = startOfLine.startsWith("[")
    ? bracketPrompt.exec(startOfLine)
    : colonPrompt.exec(startOfLine);
  if (!match) return null;

  const promptColumn = match[0].length - 1;
  if (promptColumn > maxPromptColumn || (cursorX !== undefined && promptColumn >= cursorX)) return null;

  const [, prefix = "", user, host, path] = match;
  if (host.startsWith("[")) {
    try {
      // The URL parser validates the IPv6 literal. Keep the original display text.
      new URL(`http://${host}/`);
    } catch {
      return null;
    }
  }

  const userEnd = prefix.length + user.length;
  const hostStart = userEnd + 1;
  const hostEnd = hostStart + host.length;
  const pathStart = hostEnd + 1;
  return {
    user: { start: prefix.length, end: userEnd },
    at: { start: userEnd, end: hostStart },
    host: { start: hostStart, end: hostEnd },
    path: path.length ? { start: pathStart, end: pathStart + path.length } : null,
  };
}
