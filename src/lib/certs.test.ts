import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  addSan, commonName, createCsr, csrErrorTarget, fetchChain, formatDateTime, MAX_SANS, openCertView, parsePort, removeSan, saveWithOverwrite, statusBadge,
  type CertView, type SanRow,
} from "./certs";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);
beforeEach(() => invokeMock.mockReset());

const view: CertView = { kind: "certificates", certificates: [], csr: null, contains_private_key: false, skipped_blocks: 0, chain_ordered: true };

describe("statusBadge", () => {
  const base = { days_left: 100, days_until_valid: null, not_before: 1_700_000_000 };
  it("shows a valid certificate in green", () => {
    expect(statusBadge({ ...base, status: "valid" })).toEqual({ tone: "ok", text: "Gültig" });
  });
  it("shows an expiring certificate in yellow with the remaining days", () => {
    expect(statusBadge({ ...base, status: "expiring", days_left: 5 })).toEqual({ tone: "warn", text: "Läuft in 5 Tagen ab" });
    expect(statusBadge({ ...base, status: "expiring", days_left: 1 }).text).toBe("Läuft in 1 Tag ab");
  });
  it("shows an expired certificate in red with the days since expiry", () => {
    expect(statusBadge({ ...base, status: "expired", days_left: -3 })).toEqual({ tone: "bad", text: "Abgelaufen seit 3 Tagen" });
    expect(statusBadge({ ...base, status: "expired", days_left: -1 }).text).toBe("Abgelaufen seit 1 Tag");
  });
  it("shows a not yet valid certificate in yellow with its start date", () => {
    const badge = statusBadge({ ...base, status: "not_yet_valid", days_until_valid: 4 });
    expect(badge.tone).toBe("warn");
    expect(badge.text).toBe(`Gültig ab ${formatDateTime(1_700_000_000)}`);
  });
});

describe("commonName", () => {
  it("extracts the CN and falls back to the subject", () => {
    expect(commonName("C=DE, O=Org, CN=example.com")).toBe("example.com");
    expect(commonName("CN=a\\, b,O=x")).toBe("a, b");
    expect(commonName("O=Only")).toBe("O=Only");
  });
});

describe("openCertView", () => {
  it("passes the source specific arguments", async () => {
    invokeMock.mockResolvedValue(view);
    await openCertView({ kind: "file", path: "C:\\a.pem" });
    await openCertView({ kind: "remote", id: 7, path: "/etc/a.pem" });
    await openCertView({ kind: "wsl", distro: "Ubuntu", path: "/etc/a.pem" });
    expect(invokeMock.mock.calls).toEqual([
      ["cert_view_file", { path: "C:\\a.pem", password: null }],
      ["cert_view_remote", { id: 7, path: "/etc/a.pem", password: null }],
      ["cert_view_wsl", { distro: "Ubuntu", path: "/etc/a.pem", password: null }],
    ]);
  });
  it("asks for the PKCS#12 password and retries with it", async () => {
    invokeMock.mockRejectedValueOnce("CERT_P12_PASSWORD_REQUIRED").mockRejectedValueOnce("CERT_P12_PASSWORD_WRONG").mockResolvedValueOnce(view);
    const source = { kind: "file", path: "/a.p12" } as const;
    expect(await openCertView(source)).toEqual({ kind: "password", wrong: false });
    expect(await openCertView(source, "bad")).toEqual({ kind: "password", wrong: true });
    expect(await openCertView(source, "good")).toEqual({ kind: "ok", view });
    expect(invokeMock.mock.calls.map(call => (call[1] as { password: string | null }).password)).toEqual([null, "bad", "good"]);
  });
  it("reports other errors as text", async () => {
    invokeMock.mockRejectedValueOnce("CERT_UNRECOGNISED");
    expect(await openCertView({ kind: "file", path: "/a.bin" })).toMatchObject({ kind: "error" });
  });
});

describe("csrErrorTarget", () => {
  it("maps backend field names to inputs", () => {
    expect(csrErrorTarget("country")).toEqual({ target: "country", message: "Land besteht aus zwei Buchstaben, zum Beispiel DE." });
    expect(csrErrorTarget("common_name")?.target).toBe("common_name");
    expect(csrErrorTarget("sans.dns")?.target).toBe("sans.dns");
    expect(csrErrorTarget("sans.ip")?.target).toBe("sans.ip");
    expect(csrErrorTarget("sans.email")?.target).toBe("sans.email");
    expect(csrErrorTarget("sans")?.target).toBe("sans");
    expect(csrErrorTarget("organizational_unit")?.message).toBe("Wert ist ungültig: höchstens 64 Zeichen, keine Steuerzeichen.");
  });
  it("leaves unknown details to the general error", () => {
    expect(csrErrorTarget("sans.kind")).toBeNull();
    expect(csrErrorTarget(undefined)).toBeNull();
  });
});

