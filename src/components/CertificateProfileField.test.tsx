import { afterEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { ReactElement } from "react";
import { setLanguage } from "../i18n";
import type { CertInfo, CertView, CsrView, StoreEntry, SubjectOrg } from "../lib/certs";
import type { CertOrgProfile } from "../lib/settings";
import { CertViewResult, FetchResultView } from "./CertificateCard";
import { CertificateProfileField } from "./CertificateProfileField";
import { EntryCard } from "./CertificateOverview";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ revealItemInDir: vi.fn() }));
vi.mock("@tauri-apps/api/path", () => ({ join: vi.fn() }));
afterEach(() => setLanguage("de"));

const noop = () => undefined;
const render = (element: ReactElement) => renderToStaticMarkup(element);
const org = (patch: Partial<SubjectOrg> = {}): SubjectOrg => ({ organization: "Muster GmbH", locality: "Berlin", state: "Berlin", country: "DE", ...patch });
const profile = (name: string, patch: Partial<CertOrgProfile> = {}): CertOrgProfile => ({ name, ...org(), ...patch });
const empty = org({ organization: "", locality: "", state: "", country: "" });

const entry = (subjectOrg?: SubjectOrg, patch: Partial<StoreEntry> = {}): StoreEntry => ({
  folderName: "example.com-2026-12-03", path: "/certs/example.com-2026-12-03", domain: "example.com", created: "2026-12-03", project: null,
  csr: { file: "example.com.csr", names: ["example.com"], keyDescription: "RSA 3072", ...(subjectOrg ? { subjectOrg } : {}) },
  key: { file: "example.com.key", encrypted: false }, certificate: null, errors: [], ...patch,
});
const card = (item: StoreEntry, profileProps: Partial<NonNullable<Parameters<typeof EntryCard>[0]["profile"]>> = {}, profiles: CertOrgProfile[] = [profile("Muster GmbH")]) =>
  render(<EntryCard entry={item} now={1_800_000_000} onView={noop} onReveal={noop} onExport={noop} profile={{ profiles, onProfilesChange: noop, onAssign: noop, ...profileProps }} />);

