import { afterEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { ReactElement } from "react";
import type { CertInfo, CertView, FetchResult, SanRow } from "../lib/certs";
import type { DirEntry } from "../lib/fs";
import { BrowserContextMenu } from "./BrowserContextMenu";
import { CertificateCard, CertViewResult, FetchResultView, StatusBadge } from "./CertificateCard";
import { CertificateTool } from "./CertificateTool";
import { SanEditor } from "./CertificateKeyTool";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/api/path", () => ({ join: vi.fn() }));
afterEach(() => vi.unstubAllGlobals());

const noop = () => undefined;
const cert = (patch: Partial<CertInfo> = {}): CertInfo => ({
  parse_error: false, subject: "C=DE, O=Example, CN=example.com", issuer: "CN=Example CA", serial: "01:02", version: 3,
  not_before: 1_700_000_000, not_after: 1_800_000_000, status: "valid", days_left: 400, days_until_valid: null,
  sans: ["DNS:example.com", "DNS:www.example.com"], sans_truncated: false, subject_key_id: "AA:BB", authority_key_id: "CC:DD",
  key_usage: ["digitalSignature"], extended_key_usage: ["serverAuth"], is_ca: false, path_len: null,
  public_key: "RSA 2048 Bit", signature_algorithm: "sha256WithRSAEncryption", self_signed: "no", sha1: "11:22", sha256: "33:44", ...patch,
});
const render = (element: ReactElement) => renderToStaticMarkup(element);

describe("status badge", () => {
  it("renders each status with its text and tone", () => {
    const cases: [Partial<CertInfo>, string, string][] = [
      [{ status: "valid" }, "cert-badge-ok", "Gültig"],
      [{ status: "expiring", days_left: 12 }, "cert-badge-warn", "Läuft in 12 Tagen ab"],
      [{ status: "expired", days_left: -40 }, "cert-badge-bad", "Abgelaufen seit 40 Tagen"],
      [{ status: "not_yet_valid", days_until_valid: 3 }, "cert-badge-warn", "Gültig ab "],
    ];
    for (const [patch, className, text] of cases) {
      const html = render(<StatusBadge cert={cert(patch)} />);
      expect(html).toContain(className);
      expect(html).toContain(text);
    }
  });
});

describe("certificate card", () => {
  it("shows the common name as title and the details", () => {
    const html = render(<CertificateCard cert={cert()} index={0} total={1} onCopy={noop} />);
    expect(html).toContain("<h3>example.com</h3>");
    for (const text of ["Inhaber", "Aussteller", "DNS:www.example.com", "digitalSignature", "serverAuth", "sha256WithRSAEncryption", "33:44", "11:22", "AA:BB", "CC:DD"]) expect(html).toContain(text);
    expect(html).toContain("Nein");
    expect(html).not.toContain("Zertifikat 1 von 1");
  });
  it("notes truncated SAN lists and the position within a chain", () => {
    const html = render(<CertificateCard cert={cert({ sans_truncated: true, is_ca: true, path_len: 0, self_signed: "verified" })} index={1} total={3} onCopy={noop} />);
    expect(html).toContain("…weitere nicht angezeigt");
    expect(html).toContain("Zertifikat 2 von 3");
    expect(html).toContain("Ja, Pfadlänge höchstens 0");
    expect(html).toContain("Ja, Signatur geprüft");
  });
  it("shows only the fingerprints of an unreadable certificate", () => {
    const html = render(<CertificateCard cert={cert({ parse_error: true, subject: "", sans: [] })} index={0} total={1} onCopy={noop} />);
    expect(html).toContain("Zertifikat nicht lesbar");
    expect(html).toContain("33:44");
    expect(html).not.toContain("Aussteller");
    expect(html).not.toContain("cert-badge");
  });
  it("escapes markup in certificate fields", () => {
    const html = render(<CertificateCard cert={cert({ subject: "CN=<img src=x onerror=alert(1)>" })} index={0} total={1} onCopy={noop} />);
    expect(html).not.toContain("<img");
    expect(html).toContain("&lt;img");
  });
});

describe("viewed file", () => {
  const view = (patch: Partial<CertView> = {}): CertView => ({ kind: "certificates", certificates: [cert()], csr: null, contains_private_key: false, skipped_blocks: 0, chain_ordered: true, ...patch });
  it("notes private keys, skipped blocks and unordered chains", () => {
    const html = render(<CertViewResult view={view({ contains_private_key: true, skipped_blocks: 2, certificates: [cert(), cert()], chain_ordered: false })} onCopy={noop} />);
    expect(html).toContain("Datei enthält einen privaten Schlüssel; er wird nicht angezeigt.");
    expect(html).toContain("2 Blöcke der Datei wurden übersprungen");
    expect(html).toContain("Die Kette ist nicht geordnet");
  });
  it("stays quiet for a plain file", () => {
    const html = render(<CertViewResult view={view()} onCopy={noop} />);
    expect(html).not.toContain("cert-notice");
  });
  it("renders a request card", () => {
    const csr = { subject: "CN=example.com", sans: ["DNS:example.com"], public_key: "Ed25519", signature_algorithm: "Ed25519", signature_valid: false };
    const html = render(<CertViewResult view={view({ kind: "csr", certificates: [], csr })} onCopy={noop} />);
    expect(html).toContain("Zertifikatsantrag (CSR)");
    expect(html).toContain("Ungültig");
  });
});

describe("server check result", () => {
  const result = (patch: Partial<FetchResult> = {}): FetchResult => ({
    host: "example.com", port: 443, address: "192.0.2.1:443", tls_version: "TLSv1.3", cipher_suite: "TLS13_AES_256_GCM_SHA384",
    handshake_error: null, certificates: [cert()], host_match: "san", chain_ordered: true, ...patch,
  });
  it("renders the host match variants", () => {
    const cases: [FetchResult["host_match"], string, string][] = [
      ["san", "cert-badge-ok", "Name passt<"],
      ["common_name_only", "cert-badge-warn", "Name nur im CN (von Browsern abgelehnt)"],
      ["none", "cert-badge-bad", "Name passt nicht"],
    ];
    for (const [match, className, text] of cases) {
      const html = render(<FetchResultView result={result({ host_match: match })} onCopy={noop} />);
      expect(html).toContain(`${className}">${text}`);
    }
  });
  it("shows connection facts and the chain", () => {
    const html = render(<FetchResultView result={result()} onCopy={noop} />);
    for (const text of ["192.0.2.1:443", "TLSv1.3", "TLS13_AES_256_GCM_SHA384", "<h3>example.com</h3>"]) expect(html).toContain(text);
    expect(html).not.toContain("Handshake abgebrochen");
  });
  it("warns about an aborted handshake and still shows the chain", () => {
    const html = render(<FetchResultView result={result({ handshake_error: "InvalidCertificate", tls_version: null, cipher_suite: null })} onCopy={noop} />);
    expect(html).toContain("Handshake abgebrochen: Zertifikat ungültig; empfangene Kette wird angezeigt");
    expect(html).toContain("cert-notice-warn");
    expect(html).toContain("<h3>example.com</h3>");
  });
});

describe("SAN editor", () => {
  const rows = (count: number): SanRow[] => Array.from({ length: count }, (_, index) => ({ kind: "dns", value: `host${index}.example.com` }));
  it("lists rows with a remove button each", () => {
    const html = render(<SanEditor rows={rows(2)} onChange={noop} />);
    expect(html).toContain("host0.example.com");
    expect(html).toContain('aria-label="host1.example.com entfernen"');
  });
  it("shows the empty state and no limit hint", () => {
    const html = render(<SanEditor rows={[]} onChange={noop} />);
    expect(html).toContain("Keine Einträge.");
    expect(html).not.toContain("Höchstens");
  });
  it("blocks adding at the limit of 100 entries", () => {
    expect(render(<SanEditor rows={rows(99)} onChange={noop} />)).not.toContain("Höchstens 100 Einträge.");
    const html = render(<SanEditor rows={rows(100)} onChange={noop} />);
    expect(html).toContain("Höchstens 100 Einträge.");
    expect(html).toMatch(/<input id="cert-san-value"[^>]*disabled=""/);
  });
  it("marks the error and the rows of the rejected kind", () => {
    const html = render(<SanEditor rows={[...rows(1), { kind: "ip", value: "10.0.0.1" }]} onChange={noop} error="Mindestens ein DNS-Name ist ungültig." invalidKinds={["dns"]} />);
    expect(html).toContain('aria-invalid="true"');
    expect(html).toContain("Mindestens ein DNS-Name ist ungültig.");
    expect(html.match(/cert-san-invalid/g)).toHaveLength(1);
  });
});

describe("browser context menu", () => {
  const entry = (kind: DirEntry["kind"], extra: Partial<DirEntry> = {}): DirEntry => ({ name: "a.pem", kind, size: 1, permissions: 0o644, modified: null, targetIsDir: false, ...extra });
  const menu = (item: DirEntry, props: { count?: number; editDisabled?: boolean } = {}) => {
    vi.stubGlobal("window", { innerWidth: 1000, innerHeight: 800 });
    return render(<BrowserContextMenu entry={item} x={1} y={1} onAnswer={noop} {...props} />);
  };
  it("offers the certificate entry for files and links to non-directory targets", () => {
    expect(menu(entry("file"))).toContain("Als Zertifikat öffnen");
    expect(menu(entry("dir"))).not.toContain("Als Zertifikat öffnen");
    expect(menu(entry("symlink"))).toContain("Als Zertifikat öffnen");
    expect(menu(entry("symlink", { targetIsDir: true }))).not.toContain("Als Zertifikat öffnen");
    expect(menu(entry("other"))).not.toContain("Als Zertifikat öffnen");
  });
  it("disables the entry for several selected entries and while the browser is not ready", () => {
    expect(menu(entry("file"), { count: 2 })).toMatch(/<button[^>]*disabled=""[^>]*>Als Zertifikat öffnen<\/button>/);
    expect(menu(entry("file"), { editDisabled: true })).toMatch(/<button[^>]*disabled=""[^>]*>Als Zertifikat öffnen<\/button>/);
    expect(menu(entry("file"))).not.toMatch(/<button[^>]*disabled=""[^>]*>Als Zertifikat öffnen<\/button>/);
  });
});

it("shows the file picker label with an ellipsis and identifies the remote session", () => {
  const html = render(<CertificateTool source={{ kind: "remote", id: 7, sessionTitle: "Production", path: "/etc/a.pem" }} onClose={noop} />);
  expect(html).toContain("Datei öffnen…");
  expect(html).toContain("Production: /etc/a.pem");
});
