import { afterEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { ReactElement } from "react";
import { getLanguage, setLanguage } from "../i18n";
import type { NpmSnapshot, NpmConnection } from "../lib/npm";
import { CertificateRemoveDialog } from "./CertificateRemoveDialog";
import type { CertInfo, CertView, FetchResult, StoreEntry } from "../lib/certs";
import type { DirEntry } from "../lib/fs";
import { defaultSettings, type CertOrgProfile } from "../lib/settings";
import { BrowserContextMenu } from "./BrowserContextMenu";
import { CertificateCard, CertViewResult, FetchResultView, StatusBadge } from "./CertificateCard";
import { CertificateTool } from "./CertificateTool";
import { actOnEnter, RequestSection } from "./CertificateRequest";
import { certificateUsages, EntryCard, ExportDialog, NoMatches, OverviewArchive, OverviewResults, OverviewStoreSections, OverviewSummary, OverviewToolbar } from "./CertificateOverview";
import { MoveDialog } from "./CertificateProjects";
import { defaultOverviewView } from "../lib/certProject";
import { groupEntries } from "../lib/certs";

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
    const html = render(<CertificateTool settings={defaultSettings} onSettingsChange={noop} />);
    expect(html.match(/Hauptordner für Zertifikate festlegen/g)).toHaveLength(2);
    expect(html.match(/role="note"/g)).toHaveLength(2);
    expect(html).toContain("&lt;domain&gt;-&lt;Datum&gt;");
    expect(html).toContain(".crt, .cer, .pem");
    expect(html).toContain("Ordner wählen…");
    expect(html).not.toContain("cert-req-domain");
  });
  it("lists the tabs in order with the overview selected first", () => {
    const html = render(<CertificateTool settings={defaultSettings} onSettingsChange={noop} />);
    const positions = ["Übersicht", "Antrag", "Ansehen", "Server prüfen"].map(label => html.indexOf(`>${label}</button>`));
    expect(positions.every(position => position > 0)).toBe(true);
    expect([...positions].sort((a, b) => a - b)).toEqual(positions);
    expect(html).toMatch(/id="cert-tab-overview"[^>]*aria-selected="true"/);
    expect(html).toMatch(/id="cert-tab-view"[^>]*aria-selected="false"/);
  });
  it("opens the view tab when a file is passed in", () => {
    const html = render(<CertificateTool requestKey={1} source={{ kind: "file", path: "/a.pem" }} settings={defaultSettings} onSettingsChange={noop} />);
    expect(html).toMatch(/id="cert-tab-view"[^>]*aria-selected="true"/);
  });
});

describe("request form", () => {
  const form = (profiles = [] as CertOrgProfile[]) =>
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
    folderName: "example.com-2026-12-03", path: "/certs/example.com-2026-12-03", domain: "example.com", created: "2026-12-03", project: null,
    csr: { file: "example.com.csr", names: ["example.com", "www.example.com"], keyDescription: "RSA 3072" }, key: { file: "example.com.key", encrypted: true },
    certificate: certificate && { file: "example.com.crt", subject: "CN=example.com", issuer: "CN=Example CA", notAfter: certificate.notAfter, notBefore: certificate.notAfter - 365 * DAY, names: ["example.com"], selfSigned: "no", matchesRequest: certificate.matches ?? true },
    errors: [], ...patch,
  });
  const card = (item: StoreEntry) => render(<EntryCard entry={item} now={NOW} onView={noop} onReveal={noop} onExport={noop} onMove={noop} />);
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
    folderName: "example.com-2026-12-03", path: "/certs/example.com-2026-12-03", domain: "example.com", created: null, project: null, csr: null, key,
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

