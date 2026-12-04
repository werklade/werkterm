import { afterEach, describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { setLanguage } from "../i18n";
import type { NpmCertificate, NpmConnection, NpmHostSummary } from "../lib/npm";
import de from "../i18n/de.json";
import en from "../i18n/en.json";
import type { StoreEntry } from "../lib/certs";
import { letsEncryptDomains, NpmWriteDialog, ReplaceCertificateField, type NpmDialogAction } from "./NpmWriteDialog";
import type { SavedSession } from "../lib/sessions";
import { EntryCard } from "./CertificateOverview";
import { NpmConnectionEditor } from "./NpmConnections";
import { NpmSectionView, type NpmLoadState } from "./NpmSection";

const noop = () => undefined;
const now = 1_800_000_000;
const pin = "ab".repeat(32);
const connection: NpmConnection = {
  id: "npm-1", name: "Home", transport: "https", host: "npm.example.test", port: 443,
  sessionId: null, email: "ops@example.test", pinnedSha256: null, allowHttp: false,
};
const letsEncrypt: NpmCertificate = {
  id: 1, niceName: "Web", provider: "letsencrypt", domainNames: ["web.test", "www.web.test"],
  expiresOn: now + 90 * 86400, keyType: null, dnsProvider: null, proxyHosts: [], pem: null, pemError: null, localMatch: null,
};
const custom: NpmCertificate = {
  ...letsEncrypt, id: 2, niceName: "Internal", provider: "other", domainNames: ["internal.test"], expiresOn: now + 5 * 86400,
  pem: { subject: "Internal", issuer: "Example CA", notBefore: now - 86400, notAfter: now + 5 * 86400, sha256: pin, selfSigned: "no" },
  proxyHosts: [{ id: 1, domainNames: ["proxy.test"], enabled: false, sslForced: true }],
  localMatch: { folder: "internal-folder", project: "Ops" },
};
const data: NpmLoadState = {
  kind: "data",
  snapshot: {
    version: { major: 2, minor: 13, revision: 4 }, fetchedAt: now, certificates: [letsEncrypt, custom], truncated: false,
    permissions: { admin: true, certificates: "manage", proxyHosts: "manage", visibility: "all", proxyHostIds: [] },
    proxyHosts: [],
  },
};
const renderSection = (state: NpmLoadState, query = "", onlyProblems = false) => {
  const html = renderToStaticMarkup(<NpmSectionView connection={connection} state={state} query={query} onlyProblems={onlyProblems}
    now={now} onRefresh={noop} onRetry={noop} onEdit={noop} onTrust={noop} onAction={noop} />);
  expect(html).not.toMatch(/(?:npm|cert\.state|app)\.[a-z][\w.]+(?=<|")|error\.NPM_|\{fingerprint\}/);
  return html;
};

afterEach(() => setLanguage("de"));

describe.each(["de", "en"] as const)("NPM section (%s)", language => {
  const localized = (de: string, en: string) => language === "de" ? de : en;

  it("shows loading", () => {
    setLanguage(language);
    expect(renderSection({ kind: "loading" })).toContain(localized("Lädt…", "Loading…"));
  });

  it("shows the two-factor retry input", () => {
    setLanguage(language);
    const html = renderSection({ kind: "error", error: "NPM_2FA_REQUIRED" });
    expect(html).toContain(localized("Anmelden", "Sign in"));
    expect(html).toContain('inputMode="numeric"');
    expect(html).toContain('autoComplete="one-time-code"');
  });

  it("shows the untrusted reason and the grouped fingerprint", () => {
    setLanguage(language);
    const html = renderSection({ kind: "error", error: `NPM_TLS_UNTRUSTED: ${JSON.stringify({ args: { sha256: pin, reason: "unknownIssuer" } })}` });
    expect(html).toContain(localized("Zertifikat nicht von einer vertrauenswürdigen Stelle", "Certificate issuer is untrusted"));
    expect(html).toContain(localized("Fingerabdruck vertrauen", "Trust fingerprint"));
    expect(html).toContain(Array(32).fill("ab").join(":"));
  });

  it("shows a hostname hint without offering to trust a mismatched certificate", () => {
    setLanguage(language);
    const html = renderSection({ kind: "error", error: `NPM_TLS_UNTRUSTED: ${JSON.stringify({ args: { sha256: pin, reason: "nameMismatch" } })}` });
    expect(html).toContain(localized(
      "Der Name passt nicht zum Zertifikat. Als Host den Namen verwenden, für den das Zertifikat ausgestellt ist.",
      "The name does not match the certificate. Use the name the certificate was issued for as the host.",
    ));
    expect(html).not.toContain(localized("Fingerabdruck vertrauen", "Trust fingerprint"));
  });

  it("shows both certificate types, ordered by expiry", () => {
    setLanguage(language);
    const html = renderSection(data);
    expect(html).toContain("NPM 2.13.4");
    expect(html).toContain("Let’s Encrypt");
    expect(html).toContain("web.test +1");
    expect(html).toContain("Example CA");
    expect(html).toContain(localized("Eigenes Zertifikat", "Custom certificate"));
    expect(html).toContain(localized("Auch lokal: Ops/internal-folder", "Also local: Ops/internal-folder"));
    expect(html).toContain(localized("proxy.test (aus)", "proxy.test (off)"));
    expect(html.indexOf("internal.test")).toBeLessThan(html.indexOf("web.test"));
  });

  it("applies the search and attention filter", () => {
    setLanguage(language);
    const search = renderSection(data, "WWW.WEB");
    expect(search).toContain("web.test +1");
    expect(search).not.toContain("proxy.test");
    expect(renderSection(data, "", true)).not.toContain("web.test");
  });
});

describe.each(["de", "en"] as const)("NPM editor (%s)", language => {
  const sessions: SavedSession[] = [
    { id: "ssh-1", name: "Gateway", kind: "ssh", folder: "", host: "gateway.test", port: 22, user: null, auth: { type: "default" }, source: null },
    { id: "telnet-1", name: "Telnet device", kind: "telnet", folder: "", host: "device.test", port: 23, user: null, auth: { type: "default" }, source: null },
  ];
  const renderEditor = (patch: Partial<NpmConnection>) => {
    setLanguage(language);
    const html = renderToStaticMarkup(<NpmConnectionEditor connection={{ ...connection, ...patch }} sessions={sessions} hasPassword busy={false}
      onSave={noop} onCancel={noop} />);
    expect(html).not.toMatch(/(?:>|placeholder=")(?:npm|tunnel)\.[a-z][\w.]+(?=<|")/);
    return html;
  };
  it("shows the SSH session selector and target hint", () => {
    const html = renderEditor({ transport: "ssh", sessionId: "ssh-1", host: "localhost", port: 81 });
    expect(html).toContain("Gateway");
    expect(html).not.toContain("Telnet device");
    expect(html).toContain("localhost =");
    expect(html).toContain('value="81"');
  });
  it("shows the HTTPS endpoint and the empty password with its placeholder", () => {
    const html = renderEditor({ pinnedSha256: pin });
    expect(html).toContain('value="443"');
    expect(html).toContain('type="password" autoComplete="off"');
    expect(html).toContain(language === "de" ? "Unverändert lassen" : "Leave unchanged");
    expect(html).toContain("SHA-256");
    expect(html).not.toContain('type="checkbox"');
  });
  it("requires confirmation for an unencrypted HTTP connection", () => {
    const html = renderEditor({ transport: "http", port: 81 });
    expect(html).toContain(language === "de" ? "Passwort und Token gehen unverschlüsselt durchs Netz." : "The password and token travel over the network unencrypted.");
    expect(html).toContain('type="checkbox" required');
    expect(html).toContain('value="81"');
  });
});

describe("NPM write permissions", () => {
  it.each([
    ["manage", false, "Lesen und schreiben", true],
    ["view", true, "Lesen und schreiben", true],
    ["hidden", true, "Lesen und schreiben", true],
    ["view", false, "Nur lesen", false],
    ["hidden", false, "Kein Zugriff auf Zertifikate", false],
  ] as const)("shows permissions for %s with admin %s", (certificates, admin, badge, writable) => {
    const html = renderSection({ kind: "data", snapshot: {
      ...data.snapshot, permissions: { ...data.snapshot.permissions, admin, certificates },
    } });
    expect(html).toContain(badge);
    expect(html.includes("Zuweisen…")).toBe(writable);
    expect(html.includes("Löschen…")).toBe(writable);
    expect(html.includes("Let’s Encrypt anlegen…")).toBe(writable);
    expect(html.includes("Erneuern")).toBe(writable);
    if (!admin && certificates === "view") expect(html).toContain("Der NPM-Benutzer darf Zertifikate nur lesen.");
    if (!admin && certificates === "hidden") expect(html).not.toContain("internal.test");
  });

  it("offers renewal only for the Let's Encrypt certificate", () => {
    const cards = renderSection(data).match(/<article\b.*?<\/article>/g) ?? [];
    expect(cards).toHaveLength(2);
    expect(cards.find(card => card.includes("web.test"))).toContain(">Erneuern…<");
    expect(cards.find(card => card.includes("internal.test"))).not.toContain(">Erneuern…<");
  });
});

const makeHost = (id: number, domain: string, patch: Partial<NpmHostSummary>): NpmHostSummary => ({
  id, domainNames: [domain], enabled: true, sslForced: false, certificateId: 0, http2: false, hsts: false, editable: true, ...patch,
});
const snapshot = {
  ...data.snapshot,
  proxyHosts: [
    makeHost(1, "editable.test", {}),
    makeHost(2, "already.test", { certificateId: letsEncrypt.id, enabled: false }),
    makeHost(3, "restricted.test", { editable: false }),
    makeHost(4, "replace.test", { certificateId: custom.id }),
  ],
};
const entry: StoreEntry = {
  path: "/certs/my-folder", folderName: "my-folder", domain: "internal.test",
  created: null, csr: null, project: null, errors: [],
  key: { file: "server.key", encrypted: false },
  certificate: {
    file: "leaf.pem", notBefore: 0, notAfter: 4_102_444_800, issuer: "CA", subject: "internal.test",
    names: ["INTERNAL.TEST"], selfSigned: "no", matchesRequest: true,
  },
};
const renderDialog = (action: NpmDialogAction, current = snapshot) =>
  renderToStaticMarkup(<NpmWriteDialog action={action} targets={[{ connection, snapshot: current }]}
    onClose={noop} onWrite={async () => undefined} onConnectionError={noop} onUncertain={noop} onDetachedError={noop} />);

describe("NPM write dialogs", () => {
  it("lists editable hosts and disables hosts already using the certificate", () => {
    const html = renderDialog({ kind: "assign", certificate: letsEncrypt });
    expect(html).toContain("editable.test");
    expect(html).toContain("Ohne Zertifikat · Aktiv");
    expect(html).toMatch(/<input type="radio" disabled=""[^>]*\/><span>already\.test/);
    expect(html).toContain("Web · Inaktiv · Bereits zugewiesen");
    expect(html).toContain("Internal · Aktiv");
    expect(html).not.toContain("restricted.test");
  });

  it("explains when there are no editable hosts", () => {
    const html = renderDialog({ kind: "assign", certificate: letsEncrypt }, { ...snapshot, proxyHosts: [snapshot.proxyHosts[2]] });
    expect(html).toContain("Keine bearbeitbaren Proxy-Hosts.");
    expect(html).not.toContain('type="radio"');
  });

  it("disables delete when either source reports that the certificate is in use", () => {
    const used = renderDialog({ kind: "delete", certificate: letsEncrypt });
    expect(used).toContain("Das Zertifikat ist einem Proxy-Host zugewiesen.");
    expect(used).toMatch(/<button type="submit" class="cert-danger" disabled=""[^>]*>Löschen<\/button>/);
    const emptyHosts = { ...snapshot, proxyHosts: [] };
    expect(renderDialog({ kind: "delete", certificate: custom }, emptyHosts)).toMatch(/type="submit" class="cert-danger" disabled=""/);
    expect(renderDialog({ kind: "delete", certificate: letsEncrypt }, emptyHosts)).not.toMatch(/type="submit" class="cert-danger" disabled=""/);
  });

  it.each([["user", "view"], ["all", "hidden"]] as const)(
    "warns and enables delete with %s visibility and %s proxy hosts",
    (visibility, proxyHosts) => {
      const html = renderDialog({ kind: "delete", certificate: letsEncrypt }, {
        ...snapshot, permissions: { ...snapshot.permissions, admin: false, visibility, proxyHosts },
      });
      expect(html).toContain('class="cert-notice cert-notice-warn">Verwendung in NPM nicht vollständig sichtbar. NPM lehnt das Löschen ab, solange das Zertifikat zugewiesen ist.');
      expect(html).toMatch(/type="submit" class="cert-danger" aria-busy="false"/);
    },
  );

  it("limits replacement to custom certificates and preselects matching names", () => {
    const other = { ...custom, niceName: "Other", id: 21, domainNames: ["unrelated.test"] };
    const html = renderToStaticMarkup(<ReplaceCertificateField snapshot={{ ...snapshot, certificates: [...snapshot.certificates, other] }} names={["INTERNAL.TEST."]} />);
    expect(html).toContain('<option value="2" selected="">Internal</option>');
    expect(html).toContain('<option value="21">Other</option>');
    expect(html).not.toContain('<option value="1"');
  });

  it("shows the private key warning, folder name, and a single primary button", () => {
    const html = renderDialog({ kind: "upload", entry });
    expect(html).toContain("Der private Schlüssel wird an NPM übertragen.");
    expect(html).toContain('value="my-folder"');
    expect(html.match(/class="cert-primary"/g)).toHaveLength(1);
    expect(html).not.toContain('type="password"');
    const encrypted = renderDialog({ kind: "upload", entry: { ...entry, key: { file: "server.key", encrypted: true } } });
    expect(encrypted).toContain('name="keyPassphrase"');
    expect(encrypted).toContain('type="password"');
  });

  it("disables upload on the local card and explains when the certificate has expired", () => {
    const html = renderToStaticMarkup(<EntryCard entry={entry} now={4_102_444_800} onView={noop} onReveal={noop}
      onExport={noop} onUpload={noop} />);
    expect(html).toMatch(/<button type="button" disabled="" aria-describedby="[^"]+">Nach NPM hochladen…<\/button>/);
    expect(html).toContain("Das lokale Zertifikat ist abgelaufen.");
  });

  it.each(["*.example.com", "127.0.0.1", "2001:db8::1", "one.test two.test"])("rejects invalid HTTP-01 domains (%s)", value => {
    expect(letsEncryptDomains(value)).toBeNull();
  });

  it("accepts comma- and newline-separated names and requires agreement", () => {
    expect(letsEncryptDomains("  A.example.com, b.example.com\nc.example.com\r\n")).toEqual(["a.example.com", "b.example.com", "c.example.com"]);
    const html = renderDialog({ kind: "create" });
    expect(html).toContain('type="checkbox" required=""');
    expect(html).toContain("letsencrypt.org/repository");
    expect(html).toMatch(/<button type="submit" class="cert-primary" disabled=""[^>]*>Zertifikat anlegen<\/button>/);
  });

  it.each([
    { minor: 12, revision: 6, email: true, keyType: false },
    { minor: 13, revision: 0, email: false, keyType: false },
    { minor: 14, revision: 0, email: false, keyType: true },
    { minor: 17, revision: 1, email: false, keyType: true },
  ])("shows the supported creation fields on NPM 2.$minor.$revision", ({ minor, revision, email, keyType }) => {
    const html = renderDialog({ kind: "create" }, { ...snapshot, version: { major: 2, minor, revision } });
    expect(html.includes('name="email"')).toBe(email);
    expect(html.includes("Let’s Encrypt erhält die E-Mail-Adresse des NPM-Benutzers.")).toBe(!email);
    expect(html.includes('name="keyType"')).toBe(keyType);
    if (email) expect(html).toMatch(/<input type="email"[^>]*required=""/);
    if (keyType) expect(html).toContain('<option value="ecdsa" selected="">ECDSA</option>');
  });

  it("defines the same NPM write and permission keys in German and English", () => {
    const keys = (dictionary: typeof en | typeof de) => Object.keys(dictionary).filter(key => /^npm\.(write|permissions)\./.test(key)).sort();
    expect(keys(de)).toEqual(keys(en));
    expect(keys(en)).not.toHaveLength(0);
    for (const kind of ["upload", "assign", "renew", "delete", "create"]) {
      for (const suffix of ["title", "submit", "busy", "done"]) {
        expect(keys(en)).toContain(`npm.write.${kind}.${suffix}`);
      }
    }
  });
});