describe("createCsr", () => {
  const form = { common_name: "example.com", organization: " ", organizational_unit: "", locality: "", state: "", country: "de", email: "" };
  it("sends blank fields as null and SAN rows as given", async () => {
    invokeMock.mockResolvedValue({ pem: "PEM", subject: "CN=example.com", sans: [] });
    const sans: SanRow[] = [{ kind: "dns", value: "example.com" }];
    expect(await createCsr(3, form, sans)).toMatchObject({ kind: "ok" });
    expect(invokeMock).toHaveBeenCalledWith("cert_csr_create", {
      id: 3, sans, subject: { common_name: "example.com", organization: null, organizational_unit: null, locality: null, state: null, country: "de", email: null },
    });
  });
  it("maps CERT_CSR_INVALID details to the matching field", async () => {
    invokeMock.mockRejectedValueOnce('CERT_CSR_INVALID: {"detail":"country"}').mockRejectedValueOnce('CERT_CSR_INVALID: {"detail":"sans.ip"}');
    expect(await createCsr(3, form, [])).toMatchObject({ kind: "field", target: "country" });
    expect(await createCsr(3, form, [])).toMatchObject({ kind: "field", target: "sans.ip" });
  });
  it("keeps other failures as a general error", async () => {
    invokeMock.mockRejectedValueOnce('CERT_CSR_INVALID: {"detail":"sans.kind"}').mockRejectedValueOnce("CERT_KEY_MISSING");
    expect(await createCsr(3, form, [])).toMatchObject({ kind: "error" });
    expect(await createCsr(3, form, [])).toMatchObject({ kind: "error" });
  });
});

describe("SAN list", () => {
  it("adds trimmed values and ignores blanks and duplicates", () => {
    let rows = addSan([], "dns", "  example.com ");
    expect(rows).toEqual([{ kind: "dns", value: "example.com" }]);
    rows = addSan(rows, "dns", "   ");
    rows = addSan(rows, "dns", "EXAMPLE.com");
    expect(rows).toHaveLength(1);
    rows = addSan(rows, "email", "example.com");
    expect(rows).toHaveLength(2);
  });
  it("removes by index", () => {
    const rows: SanRow[] = [{ kind: "dns", value: "a" }, { kind: "ip", value: "1.1.1.1" }, { kind: "email", value: "x@y.z" }];
    expect(removeSan(rows, 1).map(row => row.value)).toEqual(["a", "x@y.z"]);
  });
  it("stops at the limit", () => {
    let rows: SanRow[] = [];
    for (let index = 0; index < MAX_SANS + 5; index++) rows = addSan(rows, "dns", `host${index}.example.com`);
    expect(rows).toHaveLength(MAX_SANS);
    expect(addSan(rows, "dns", "more.example.com")).toHaveLength(MAX_SANS);
  });
});

describe("saveWithOverwrite", () => {
  it("saves directly when the file is new", async () => {
    const save = vi.fn().mockResolvedValue(undefined);
    expect(await saveWithOverwrite(save, async () => true)).toBe("saved");
    expect(save.mock.calls).toEqual([[false]]);
  });
  it("asks before overwriting and honours the answer", async () => {
    const exists = () => Promise.reject('EXISTS: {"args":{"name":"a.pem"}}');
    const yes = vi.fn().mockImplementationOnce(exists).mockResolvedValueOnce(undefined);
    expect(await saveWithOverwrite(yes, async () => true)).toBe("saved");
    expect(yes.mock.calls).toEqual([[false], [true]]);
    const no = vi.fn().mockImplementationOnce(exists);
    expect(await saveWithOverwrite(no, async () => false)).toBe("cancelled");
    expect(no).toHaveBeenCalledTimes(1);
  });
  it("rethrows other errors", async () => {
    await expect(saveWithOverwrite(() => Promise.reject("CERT_FAILED"), async () => true)).rejects.toBe("CERT_FAILED");
  });
});

describe("server check", () => {
  it("validates ports", () => {
    expect([parsePort("443"), parsePort(" 8443 "), parsePort("0"), parsePort("65536"), parsePort("12a"), parsePort("")]).toEqual([443, 8443, null, null, null, null]);
  });
  it("sends the SNI name only when given", async () => {
    invokeMock.mockResolvedValue({});
    await fetchChain(" example.com ", 443, "  ");
    await fetchChain("192.0.2.1", 8443, "www.example.com");
    expect(invokeMock.mock.calls).toEqual([
      ["cert_fetch_chain", { host: "example.com", port: 443, serverName: null }],
      ["cert_fetch_chain", { host: "192.0.2.1", port: 8443, serverName: "www.example.com" }],
    ]);
  });
});