describe("profile row in the overview card", () => {
  it("shows the matching profile with the automatic badge and the change button", () => {
    const html = card(entry(org()));
    expect(html).toContain("<dt>Profil</dt>");
    expect(html).toContain("Muster GmbH");
    expect(html).toContain('cert-badge cert-badge-neutral">automatisch<');
    expect(html).toMatch(/<button[^>]*class="cert-small-button"[^>]*>Ändern<\/button>/);
    expect(html).not.toContain("weitere");
    expect(html).not.toContain("Als Profil speichern");
  });
  it("places the row after the other fields and before the names", () => {
    const html = card(entry(org()));
    expect(html.indexOf("<dt>Profil</dt>")).toBeGreaterThan(html.indexOf("<dt>Schlüssel</dt>"));
    expect(html.indexOf("<dt>Profil</dt>")).toBeLessThan(html.indexOf('<ul class="cert-sans">'));
    expect(html).toMatch(/<div class="cert-field cert-field-wide"><dt>Profil<\/dt>/);
  });
  it("names the count of further matching profiles in both numbers", () => {
    expect(card(entry(org()), {}, [profile("A"), profile("B")])).toContain("1 weiteres Profil passt");
    expect(card(entry(org()), {}, [profile("A"), profile("B"), profile("C")])).toContain("2 weitere Profile passen");
    setLanguage("en");
    expect(card(entry(org()), {}, [profile("A"), profile("B"), profile("C")])).toContain("2 more profiles match");
  });
  it("shows the stored choice without the automatic badge", () => {
    const html = card(entry(org()), { assignment: "Zeta" }, [profile("Alpha"), profile("Zeta")]);
    expect(html).toContain('<span class="cert-profile-name">Zeta</span>');
    expect(html).not.toContain("automatisch");
    expect(html).toContain(">Ändern<");
  });
  it("shows an explicit no-profile choice", () => {
    const html = card(entry(org()), { assignment: "" });
    expect(html).toContain('<span class="cert-profile-name">Kein Profil</span>');
    expect(html).not.toContain("automatisch");
  });
  it("falls back to the automatic match when the stored profile is gone", () => {
    const html = card(entry(org()), { assignment: "Deleted" });
    expect(html).toContain('<span class="cert-profile-name">Muster GmbH</span>');
    expect(html).toContain("automatisch");
  });
  it("offers saving and changing when no profile matches", () => {
    const html = card(entry(org({ organization: "Other AG" })));
    expect(html).toContain("Kein passendes Profil");
    expect(html).toContain(">Als Profil speichern<");
    expect(html).toContain(">Ändern<");
    expect(html).not.toContain("cert-badge-neutral\">automatisch");
  });
  it("shows a dash without data and offers changing only when profiles exist", () => {
    const withProfiles = card(entry(), {}, [profile("Muster GmbH")]);
    expect(withProfiles).toContain('<span class="cert-profile-name">–</span>');
    expect(withProfiles).toContain(">Ändern<");
    expect(withProfiles).not.toContain("Als Profil speichern");
    const without = card(entry(empty), {}, []);
    expect(without).toContain('<span class="cert-profile-name">–</span>');
    expect(without).not.toContain(">Ändern<");
  });
  it("uses the data of the certificate when the CSR has none", () => {
    const html = card(entry(empty, { certificate: { file: "a.crt", subject: "CN=a", issuer: "CN=CA", notAfter: 1_900_000_000, notBefore: 1_800_000_000, names: [], selfSigned: "no", matchesRequest: true, subjectOrg: org() } }));
    expect(html).toContain('<span class="cert-profile-name">Muster GmbH</span>');
  });
  it("lets the project of the entry decide between matching profiles", () => {
    const html = card(entry(org(), { project: "Kunde A" }), {}, [profile("Alpha"), profile("Zeta", { project: "Kunde A" })]);
    expect(html).toContain('<span class="cert-profile-name">Zeta</span>');
    expect(html).toContain("1 weiteres Profil passt");
  });
  it("shows the automatic result of an archived entry without any button", () => {
    const html = card(entry(org({ organization: "Other AG" })), { readOnly: true, onAssign: undefined });
    expect(html).toContain("Kein passendes Profil");
    expect(html).not.toContain("Als Profil speichern");
    expect(html).not.toContain(">Ändern<");
    const matched = card(entry(org()), { readOnly: true });
    expect(matched).toContain("automatisch");
    expect(matched).not.toContain(">Ändern<");
  });
  it("has no row without profile data", () => {
    const html = render(<EntryCard entry={entry(org())} now={1_800_000_000} onView={noop} onReveal={noop} onExport={noop} />);
    expect(html).not.toContain("<dt>Profil</dt>");
  });
  it("escapes markup in profile names", () => {
    const html = card(entry(org()), {}, [profile("<img src=x onerror=alert(1)>")]);
    expect(html).not.toContain("<img");
    expect(html).toContain("&lt;img");
  });
  it("labels the change button for screen readers", () => {
    expect(card(entry(org()))).toContain('aria-label="Profil ändern"');
  });
});