describe("overview toolbar, summary and sections", () => {
  const NOW = 1_800_000_000;
  const DAY = 86400;
  const item = (name: string, project: string | null, notAfter: number | null): StoreEntry => ({
    folderName: name, path: `/certs/${name}`, domain: `${name}.example`, created: "2026-12-03", project,
    csr: { file: "a.csr", names: [`${name}.example`], keyDescription: "RSA 3072" }, key: { file: "a.key", encrypted: false },
    certificate: notAfter === null ? null : { file: "a.crt", subject: "CN=x", issuer: "CN=CA", notAfter, notBefore: notAfter - 365 * DAY, names: [`${name}.example`], selfSigned: "no", matchesRequest: true },
    errors: [],
  });
  const entries = [item("a", "Kunde A", NOW + 90 * DAY), item("b", "Kunde A", NOW - DAY), item("c", null, null)];
  describe("server renewals", () => {
    const previousLanguage = getLanguage();
    afterEach(() => setLanguage(previousLanguage));

    it.each([
      ["de", "Schlüssel auf Server Gateway", "Zeitraum", "Schlüsseldatei fehlt", "unverschlüsselt"],
      ["en", "Key on server Gateway", "Period", "key file missing", "unencrypted"],
    ] as const)("shows server renewal details in %s", (language, server, periodLabel, missing, plain) => {
      setLanguage(language);
      const renewal = { mode: "server", serverId: "gateway-1", serverName: "Gateway", certificatePath: "/etc/ssl/gateway.crt", period: "2026.12-2027.12", keyOnServer: true, keyPath: null, csrPath: null } as const;
      const entry = { ...entries[2], key: null, renewal };
      const card = (value: StoreEntry) =>
        render(<EntryCard entry={value} now={NOW} onView={noop} onReveal={noop} onExport={noop} />);
      const html = card(entry);
      expect(html).toContain(`class="cert-muted cert-hint">${server} · ${periodLabel} ${renewal.period}</p>`);
      expect(html).toContain("RSA 3072");
      expect(html).not.toContain(missing);
      expect(card({ ...entry, renewal: { ...renewal, period: null } })).toContain(`>${server}</p>`);
      expect(card({ ...entry, renewal: undefined })).toContain(missing);
      const withLocalKey = card({ ...entry, key: entries[2].key, renewal: { ...renewal, keyOnServer: false } });
      expect(withLocalKey).toContain(plain);
      expect(withLocalKey).toContain(periodLabel);
      expect(withLocalKey).not.toContain(server);
      expect(withLocalKey).not.toContain(missing);
    });
  });

  const toolbar = (view = defaultOverviewView, copied = false) =>
    render(<OverviewToolbar view={view} query="" copied={copied} projectFormOpen={false} onQuery={noop} onView={noop} onNewProject={noop} onCopyList={noop} />);
  const results = (collapsed: string[] = [], groupMode: "none" | "project" = "project", total = entries.length, groups = groupEntries(entries, groupMode, NOW, "de-DE")) =>
    render(<OverviewResults groups={groups} grouped={groupMode !== "none"} total={total} collapsed={new Set(collapsed)} onToggle={noop} onReset={noop} renderEntry={entry => <span>{entry.domain}</span>} />);

  it("offers search, sort, direction, group, filter and the list actions with labels", () => {
    const html = toolbar();
    for (const text of ["Suchen", "Sortieren nach", "Handlungsbedarf", "Ablaufdatum", "Ausstellungsdatum", "Antragsdatum", "Gruppieren nach", "Ablaufmonat", "Nur mit Handlungsbedarf", "Neues Projekt…", "Ablaufliste kopieren"]) expect(html).toContain(text);
    expect(html).toContain('for="cert-overview-search"');
    expect(html).toContain('for="cert-overview-sort"');
    expect(html).toContain('for="cert-overview-group"');
    expect(html).toMatch(/<button(?=[^>]*aria-pressed="false")[^>]*>Absteigend<\/button>/);
    expect(html).not.toContain("cert-primary");
  });
  it("reflects the stored view and the copied state", () => {
    const html = toolbar({ sort: "expiry", direction: "desc", group: "project", onlyProblems: true, guide: "auto" }, true);
    expect(html).toMatch(/<button(?=[^>]*aria-pressed="true")[^>]*>Absteigend<\/button>/);
    expect(html).toMatch(/<option(?=[^>]*value="expiry")(?=[^>]*selected="")[^>]*>/);
    expect(html).toMatch(/<option(?=[^>]*value="project")(?=[^>]*selected="")[^>]*>/);
    expect(html).toMatch(/<input(?=[^>]*type="checkbox")(?=[^>]*checked="")[^>]*>/);
    expect(html).toContain(">Kopiert<");
    expect(html).not.toContain("Ablaufliste kopieren");
  });
  it("writes the summary line with the non-zero parts only", () => {
    const html = render(<OverviewSummary entries={entries} now={NOW} />);
    expect(html).toContain("1 abgelaufen · 1 gültig · 1 Antrag offen");
    expect(render(<OverviewSummary entries={[]} now={NOW} />)).toBe("");
  });
  it("renders collapsible sections with label and count", () => {
    const html = results();
    expect(html).toContain('aria-expanded="true"');
    expect(html).toContain("<span>Kunde A</span><span class=\"cert-muted\">(2)</span>");
    expect(html).toContain("<span>Ohne Projekt</span><span class=\"cert-muted\">(1)</span>");
    expect(html).toContain("a.example");
    expect(html.match(/<section/g)).toHaveLength(2);
  });
  it("hides the entries of a collapsed section", () => {
    const html = results(["project:Kunde A"]);
    expect(html).toMatch(/<button(?=[^>]*aria-expanded="false")[^>]*><span>Kunde A<\/span>/);
    expect(html).not.toContain("a.example");
    expect(html).toContain("c.example");
  });
  it("renders a flat list without sections when not grouped", () => {
    const html = results([], "none");
    expect(html).not.toContain("<section");
    expect(html).toContain("b.example");
  });
  it("shows the empty state with a reset button when the filter hides everything", () => {
    const html = results([], "none", 3, []);
    expect(html).toContain("Keine Treffer");
    expect(html).toContain("Filter zurücksetzen");
    expect(render(<NoMatches onReset={noop} />)).toContain("Filter zurücksetzen");
  });
  it("shows an empty project section", () => {
    const html = results([], "project", 0, groupEntries([], "project", NOW, "de-DE", ["Leer"]));
    expect(html).toContain("Leer");
    expect(html).toContain("Keine Ordner in diesem Projekt.");
  });
  it("shows the project on the card and the move action", () => {
    const html = render(<EntryCard entry={entries[0]} now={NOW} onView={noop} onReveal={noop} onExport={noop} onMove={noop} />);
    expect(html).toContain("<dt>Projekt</dt><dd>Kunde A</dd>");
    expect(html).toContain("In Projekt verschieben…");
    expect(render(<EntryCard entry={entries[2]} now={NOW} onView={noop} onReveal={noop} onExport={noop} onMove={noop} />)).not.toContain("<dt>Projekt</dt>");
  });
  it("lists the projects in the move dialog and preselects the current one", () => {
    const html = render(<MoveDialog entry={entries[0]} baseDir="/certs" projects={["Kunde B", "Kunde A"]} onClose={noop} onMoved={noop} onMoveDone={noop} />);
    expect(html).toContain('aria-labelledby="cert-move-title"');
    expect(html).toContain("In Projekt verschieben: a.example");
    expect(html).toContain('for="cert-move-project"');
    expect(html).toContain(">Ohne Projekt</option>");
    expect(html).toMatch(/<option(?=[^>]*value="Kunde A")(?=[^>]*selected="")[^>]*>Kunde A<\/option>/);
    expect(html.indexOf("Kunde A</option>")).toBeLessThan(html.indexOf("Kunde B</option>"));
    expect(html).toContain("Neues Projekt…");
    expect(html.match(/cert-primary/g)).toHaveLength(1);
  });
});

