import { afterEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { ReactElement } from "react";
import type { CertInfo, CertView, FetchResult, StoreEntry } from "../lib/certs";
import type { DirEntry } from "../lib/fs";
import { defaultSettings } from "../lib/settings";
import { BrowserContextMenu } from "./BrowserContextMenu";
import { CertificateCard, CertViewResult, FetchResultView, StatusBadge } from "./CertificateCard";
import { CertificateTool } from "./CertificateTool";
import { RequestSection } from "./CertificateRequest";
import { EntryCard, ExportDialog } from "./CertificateOverview";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ revealItemInDir: vi.fn() }));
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

describe("first setup", () => {
  it("shows the setup panel with the guide in the overview and the request tab while no folder is set", () => {
    const html = render(<CertificateTool settings={defaultSettings} onSettingsChange={noop} onClose={noop} />);
    expect(html.match(/Hauptordner für Zertifikate festlegen/g)).toHaveLength(2);
    expect(html.match(/role="note"/g)).toHaveLength(2);
    expect(html).toContain("&lt;domain&gt;-&lt;Datum&gt;");
    expect(html).toContain(".crt, .cer, .pem");
    expect(html).toContain("Ordner wählen…");
    expect(html).not.toContain("cert-req-domain");
  });
  it("lists the tabs in order with the overview selected first", () => {
    const html = render(<CertificateTool settings={defaultSettings} onSettingsChange={noop} onClose={noop} />);
    const positions = ["Übersicht", "Antrag", "Ansehen", "Server prüfen"].map(label => html.indexOf(`>${label}</button>`));
    expect(positions.every(position => position > 0)).toBe(true);
    expect([...positions].sort((a, b) => a - b)).toEqual(positions);
    expect(html).toMatch(/id="cert-tab-overview"[^>]*aria-selected="true"/);
    expect(html).toMatch(/id="cert-tab-view"[^>]*aria-selected="false"/);
  });
  it("opens the view tab when a file is passed in", () => {
    const html = render(<CertificateTool source={{ kind: "file", path: "/a.pem" }} settings={defaultSettings} onSettingsChange={noop} onClose={noop} />);
    expect(html).toMatch(/id="cert-tab-view"[^>]*aria-selected="true"/);
  });
});

describe("request form", () => {
  const form = (profiles = [] as { name: string; organization: string; locality: string; state: string; country: string }[]) =>
    render(<RequestSection folder="/certs" profiles={profiles} onProfilesChange={noop} onChooseFolder={noop} onCopy={async () => true} onOverview={noop} />);
  it("starts with a single domain, www included and RSA 3072 selected", () => {
    const html = form();
    expect(html).toMatch(/<input(?=[^>]*value="single")(?=[^>]*checked="")[^>]*>/);
    expect(html).not.toMatch(/<input(?=[^>]*value="multi")(?=[^>]*checked="")[^>]*>/);
    expect(html).toMatch(/<input(?=[^>]*type="checkbox")(?=[^>]*checked="")[^>]*>/);
    expect(html).toMatch(/<option[^>]*selected=""[^>]*>RSA 3072 \(empfohlen\)<\/option>/);
    for (const text of ["Einzeldomain", "Mehrere Domains (SAN)", "Wildcard", "www-Variante einschließen", "z. B. PositiveSSL", "RSA 2048", "RSA 4096", "ECDSA P-256", "ECDSA P-384", "Profil speichern", "Profil löschen", "Hauptordner: /certs"]) expect(html).toContain(text);
    expect(html).toContain("ignoriert die CA die Angaben zur Organisation");
  });
  it("has exactly one orange primary button and labelled fields", () => {
    const html = form();
    expect(html.match(/cert-primary/g)).toHaveLength(1);
    expect(html).toMatch(/<button type="submit" class="cert-primary"[^>]*>Antrag erstellen<\/button>/);
    expect(html).toContain('for="cert-req-domain"');
    expect(html).toContain('for="cert-req-key"');
    expect(html).toContain('id="cert-req-passphrase"');
    expect(html).toContain('type="password"');
    expect(html).not.toContain("cert-req-result");
  });
  it("offers saved profiles and disables deleting without a selection", () => {
    const html = form([{ name: "Firma <b>", organization: "Example", locality: "Berlin", state: "Berlin", country: "DE" }]);
    expect(html).toContain("Firma &lt;b&gt;");
    expect(html).not.toContain("<b>");
    expect(html).toMatch(/<button[^>]*disabled=""[^>]*>Profil löschen<\/button>/);
  });
  it("shows the setup panel instead of the form without a folder", () => {
    const html = render(<RequestSection folder="" profiles={[]} onProfilesChange={noop} onChooseFolder={noop} onCopy={async () => true} onOverview={noop} />);
    expect(html).toContain("Hauptordner für Zertifikate festlegen");
    expect(html).not.toContain("Antrag erstellen");
  });
});

