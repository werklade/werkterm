import { describe, expect, it } from "vitest";
import { shellQuote, type QuoteShell } from "./shellQuote";

describe("shellQuote", () => {
  it.each([
    ["/tmp/a+b-c:@Name_9%.,=x", "/tmp/a+b-c:@Name_9%.,=x"],
    ["/tmp/a b", "'/tmp/a b'"],
    ["/tmp/it's", String.raw`'/tmp/it'\''s'`],
    ["/tmp/$HOME`echo`", "'/tmp/$HOME`echo`'"],
    ["/tmp/Grüße", "'/tmp/Grüße'"],
    ["-option", "./-option"],
    ["-two words", "'./-two words'"],
    ["/-option", "/-option"],
    ["", "''"],
  ])("quotes POSIX argument %j", (path, expected) => {
    expect(shellQuote(path, "posix")).toBe(expected);
  });

  it("uses PowerShell literal strings and doubles embedded single quotes", () => {
    expect(shellQuote("C:\\Grüße\\a b's $value`quote", "powershell")).toBe("'C:\\Grüße\\a b''s $value`quote'");
    expect(shellQuote("C:\\simple", "powershell")).toBe("'C:\\simple'");
  });

  it("double-quotes cmd arguments and refuses embedded double quotes", () => {
    expect(shellQuote("C:\\Grüße\\a b's $value`quote", "cmd")).toBe('"C:\\Grüße\\a b\'s $value`quote"');
    expect(shellQuote('C:\\bad"name', "cmd")).toBeNull();
    // cmd expands %VAR% and !VAR! even inside double quotes.
    expect(shellQuote("C:\\%USERNAME%.txt", "cmd")).toBeNull();
    expect(shellQuote("C:\\wow!a^b!.txt", "cmd")).toBeNull();
  });

  it.each<QuoteShell>(["posix", "powershell", "cmd"])("rejects C0, DEL, and C1 control characters for %s", shell => {
    for (const code of [...Array.from({ length: 32 }, (_, index) => index), ...Array.from({ length: 33 }, (_, index) => 0x7f + index)]) {
      expect(shellQuote(`/file${String.fromCharCode(code)}name`, shell)).toBeNull();
    }
  });
});