describe("profile row in the viewer", () => {
  const cert = (patch: Partial<CertInfo> = {}): CertInfo => ({
    parse_error: false, subject: "O=Muster GmbH, CN=example.com", issuer: "CN=CA", serial: "01", version: 3, not_before: 1, not_after: 2, status: "valid", days_left: 400, days_until_valid: null,
    sans: [], sans_truncated: false, subject_key_id: null, authority_key_id: null, key_usage: [], extended_key_usage: [], is_ca: false, path_len: null,
    public_key: "RSA 2048 Bit", signature_algorithm: "sha256WithRSAEncryption", self_signed: "no", sha1: "11", sha256: "22", subject_org: org(), ...patch,
  });
  const csr = (patch: Partial<CsrView> = {}): CsrView => ({ subject: "O=Muster GmbH, CN=example.com", sans: [], public_key: "RSA 3072", signature_algorithm: "sha256WithRSAEncryption", signature_valid: true, subject_org: org(), ...patch });
  const view = (patch: Partial<CertView> = {}): CertView => ({ kind: "certificates", certificates: [cert()], csr: null, contains_private_key: false, skipped_blocks: 0, chain_ordered: true, ...patch });
  // null: the viewer gets no profile props at all.
  const result = (value: CertView, profiles: CertOrgProfile[] | null = [profile("Muster GmbH")]) =>
    render(<CertViewResult view={value} onCopy={noop} profiles={profiles ?? undefined} onProfilesChange={profiles ? noop : undefined} />);

  it("shows the profile of a request card without a change button", () => {
    const html = result(view({ kind: "csr", certificates: [], csr: csr() }));
    expect(html).toContain("<dt>Profil</dt>");
    expect(html).toContain('<span class="cert-profile-name">Muster GmbH</span>');
    expect(html).toContain("automatisch");
    expect(html).not.toContain(">Ändern<");
  });
  it("offers saving a request's data as a profile when none matches", () => {
    const html = result(view({ kind: "csr", certificates: [], csr: csr({ subject_org: org({ organization: "New AG" }) }) }));
    expect(html).toContain("Kein passendes Profil");
    expect(html).toContain(">Als Profil speichern<");
    expect(html).not.toContain(">Ändern<");
  });
  it("shows a dash and no buttons for a request without organisation data", () => {
    const html = result(view({ kind: "csr", certificates: [], csr: csr({ subject_org: empty }) }));
    expect(html).toContain('<span class="cert-profile-name">–</span>');
    expect(html).not.toContain("<button type=\"button\" class=\"cert-small-button\"");
    const missing = result(view({ kind: "csr", certificates: [], csr: csr({ subject_org: undefined }) }));
    expect(missing).toContain('<span class="cert-profile-name">–</span>');
  });
  it("shows the row only for the first certificate of a chain", () => {
    const html = result(view({ certificates: [cert(), cert({ subject_org: org({ organization: "CA" }) }), cert({ subject_org: org({ organization: "Root" }) })] }));
    expect(html.match(/<dt>Profil<\/dt>/g)).toHaveLength(1);
    expect(html.indexOf("<dt>Profil</dt>")).toBeLessThan(html.indexOf("Zertifikat 2"));
  });
  it("shows the row on the certificate and on the request of the same file", () => {
    expect(result(view({ csr: csr() })).match(/<dt>Profil<\/dt>/g)).toHaveLength(2);
  });
  it("hides the row without profile props and for server results", () => {
    expect(render(<CertViewResult view={view({ csr: csr() })} onCopy={noop} />)).not.toContain("<dt>Profil</dt>");
    expect(result(view(), null)).not.toContain("<dt>Profil</dt>");
    const fetched = render(<FetchResultView result={{ host: "example.com", port: 443, address: "1.2.3.4:443", tls_version: "TLSv1.3", cipher_suite: null, handshake_error: null, certificates: [cert()], host_match: "san", chain_ordered: true }} onCopy={noop} />);
    expect(fetched).not.toContain("<dt>Profil</dt>");
  });
});

describe("profile field on its own", () => {
  it("renders the labelled row for a definition list", () => {
    const html = render(<dl><CertificateProfileField subject={org()} profiles={[profile("Muster GmbH")]} onProfilesChange={noop} /></dl>);
    expect(html).toMatch(/^<dl><div class="cert-field cert-field-wide"><dt>Profil<\/dt><dd>/);
    expect(html).not.toContain("<select");
    // The live region is always there (empty), so a later message is announced.
    expect(html).toContain('<p class="cert-muted cert-hint" role="status"></p>');
  });
  it("explains why data cannot be saved as a profile", () => {
    const html = render(<CertificateProfileField subject={org({ organization: "Other AG", country: "DEU" })} profiles={[profile("Muster GmbH")]} onProfilesChange={noop} />);
    expect(html).not.toContain("Als Profil speichern</button>");
    expect(html).toContain("Land besteht aus zwei Buchstaben, zum Beispiel DE.");
  });
  it("is English in English", () => {
    setLanguage("en");
    const html = render(<CertificateProfileField subject={org({ organization: "Other" })} profiles={[profile("Muster GmbH")]} onProfilesChange={noop} onAssign={noop} />);
    expect(html).toContain("No matching profile");
    expect(html).toContain(">Save as profile<");
    expect(html).toContain(">Change<");
  });
});
