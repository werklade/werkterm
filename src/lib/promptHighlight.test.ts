import { describe, expect, it } from "vitest";
import { matchPrompt, promptAt } from "./promptHighlight";

describe("matchPrompt", () => {
  it.each([
    ["root@hungry-williamson:~# ls", 0, 4, 22, 24],
    ["alice@web1.example.test:/var/www$ ", 0, 5, 23, 32],
    ["user@10.0.0.5:~/a b$ ", 0, 4, 13, 19],
    ["[root@db1 ~]# ", 1, 5, 9, 11],
    ["[user@db1 /etc/nginx]$ ", 1, 5, 9, 20],
    ["(venv) user@host:~/p$ ", 7, 11, 16, 20],
    ["user@[::1]:~$ ", 0, 4, 10, 12],
    ["user@host:/path%", 0, 4, 9, 15],
    ["user@host:~> ", 0, 4, 9, 11],
    ["[_u-1.name@[::ffff:192.0.2.1] ~/a b]#", 1, 10, 29, 35],
  ])("returns exact spans for %j", (line, userStart, at, hostEnd, pathEnd) => {
    expect(matchPrompt(line)).toEqual({
      user: { start: userStart, end: at },
      at: { start: at, end: at + 1 },
      host: { start: at + 1, end: hostEnd },
      path: { start: hostEnd + 1, end: pathEnd },
    });
  });

  it("matches an empty colon path with a null span", () => {
    expect(matchPrompt("user@host:$")).toEqual({
      user: { start: 0, end: 4 },
      at: { start: 4, end: 5 },
      host: { start: 5, end: 9 },
      path: null,
    });
  });

  it.each([
    "admin@example.test",
    "Contact admin@example.test: now",
    "scp user@host:/tmp/x .",
    "ssh root@host",
    "https://user@host:443/x",
    "  root@host:~# ",
    "user@host ~ %",
    "user@host:",
    "user@host:~$ls",
    "user@@host:~$ ",
    "1user@host:~$ ",
    "user@-host:~$ ",
    "user@[:::1]:~$ ",
    "user@[127.0.0.1]:~$ ",
    "[user@host ~# ",
    "[user@host ]# ",
    "(venv) (other) user@host:~$ ",
    "(venv) [user@host ~]$ ",
    `${"u".repeat(33)}@host:~$ `,
    `user@${"h".repeat(254)}:~$ `,
  ])("rejects %j", (line) => {
    expect(matchPrompt(line)).toBeNull();
  });

  it("allows column 512 but rejects later prompt characters", () => {
    const path = "x".repeat(502);
    expect(matchPrompt(`user@host:${path}$`)?.path).toEqual({ start: 10, end: 512 });
    expect(matchPrompt(`user@host:${path}$ ${"x".repeat(2000)}`)).not.toBeNull();
    expect(matchPrompt(`user@host:${path}$x`)).toBeNull();
    expect(matchPrompt(`user@host:${path}x$ `)).toBeNull();
    expect(matchPrompt(`user@host:${"x".repeat(10000)}$ `)).toBeNull();
  });
});

describe("promptAt", () => {
  it("requires the prompt character to be strictly before the cursor", () => {
    const line = "user@host:~$ ls";
    expect(promptAt(line, 11)).toBeNull();
    expect(promptAt(line, 12)).toEqual(matchPrompt(line));
    expect(promptAt(line)).toEqual(matchPrompt(line));
  });
});
