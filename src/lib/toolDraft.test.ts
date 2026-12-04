import { expect, it, vi } from "vitest";
import { KEY_CHOICES } from "./certs";
import { collectToolDraft, createToolDraft, normalizeToolDraft, seedToolDraft, ToolDraftTooLarge } from "./toolDraft";

it("seeds matching types and honors custom validation", () => {
  const initial = { query: "", extended: "yes", bits: 2048, editing: null };
  expect(seedToolDraft(initial, "query", "default")).toBe("");
  expect(seedToolDraft(initial, "extended", false)).toBe(false);
  expect(seedToolDraft(initial, "missing", 443)).toBe(443);
  expect(seedToolDraft(initial, "bits", 3072, value => value === 4096)).toBe(3072);
  expect(seedToolDraft({ bits: 4096 }, "bits", 3072, value => value === 4096)).toBe(4096);
  expect(seedToolDraft(initial, "editing", {})).toEqual({});
});

it("collects the latest registered values and removes unmounted fields", () => {
  const instance = createToolDraft({ query: "initial" });
  let query = "before";
  const unregister = instance.register("query", () => query);
  instance.register("extended", () => false);
  const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
  const duplicate = instance.register("query", () => "duplicate");
  expect(error).toHaveBeenCalledExactlyOnceWith("Duplicate tool draft field: query");
  error.mockRestore();
  // Releasing the ignored duplicate must not remove the first registration.
  duplicate();
  query = "after";
  expect(instance.collect()).toEqual({ query: "after", extended: false });
  unregister();
  expect(instance.collect()).toEqual({ extended: false });
});

it("ignores an own __proto__ key and fields of other tools", () => {
  const fields = JSON.parse('{"__proto__": {"query": "polluted"}, "query": "space"}') as Record<string, unknown>;
  expect(Object.prototype.hasOwnProperty.call(fields, "__proto__")).toBe(true);
  const draft = normalizeToolDraft("ascii", { version: 1, tool: "ascii", fields });
  expect(draft?.fields).toEqual({ query: "space" });
  expect(Object.getPrototypeOf(draft!.fields)).toBe(Object.prototype);
  expect(Object.prototype.hasOwnProperty.call(draft!.fields, "__proto__")).toBe(false);
  expect(normalizeToolDraft("ports", {
    version: 1, tool: "ports", fields: { query: "22", "request.domain": "example.com" },
  })?.fields).toEqual({ query: "22" });
});

it("accepts only key choices the request form offers", () => {
  const read = (keyId: unknown) => normalizeToolDraft("certificates", { version: 1, tool: "certificates", fields: { "request.keyId": keyId } })?.fields;
  for (const choice of KEY_CHOICES) expect(read(choice.id)).toEqual({ "request.keyId": choice.id });
  expect(read("rsa1024")).toEqual({});
  expect(read("")).toEqual({});
});

it("ignores the wrong tool or version and drops invalid fields and unknown properties", () => {
  const draft = { version: 1, tool: "ports", fields: { query: 82, sort: { key: "port", ascending: true, extra: "x" }, unknown: 1 } };
  expect(normalizeToolDraft("ascii", draft)).toBeNull();
  expect(normalizeToolDraft("ports", { ...draft, version: 2 })).toBeNull();
  expect(normalizeToolDraft("ports", draft)?.fields).toEqual({ sort: { key: "port", ascending: true } });
  expect(normalizeToolDraft("ports", { ...draft, fields: { sort: { key: "invalid", ascending: true } } })?.fields).toEqual({});
  expect(normalizeToolDraft("certificates", {
    version: 1, tool: "certificates", fields: {
      "view.source": { kind: "wsl", path: "/current.pem", distro: "Ubuntu" },
      "request.extraNames": ["example.com", false],
      "request.org": { organization: "Example" },
    },
  })?.fields).toEqual({ "view.source": { kind: "wsl", path: "/current.pem", distro: "Ubuntu" } });
});

it("restores an incomplete tunnel editor with public bind approval cleared", () => {
  const editing = {
    id: "", name: "Incomplete tunnel", kind: "local", session_id: "",
    bind_address: "0.0.0.0", bind_port: 0, target_host: "", target_port: null,
    autostart: false, reconnect: true, allow_public: true,
  };
  const draft = { version: 1, tool: "tunnels", fields: { editing } };
  expect(normalizeToolDraft("tunnels", draft)?.fields.editing).toEqual({ ...editing, allow_public: false });
  expect(normalizeToolDraft("tunnels", { ...draft, fields: { editing: { ...editing, bind_port: "0" } } })?.fields).toEqual({});
});

it("rejects collection above 64 KiB of UTF-8 JSON", () => {
  const instance = createToolDraft();
  const overhead = JSON.stringify({ version: 1, tool: "ascii", fields: { query: "" } }).length;
  let query = "x".repeat(64 * 1024 - overhead);
  instance.register("query", () => query);
  const discarded = { huge: "x".repeat(64 * 1024), bigint: 1n };
  instance.register("unknown", () => discarded);
  expect(collectToolDraft("ascii", instance)?.fields.query).toBe(query);
  expect(normalizeToolDraft("ascii", { version: 1, tool: "ascii", fields: instance.collect() })?.fields).toEqual({ query });
  query += "x";
  expect(() => collectToolDraft("ascii", instance)).toThrow(ToolDraftTooLarge);
  query = "é".repeat(32 * 1024);
  expect(() => collectToolDraft("ascii", instance)).toThrow(ToolDraftTooLarge);
});

it("reports a serialization failure separately from an oversized draft", () => {
  const instance = createToolDraft();
  const names = Object.assign(["example.com"], {
    toJSON() { throw new Error("Serialization failed"); },
  });
  instance.register("request.extraNames", () => names);
  const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
  try {
    expect(collectToolDraft("certificates", instance)).toBeNull();
    expect(error).toHaveBeenCalledWith("Could not serialize tool draft", expect.any(Error));
  } finally {
    error.mockRestore();
  }
});

it("excludes secret fields, including extra properties of allowlisted objects", () => {
  const secrets = [
    "password", "repeat", "keygen.password", "keygen.repeat", "request.passphrase", "request.repeat",
    "view.password", "pfxPassword", "pfxRepeat", "keyPass", "npm.password", "keyPassphrase", "twoFactorCode",
  ];
  const instance = createToolDraft();
  for (const key of secrets) instance.register(key, () => "secret");
  instance.register("comment", () => "work key");
  instance.register("request.domain", () => "example.com");
  instance.register("view.source", () => ({ kind: "file", path: "/example.p12", password: "secret" }));
  expect(collectToolDraft("keygen", instance)?.fields).toEqual({ comment: "work key" });
  expect(collectToolDraft("certificates", instance)?.fields).toEqual({
    "request.domain": "example.com", "view.source": { kind: "file", path: "/example.p12" },
  });
});
