import { describe, expect, it } from "vitest";
import { errorText } from "./backendError";
import { npmErrorKind, npmState, validateConnection, type NpmConnection } from "./npm";
import type { SavedSession } from "./sessions";
import { defaultSettings, interpretLoaded, localOnlyKeys, mergeSettings, normalizeSettings, serializeSettings } from "./settings";

const connection: NpmConnection = {
  id: "npm-1", name: "Home", transport: "https", host: "npm.example.test", port: 443,
  sessionId: null, email: "ops@example.test", pinnedSha256: null, allowHttp: false,
};
const session: SavedSession = {
  id: "ssh-1", name: "Gateway", folder: "", kind: "ssh", host: "gateway.test", port: 22,
  user: null, auth: { type: "default" }, source: null,
};

describe("device-local NPM settings", () => {
  it("drops invalid and duplicate connections and strips extra properties", () => {
    const npmConnections = [null, [], { ...connection, id: "bad id" }, { ...connection, email: "" },
      { ...connection, port: 70000 }, { ...connection, transport: "http" }, { ...connection, host: "bad host" },
      { ...connection, transport: "ssh" }, { ...connection, pinnedSha256: "invalid" },
      { ...connection, password: "discard" }, { ...connection, name: "duplicate" }];
    expect(normalizeSettings({ npmConnections }).npmConnections).toEqual([connection]);
    expect(normalizeSettings({ npmConnections: "invalid" }).npmConnections).toEqual([]);
  });

  it("keeps the first 20 valid entries", () => {
    const entries = Array.from({ length: 25 }, (_, index) => ({ ...connection, id: String(index) }));
    expect(normalizeSettings({ npmConnections: [null, ...entries] }).npmConnections).toEqual(entries.slice(0, 20));
  });

  it("preserves connections on this device when loading or merging shared settings", () => {
    const mine = { ...defaultSettings, npmConnections: [connection] };
    const theirs = { ...defaultSettings, npmConnections: [{ ...connection, id: "remote" }] };
    expect(localOnlyKeys).toContain("npmConnections");
    expect(JSON.parse(serializeSettings(mine))).not.toHaveProperty("npmConnections");
    expect(interpretLoaded(JSON.stringify(theirs), JSON.stringify(mine))).toMatchObject({ ok: true, settings: { npmConnections: [connection] } });
    expect(mergeSettings(defaultSettings, mine, theirs).npmConnections).toEqual([connection]);
  });
});

describe("validateConnection", () => {
  it.each([
    [{ name: " " }, "npm.validation.name"],
    [{ transport: "ssh", sessionId: null }, "error.NPM_SESSION_MISSING"],
    [{ transport: "ssh", sessionId: "telnet-1" }, "error.NPM_SESSION_MISSING"],
    [{ host: "" }, "npm.validation.host"],
    [{ host: "bad host" }, "npm.validation.host"],
    [{ port: 0 }, "npm.validation.port"],
    [{ port: 65536 }, "npm.validation.port"],
    [{ port: 1.5 }, "npm.validation.port"],
    [{ email: "" }, "npm.validation.email"],
    [{ email: "username" }, "npm.validation.email"],
    [{ transport: "http" }, "error.NPM_HTTP_NOT_ALLOWED"],
  ] satisfies [Partial<NpmConnection>, string][])("rejects %o", (patch, expected) => {
    expect(validateConnection({ ...connection, ...patch }, [session, { ...session, id: "telnet-1", kind: "telnet" }])).toBe(expected);
  });

  it("accepts HTTPS, an existing SSH session and explicitly allowed HTTP", () => {
    expect(validateConnection(connection, [])).toBe("");
    expect(validateConnection({ ...connection, transport: "ssh", sessionId: session.id, host: "localhost", port: 81 }, [session])).toBe("");
    expect(validateConnection({ ...connection, transport: "http", port: 65535, allowHttp: true }, [])).toBe("");
  });
});

describe("npmState", () => {
  const now = 1_800_000_000;
  it.each([
    [null, "unknown", null],
    [now - 1, "expired", -1],
    [now, "expiring", 0],
    [now + 30 * 86400, "expiring", 30],
    [now + 31 * 86400, "valid", 31],
  ])("classifies expiry %s", (expiresOn, kind, daysLeft) => {
    expect(npmState({ expiresOn }, now)).toMatchObject({ kind, daysLeft });
  });
});

describe("npmErrorKind", () => {
  const sha256 = "ab".repeat(32);
  it.each([
    ["NPM_2FA_REQUIRED", "twoFactor"], ["NPM_2FA_FAILED", "twoFactor"],
    ["NPM_PASSWORD_MISSING", "passwordMissing"], ["NPM_AUTH_FAILED", "authFailed"],
  ])("classifies %s", (error, kind) => expect(npmErrorKind(error)).toEqual({ kind }));

  it("extracts the TLS args from the wire format and requires a valid pin", () => {
    const reason = "nameMismatch";
    expect(npmErrorKind(new Error(`NPM_TLS_UNTRUSTED: ${JSON.stringify({ args: { sha256, reason } })}`))).toEqual({ kind: "untrusted", sha256, reason });
    expect(npmErrorKind(`NPM_TLS_CHANGED: ${JSON.stringify({ args: { sha256 } })}`)).toEqual({ kind: "changed", sha256 });
    expect(npmErrorKind('NPM_TLS_CHANGED: {"args":{"sha256":"invalid"}}')).toEqual({ kind: "other" });
    expect(errorText('NPM_BAD_STATUS: {"args":{"status":502}}')).toContain("502");
  });
});