describe("request form projects and default profile", () => {
  const profiles = [
    { name: "Zeta", organization: "Z", locality: "", state: "", country: "DE" },
    { name: "Alpha", organization: "Alpha GmbH", locality: "Berlin", state: "", country: "DE", isDefault: true, project: "Kunde A" },
  ];
  const form = (extra: { initialProjects?: string[] } = {}) =>
    render(<RequestSection folder="/certs" profiles={profiles} onProfilesChange={noop} onChooseFolder={noop} onCopy={async () => true} onOverview={noop} {...extra} />);
  it("offers a project select with the existing projects and a button for a new one", () => {
    const html = form({ initialProjects: ["Kunde B", "Kunde A"] });
    expect(html).toContain('for="cert-req-project"');
    expect(html).toContain(">Ohne Projekt</option>");
    expect(html.indexOf("Kunde A</option>")).toBeLessThan(html.indexOf("Kunde B</option>"));
    expect(html).toContain("Neues Projekt…");
    expect(html.match(/cert-primary/g)).toHaveLength(1);
  });
  it("preselects the default profile with its data and lists profiles alphabetically", () => {
    const html = form();
    expect(html).toMatch(/<option(?=[^>]*value="Alpha")(?=[^>]*selected="")[^>]*>Alpha \(Standard\)<\/option>/);
    expect(html.indexOf("Alpha (Standard)")).toBeLessThan(html.indexOf(">Zeta<"));
    expect(html).toMatch(/<input(?=[^>]*id="cert-req-organization")(?=[^>]*value="Alpha GmbH")[^>]*>/);
    expect(html).toMatch(/<input(?=[^>]*id="cert-req-locality")(?=[^>]*value="Berlin")[^>]*>/);
  });
  it("offers edit and default actions for the selected profile", () => {
    const html = form();
    expect(html).toContain("Profil bearbeiten");
    expect(html).toContain("Standard aufheben");
    expect(html).not.toMatch(/<button[^>]*disabled=""[^>]*>Profil bearbeiten<\/button>/);
  });
  it("disables edit and default without a selection", () => {
    const html = render(<RequestSection folder="/certs" profiles={[profiles[0]]} onProfilesChange={noop} onChooseFolder={noop} onCopy={async () => true} onOverview={noop} />);
    expect(html).toMatch(/<button[^>]*disabled=""[^>]*>Profil bearbeiten<\/button>/);
    expect(html).toMatch(/<button[^>]*disabled=""[^>]*>Als Standard festlegen<\/button>/);
  });
});