describe("overview entries", () => {
  const NOW = 1_800_000_000;
  const DAY = 86400;
  const entry = (patch: Partial<StoreEntry> = {}, certificate: { notAfter: number; matches?: boolean | null } | null = null): StoreEntry => ({
    folderName: "example.com-2026-12-03", path: "/certs/example.com-2026-12-03", domain: "example.com", created: "2026-12-03",
    csr: { file: "example.com.csr", names: ["example.com", "www.example.com"], keyDescription: "RSA 3072" }, key: { file: "example.com.key", encrypted: true },
    certificate: certificate && { file: "example.com.crt", subject: "CN=example.com", issuer: "CN=Example CA", notAfter: certificate.notAfter, notBefore: certificate.notAfter - 365 * DAY, names: ["example.com"], selfSigned: "no", matchesRequest: certificate.matches ?? true },
    errors: [], ...patch,
  });
  const card = (item: StoreEntry) => render(<EntryCard entry={item} now={NOW} onView={noop} onReveal={noop} onExport={noop} />);
  it("shows a badge per state", () => {
    const cases: [StoreEntry, string, string][] = [
      [entry(), "cert-badge-neutral", "Antrag offen"],
      [entry({}, { notAfter: NOW + 90 * DAY }), "cert-badge-ok", "Gültig"],
      [entry({}, { notAfter: NOW + 10 * DAY }), "cert-badge-warn", "Läuft bald ab"],
      [entry({}, { notAfter: NOW - 2 * DAY }), "cert-badge-bad", "Abgelaufen"],
      [entry({}, { notAfter: NOW + 90 * DAY, matches: false }), "cert-badge-bad", "Passt nicht zum Schlüssel"],
      [entry({ csr: null }, { notAfter: NOW + 90 * DAY, matches: null }), "cert-badge-ok", "Nur Zertifikat"],
    ];
    for (const [item, className, text] of cases) expect(card(item)).toContain(`${className}">${text}<`);
  });
  it("shows not yet valid in yellow and says when a certificate ends today", () => {
    const future = entry({}, { notAfter: NOW + 400 * DAY });
    future.certificate!.notBefore = NOW + DAY;
    expect(card(future)).toContain('cert-badge-warn">Noch nicht gültig<');
    expect(card(entry({}, { notAfter: NOW + 3600 }))).toContain("läuft heute ab");
    expect(card(entry({}, { notAfter: NOW + 3600 }))).not.toContain("noch 0 Tage");
  });
  it("shows the remaining days, the key state and the names", () => {
    const html = card(entry({}, { notAfter: NOW + 10 * DAY }));
    expect(html).toContain("noch 10 Tage");
    expect(html).toContain("RSA 3072, mit Passphrase verschlüsselt");
    expect(html).toContain("<li>example.com</li>");
    expect(html).not.toContain("www.example.com");
    expect(card(entry())).toContain("<li>www.example.com</li>");
    expect(card(entry({}, { notAfter: NOW - 2 * DAY }))).toContain("seit 2 Tagen abgelaufen");
    expect(card(entry({ key: null }))).toContain("Schlüsseldatei fehlt");
  });
  it("notes a mismatch and lists file errors translated", () => {
    expect(card(entry({}, { notAfter: NOW + 90 * DAY, matches: false }))).toContain("passt nicht zum Schlüssel in diesem Ordner");
    const html = card(entry({ errors: [{ file: "old.pem", code: "CERT_UNRECOGNISED" }] }));
    expect(html).toContain("old.pem: Kein Zertifikat oder Antrag erkannt");
  });
  it("offers view, folder and export, and disables export without a certificate", () => {
    const html = card(entry());
    for (const text of ["Ansehen", "Ordner öffnen", "Exportieren…"]) expect(html).toContain(text);
    expect(html).toMatch(/<button[^>]*disabled=""[^>]*>Exportieren…<\/button>/);
    expect(card(entry({}, { notAfter: NOW + 90 * DAY }))).not.toMatch(/<button[^>]*disabled=""[^>]*>Exportieren…<\/button>/);
  });
  it("escapes markup in domain and file names", () => {
    const html = card(entry({ domain: "<img src=x onerror=alert(1)>" }));
    expect(html).not.toContain("<img");
    expect(html).toContain("&lt;img");
  });
});

describe("export dialog", () => {
  const item = (key: StoreEntry["key"]): StoreEntry => ({
    folderName: "example.com-2026-12-03", path: "/certs/example.com-2026-12-03", domain: "example.com", created: null, csr: null, key,
    certificate: { file: "example.com.crt", subject: "CN=example.com", issuer: "CN=CA", notAfter: 1_900_000_000, notBefore: 1_800_000_000, names: ["example.com"], selfSigned: "no", matchesRequest: true }, errors: [],
  });
  it("lists every format with its description", () => {
    const html = render(<ExportDialog entry={item({ file: "k.key", encrypted: false })} onClose={noop} />);
    for (const text of [
      "PEM – nur Zertifikat (.pem/.crt)", "PEM – mit Kette (fullchain.pem, z. B. nginx)", "DER (.cer, z. B. Windows)",
      "PKCS#7 (.p7b, PEM)", "PKCS#7 (.p7b, DER)", "PKCS#12 (.pfx mit Schlüssel und Kette, z. B. IIS)",
    ]) expect(html).toContain(text);
    expect(html).toContain('aria-labelledby="cert-export-title"');
    expect(html.match(/cert-primary/g)).toHaveLength(1);
    expect(html).not.toContain("Exportpasswort");
  });
  it("disables PKCS#12 and explains why when the folder has no key", () => {
    const html = render(<ExportDialog entry={item(null)} onClose={noop} />);
    expect(html).toMatch(/<option[^>]*disabled=""[^>]*>PKCS#12/);
    expect(html).toContain("PKCS#12 braucht die Schlüsseldatei im Ordner.");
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
  const html = render(<CertificateTool source={{ kind: "remote", id: 7, sessionTitle: "Production", path: "/etc/a.pem" }} settings={defaultSettings} onSettingsChange={noop} onClose={noop} />);
  expect(html).toContain("Datei öffnen…");
  expect(html).toContain("Production: /etc/a.pem");
});
