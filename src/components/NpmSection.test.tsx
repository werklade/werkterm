import { afterEach, describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { setLanguage } from "../i18n";
import type { NpmCertificate, NpmConnection } from "../lib/npm";
import type { SavedSession } from "../lib/sessions";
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
const data: NpmLoadState = { kind: "data", snapshot: { version: "2.13.4", fetchedAt: now, certificates: [letsEncrypt, custom], truncated: false } };
const renderSection = (state: NpmLoadState, query = "", onlyProblems = false) => {
  const html = renderToStaticMarkup(<NpmSectionView connection={connection} state={state} query={query} onlyProblems={onlyProblems}
    now={now} onRefresh={noop} onRetry={noop} onEdit={noop} onTrust={noop} />);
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
    expect(html).toContain("Let&#x27;s Encrypt");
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