describe("Enter in the profile editor", () => {
  const press = (key: string, tagName: string) => {
    const calls = { prevented: 0, saved: 0 };
    actOnEnter(() => { calls.saved++; })({ key, target: { tagName }, preventDefault: () => { calls.prevented++; } });
    return calls;
  };
  it("saves the profile and never reaches the form's submit", () => {
    expect(press("Enter", "INPUT")).toEqual({ prevented: 1, saved: 1 });
  });
  it("leaves other keys and other elements alone", () => {
    expect(press("a", "INPUT")).toEqual({ prevented: 0, saved: 0 });
    expect(press("Enter", "BUTTON")).toEqual({ prevented: 0, saved: 0 });
    expect(press("Enter", "SELECT")).toEqual({ prevented: 0, saved: 0 });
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
  const html = render(<CertificateTool requestKey={1} source={{ kind: "remote", id: 7, sessionTitle: "Production", path: "/etc/a.pem" }} settings={defaultSettings} onSettingsChange={noop} />);
  expect(html).toContain("Datei öffnen…");
  expect(html).toContain("Production: /etc/a.pem");
});

describe("archive overview and confirmations", () => {
  const now = 1_800_000_000;
  const notAfter = now + 5 * 86400;
  const pending: StoreEntry = {
    folderName: "pending", path: "/certs/pending", project: null, domain: "pending.test", created: null,
    csr: { file: "a.csr", names: [], keyDescription: "ECDSA" }, key: { file: "a.key", encrypted: true },
    certificate: null, errors: [],
  };
  const valid: StoreEntry = {
    ...pending, folderName: "active", path: "/certs/_archive/client/active", project: "client", domain: "active.test",
    certificate: { file: "a.crt", names: [], issuer: "CA", subject: "active.test", notBefore: now - 60,
      notAfter, sha256: "AA:BB", selfSigned: "no", matchesRequest: true },
  };
  const props: React.ComponentProps<typeof CertificateRemoveDialog> = {
    mode: "archive", name: "pending", project: false, info: { requests: 1, keys: 1, certificates: 0, unknown: 0, validCertificates: [] },
    entries: [pending], usages: [], uncheckedConnections: [], now, busy: false, error: "", onClose: noop, onConfirm: noop, onExport: noop,
  };
  const validInfo = { requests: 1, keys: 1, certificates: 1, unknown: 0, validCertificates: [{ folder: "active", notAfter, sha256: "AA:BB" }] };

  afterEach(() => setLanguage("de"));

  it("summarizes a pending request and allows single confirmation for deletion", () => {
    const archive = render(<CertificateRemoveDialog {...props} />);
    expect(archive).toContain("Anträge: 1 · Schlüssel: 1 · Zertifikate: 0");
    expect(archive).toContain(">Archivieren</button>");
    const deletion = render(<CertificateRemoveDialog {...props} mode="delete" />);
    expect(deletion).toContain("Anträge: 1 · Schlüssel: 1 · Zertifikate: 0");
    expect(deletion).toContain("Schlüsseldateien werden nicht sicher überschrieben.");
    expect(deletion).not.toContain('type="checkbox"');
    expect(deletion).toMatch(/<button(?![^>]*disabled)[^>]*>Endgültig löschen<\/button>/);
  });

  it("requires acknowledgment and offers export for a valid certificate in both languages", () => {
    for (const language of ["de", "en"] as const) {
      setLanguage(language);
      const html = render(<CertificateRemoveDialog {...props} mode="delete" info={validInfo} entries={[valid]} />);
      expect(html).toMatch(/<input(?=[^>]*type="checkbox")(?=[^>]*required="")[^>]*>/);
      expect(html).toMatch(/<button(?=[^>]*disabled="")(?=[^>]*class="cert-danger")[^>]*>/);
      expect(html).toContain(language === "de" ? "Anträge: 1 · Schlüssel: 1 · Zertifikate: 1" : "Requests: 1 · Keys: 1 · Certificates: 1");
      expect(html).toContain(language === "de" ? "Vorher exportieren…" : "Export first…");
      expect(html).toContain(language === "de" ? "(noch 5 Tage)" : "(5 days left)");
      expect(html).not.toMatch(/cert\.archive\.|\{\w+\}/);
    }
  });

  it("uses the loaded NPM local match and warns even when a certificate has expired", () => {
    const connection = { id: "local", name: "Gateway" } as NpmConnection;
    const snapshot: NpmSnapshot = {
      version: { major: 2, minor: 0, revision: 0 }, fetchedAt: now, truncated: false,
      permissions: { admin: true, certificates: "manage", proxyHosts: "manage", visibility: "all", proxyHostIds: [] },
      proxyHosts: [],
      certificates: [{
        id: 1, niceName: "active", provider: "other", domainNames: [], expiresOn: now - 60, keyType: null,
        dnsProvider: null, proxyHosts: [{ id: 1, domainNames: [], enabled: true, sslForced: true }],
        pem: null, pemError: null, localMatch: { folder: "active", project: "client" },
      }],
    };
    const usages = certificateUsages([valid], props.info, [connection], new Map([[connection.id, snapshot]]));
    const archive = render(<CertificateRemoveDialog {...props} usages={usages} />);
    expect(archive).toContain("In NPM Gateway von 1 Proxy-Host verwendet");
    expect(archive).toContain("Archivieren betrifft nur die lokale Kopie. NPM läuft unverändert weiter.");
    const deletion = render(<CertificateRemoveDialog {...props} mode="delete" usages={usages} entries={[valid]} />);
    expect(deletion).toContain("Schlüssel und Zertifikat werden nicht mehr gebraucht");
    expect(deletion).toMatch(/<button(?=[^>]*disabled="")(?=[^>]*class="cert-danger")[^>]*>/);
  });

  it("requires acknowledgment for opaque files and unchecked NPM connections", () => {
    const archive = render(<CertificateRemoveDialog {...props} info={{ ...props.info, unknown: 2 }} />);
    expect(archive).toContain("2 weitere Dateien (z. B. PFX) mit möglicherweise privaten Schlüsseln");
    expect(archive).toMatch(/<button[^>]*disabled=""[^>]*>Archivieren/);
    const deletion = render(<CertificateRemoveDialog {...props} mode="delete" uncheckedConnections={["Gateway"]} />);
    expect(deletion).toContain("NPM-Nutzung für Gateway nicht geprüft");
    expect(deletion).toMatch(/<button[^>]*disabled=""[^>]*>Endgültig löschen/);
  });

  it("shows all project summary counts", () => {
    const html = render(<CertificateRemoveDialog {...props} project name="client" info={{ ...validInfo, requests: 4, keys: 3, certificates: 2 }} />);
    expect(html).toContain("Projekt client archivieren?");
    expect(html).toContain("Anträge: 4 · Schlüssel: 3 · Zertifikate: 2");
    expect(html).toContain("<strong>active </strong>");
  });

  it("exposes the expanded archive separately from the active overview summary", () => {
    const archive = <OverviewArchive archive={{ archived: true, root: null, entries: [valid], projects: ["client"], truncated: false }}
      renderProjectActions={noop} renderEntry={entry =>
        <EntryCard entry={entry} now={now} onView={noop} onReveal={noop} onExport={noop} onRestore={noop} onDelete={noop} />} />;
    const html = render(<>
      <OverviewToolbar view={defaultOverviewView} query="" copied={false} projectFormOpen={false}
        archiveOpen onToggleArchive={noop} onQuery={noop} onView={noop} onNewProject={noop} onCopyList={noop} />
      <OverviewStoreSections entries={[pending]} now={now} archive={archive}><span>{pending.domain}</span></OverviewStoreSections>
    </>);
    expect(html).toContain('aria-expanded="true" aria-controls="cert-store-archive">Archiv ausblenden');
    const [active, archived] = html.split('<section id="cert-store-archive"');
    expect(active).toContain('role="status">1 Antrag offen</p>');
    expect(active).not.toContain("active.test");
    expect(archived).toContain(">Archiv</h3>");
    expect(archived).toContain("active.test");
    expect(archived).toContain("client");
    expect(archived).toContain("Wiederherstellen");
    expect(archived).toContain("Endgültig löschen");
  });
});
