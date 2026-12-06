import type { ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import de from "../../i18n/de.json";
import en from "../../i18n/en.json";
import { setLanguage } from "../../i18n";
import { emptyOrg } from "../../lib/certs";
import { livePaths, orgOptions, serverPrepareBlock, snapshotLivePaths } from "../../lib/renewal";
import {
  certificate, certificatePath, entry, importedEntry, importResult, installPlan, installResult, plan, reloadResult, renewalRecord, scan, server, verifyResult, vhost,
} from "../../lib/renewal.fixtures";
import { classifyInstallError, classifyReloadError } from "../../lib/renewalInstall";
import { EntryCard } from "../CertificateOverview";
import { ServerSectionView } from "../ServerSection";
import { RenewalRowActions } from "./RenewalActions";
import { PreparedSummary } from "./RenewalDialog";
import { RenewalDiscardDialog, ServerOnlyDiscardDialog } from "./RenewalDiscardDialog";
import { ImportPreview } from "./RenewalImportDialog";
import {
  InstallFailureView, InstallPlanView, InstallResultView, ReloadErrorView, ReloadResultView, RenewalInstallDialog, ServedCheckList,
} from "./RenewalInstallDialog";
import { RenewalPlanView, type PlanViewProps } from "./RenewalPlanView";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ revealItemInDir: vi.fn() }));
vi.mock("@tauri-apps/api/path", () => ({ join: vi.fn() }));

afterEach(() => setLanguage("de"));

const noop = () => undefined;
const render = (element: ReactElement) => renderToStaticMarkup(element);
const count = (html: string, text: string) => html.split(text).length - 1;
const buttons = (html: string) => [...html.matchAll(/<button([^>]*)>([^<]*)<\/button>/g)].map(match => ({
  attributes: match[1], text: match[2], disabled: /\bdisabled=""/.test(match[1]),
}));
const button = (html: string, text: string) => buttons(html).find(item => item.text === text);

const planView = (patch: Partial<PlanViewProps> = {}) => {
  const shown = patch.plan ?? plan();
  return render(<RenewalPlanView plan={shown} domain="example.test" fromText="2026-12" toText="2027-06" periodError="" onFrom={noop} onTo={noop}
    keyId="rsa-3072" onKey={noop} orgs={orgOptions(emptyOrg(), [])} orgId="none" onOrg={noop} orgError="" passphraseOn={false} passphrase=""
    passphraseVisible={false} onPassphraseOn={noop} onPassphrase={noop} onPassphraseVisible={noop}
    repeat="" repeatVisible={false} repeatError="" onRepeat={noop} onRepeatVisible={noop} disabled={false}
    blockReason={serverPrepareBlock(shown)} blockId="block" {...patch} />);
};

describe("renewal plan", () => {
  it("shows domain, names, period, key, targets, OpenSSL and sudo status", () => {
    const html = planView();
    for (const value of [
      "example.test", 'type="month"', 'value="2026-12"', 'value="2027-06"', "12.2026-06.2027", "RSA 3072", "Zielpfade auf dem Server",
      "/etc/apache2/ssl.key/example.test/12.2026-06.2027/example.test.key", "/etc/apache2/ssl.csr/example.test/12.2026-06.2027/example.test.csr",
      "OpenSSL 3.0.2", de["server.sudo.notNeeded"],
    ]) expect(html).toContain(value);
    expect(html).toMatch(/<option(?=[^>]*value="rsa-3072")(?=[^>]*selected)[^>]*>RSA 3072<\/option>/);
    for (const choice of ["RSA 2048", "RSA 4096", "ECDSA P-256", "ECDSA P-384"]) expect(html).toContain(`>${choice}</option>`);
    expect(html).not.toContain("cert-notice-bad");
  });

  it("tells the user to choose the www name as an option when ordering, in both languages", () => {
    expect(planView()).toContain("www.example.test beim Bestellen als Option wählen");
    setLanguage("en");
    expect(planView()).toContain("Choose www.example.test as an option when ordering");
    expect(planView({ plan: plan({ orderOptions: [] }) })).not.toContain("as an option when ordering");
  });

  it("lists dropped names and shows non-blocking warnings without blocking", () => {
    const shown = plan({ droppedNames: ["old.example.test"], warnings: ["SERVER_CERTS_RENEWAL_KEY_TYPE_CHANGED", "SERVER_CERTS_RENEWAL_NAMES_DROPPED"] });
    const html = planView({ plan: shown });
    expect(html).toContain("Nicht in der Anforderung: old.example.test");
    expect(html).toContain(de["error.SERVER_CERTS_RENEWAL_KEY_TYPE_CHANGED"]);
    expect(html).toContain(de["error.SERVER_CERTS_RENEWAL_NAMES_DROPPED"]);
    expect(html).toContain("cert-notice-warn");
    expect(html).not.toContain("cert-notice-bad");
    expect(serverPrepareBlock(shown)).toBeNull();
  });

  it.each([
    ["SERVER_CERTS_WRITE_UNSAFE_PATH"], ["SERVER_CERTS_RENEWAL_PERIOD_EXISTS"], ["SERVER_CERTS_RENEWAL_OPENSSL_MISSING"],
  ] as const)("shows the blocking warning %s as a red notice with the reason once", code => {
    const shown = plan({ warnings: [code] });
    const html = planView({ plan: shown });
    const text = de[`error.${code}`];
    expect(serverPrepareBlock(shown)).toBe(text);
    expect(html).toMatch(/<div id="block" class="cert-notice cert-notice-bad">/);
    expect(count(html, text)).toBe(1);
    expect(html).not.toContain("cert-notice-warn");
  });

  it("names the missing OpenSSL even when the plan carries no warning for it", () => {
    const html = planView({ plan: plan({ openssl: { available: false, path: null, version: null } }) });
    expect(html).toContain(de["error.SERVER_CERTS_RENEWAL_OPENSSL_MISSING"]);
  });

  it("marks a period error at the field and links it", () => {
    const html = planView({ periodError: de["renewal.period.order"] });
    expect(html).toContain(`role="alert">${de["renewal.period.order"]}</p>`);
    expect(html).toContain('aria-invalid="true"');
    expect(html).toMatch(/aria-describedby="[^"]*-period-error"/);
  });

  it("switches to local mode outside a store layout: no period, no server paths, passphrase off by default", () => {
    const html = planView({ plan: plan({ layout: "none", keyPath: null, csrPath: null, create: [] }) });
    expect(html).toContain(de["renewal.local.info"]);
    expect(html).not.toContain('type="month"');
    expect(html).not.toContain(de["renewal.target"]);
    expect(html).not.toContain("cert-notice-bad");
    expect(html).toMatch(/<input(?=[^>]*type="checkbox")[^>]*>/);
    expect(html).not.toMatch(/<input(?=[^>]*type="checkbox")(?=[^>]*checked)[^>]*>/);
    expect(html).not.toContain('type="password"');
  });

  it("asks for the passphrase only after it was switched on", () => {
    const html = planView({ plan: plan({ layout: "none" }), passphraseOn: true, passphrase: "x" });
    expect(html).toMatch(/<input(?=[^>]*type="checkbox")(?=[^>]*checked)[^>]*>/);
    expect(html).toContain('type="password"');
    expect(html).toContain(de["renewal.passphrase.hint"]);
  });

  it("asks for the passphrase twice and marks a differing repetition", () => {
    const html = planView({ plan: plan({ layout: "none" }), passphraseOn: true, passphrase: "x", repeat: "y", repeatError: de["keygen.mismatch"] });
    expect(count(html, 'type="password"')).toBe(2);
    expect(html).toContain(`>${de["keygen.repeat"]}</label>`);
    expect(html).toMatch(/<input(?=[^>]*aria-invalid="true")(?=[^>]*aria-describedby="[^"]*-repeat-error")[^>]*>/);
    expect(html).toContain(`role="alert">${de["keygen.mismatch"]}</p>`);
    expect(planView({ plan: plan({ layout: "none" }), passphraseOn: true })).not.toContain(de["keygen.mismatch"]);
  });

  it("shows the month format as placeholder and hint in both languages", () => {
    const html = planView();
    expect(count(html, 'placeholder="JJJJ-MM"')).toBe(2);
    expect(html).toContain(de["renewal.period.format"]);
    expect(html).toMatch(/aria-describedby="[^"]*-period-format"/);
    setLanguage("en");
    expect(count(planView(), 'placeholder="YYYY-MM"')).toBe(2);
  });

  it("keeps the month inputs usable while a plan loads unless told otherwise", () => {
    const monthDisabled = (html: string) => /<input(?=[^>]*type="month")(?=[^>]*disabled="")[^>]*>/.test(html);
    expect(monthDisabled(planView({ disabled: true, periodDisabled: false }))).toBe(false);
    expect(monthDisabled(planView({ disabled: true }))).toBe(true);
  });

  it("preselects no profile for DV certificates", () => {
    const html = planView({ orgs: orgOptions(emptyOrg(), []), orgId: "none" });
    expect(html).toContain(`>${de["cert.req.profile.none"]}</option>`);
    expect(html).not.toContain("aus Zertifikat");
    const withOrg = planView({ orgs: orgOptions({ ...emptyOrg(), organization: "Muster GmbH" }, []), orgId: "certificate" });
    expect(withOrg).toContain("Muster GmbH (aus Zertifikat)");
  });
});

describe("prepared renewal summary", () => {
  const view = { mode: "server" as const, recordFolder: "/certs/example.test-2026-12-06", csrPem: "-----BEGIN CERTIFICATE REQUEST-----\nAAAA\n-----END CERTIFICATE REQUEST-----\n",
    csrPath: "/etc/apache2/ssl.csr/x.csr", keyPath: "/etc/apache2/ssl.key/x.key", period: "12.2026-06.2027", warnings: [] };

  it("shows CSR, copy button, folder, period and the next steps including the www option", () => {
    const html = render(<PreparedSummary view={view} orderOptions={["www.example.test"]} copied={false} headingId="h" onCopy={noop} onReveal={noop} />);
    for (const value of [
      "BEGIN CERTIFICATE REQUEST", de["cert.req.copyCsr"], "/certs/example.test-2026-12-06", "12.2026-06.2027", de["renewal.done.server"],
      "CSR bei der CA einreichen.", "www.example.test beim Bestellen als Option wählen", de["renewal.next.import"],
    ]) expect(html).toContain(value);
    expect(button(html, de["cert.req.copyCsr"])).toBeDefined();
    expect(render(<PreparedSummary view={view} orderOptions={[]} copied headingId="h" onCopy={noop} onReveal={noop} />)).toContain(de["cert.req.copied"]);
  });
});

describe("import preview", () => {
  it("shows the certificate, chain, excluded roots, duplicates and skipped files", () => {
    const html = render(<ImportPreview expectedNames={["example.test", "www.example.test"]} result={importResult({
      duplicates: 2, ignored: [{ name: "readme.txt", reason: "not_certificate" }, { name: "x.bin", reason: "future_reason" }], ignoredMore: 3,
    })} />);
    for (const value of [
      "CN=example.test", "CN=Example Issuing CA", "www.example.test", "1 Zertifikat in der Kette", de["renewal.import.roots"], "CN=Example Root",
      "2 doppelte Zertifikate ignoriert", "readme.txt: Kein Zertifikat", "x.bin: future_reason", "3 weitere Dateien übersprungen",
    ]) expect(html).toContain(value);
    expect(html).not.toContain("Zusätzlich im Zertifikat");
    expect(html).not.toContain("cert-notice-warn");
  });

  it("lists extra names as information, not as a warning", () => {
    const result = importResult({ leaf: { ...importResult().leaf, sans: ["DNS:example.test", "DNS:www.example.test", "DNS:extra.example.test"] } });
    const html = render(<ImportPreview expectedNames={["example.test", "www.example.test"]} result={result} />);
    expect(html).toContain('<p class="cert-notice cert-notice-info">Zusätzlich im Zertifikat: extra.example.test</p>');
    expect(html).not.toContain("cert-notice-warn");
    setLanguage("en");
    expect(render(<ImportPreview expectedNames={["example.test", "www.example.test"]} result={result} />)).toContain("Also in the certificate: extra.example.test");
  });

  it("shows names_missing and other warnings translated as a warning", () => {
    const html = render(<ImportPreview expectedNames={["example.test", "missing.example.test"]} result={importResult({ warnings: ["names_missing", "chain_incomplete"] })} />);
    expect(html).toContain('class="cert-notice cert-notice-warn"');
    expect(html).toContain(de["cert.import.warning.names_missing"]);
    expect(html).toContain(de["cert.import.warning.chain_incomplete"]);
    setLanguage("en");
    expect(render(<ImportPreview expectedNames={["example.test"]} result={importResult({ warnings: ["names_missing"] })} />)).toContain(en["cert.import.warning.names_missing"]);
  });

  it("has texts for every backend warning and skip reason in both languages", () => {
    for (const catalog of [de, en] as Record<string, string>[]) {
      for (const code of ["chain_incomplete", "chain_expired", "leaf_not_current", "names_missing", "older_leaf_ignored"]) expect(catalog).toHaveProperty([`cert.import.warning.${code}`]);
      for (const code of ["not_certificate", "ignored_extension", "encrypted", "unsupported_method", "symlink", "unsafe_name", "nested_zip"]) expect(catalog).toHaveProperty([`cert.import.ignored.${code}`]);
    }
  });
});

describe("discard dialog", () => {
  const remote = { keyPath: "/etc/ssl.key/example.test/12.2026-06.2027/it's.key", csrPath: "/etc/ssl.csr/example.test/12.2026-06.2027/a.csr" };
  const dialog = (patch: { entry?: ReturnType<typeof entry>; remote?: typeof remote | null; live?: ReadonlySet<string> | null } = {}) => render(
    <RenewalDiscardDialog entry={patch.entry ?? entry()} remote={patch.remote === undefined ? remote : patch.remote}
      live={patch.live === undefined ? new Set() : patch.live} baseDir="/certs" onCopy={async () => true} onChanged={noop} onClose={noop} />);

  it("shows server name, exact paths, quoted commands and the no-delete note in server mode", () => {
    const html = dialog();
    expect(html).toContain(server.name);
    expect(html).toContain("rm -- &#x27;/etc/ssl.key/example.test/12.2026-06.2027/it&#x27;\\&#x27;&#x27;s.key&#x27;");
    expect(html).toContain("rmdir -- ");
    expect(html).toContain(de["renewal.discard.note"]);
    expect(html).toContain(de["renewal.discard.copyCommands"]);
  });
  it("has exactly one primary button", () => {
    expect(count(dialog(), "cert-primary")).toBe(1);
    expect(button(dialog(), de["renewal.discard.run"])).toBeDefined();
  });
  it("shows no server commands once the folder holds a certificate", () => {
    const html = dialog({ entry: entry({ certificate: {} as never }) });
    expect(html).not.toContain("rm -- ");
    expect(html).not.toContain("rmdir -- ");
    expect(html).not.toContain(de["renewal.discard.copyCommands"]);
    expect(html).toContain("example.test-2026-12-06");
  });
  it("points to the record when the paths are unknown, and shows no server part in local mode", () => {
    expect(dialog({ remote: null })).toContain(de["renewal.discard.noPaths"]);
    const local = dialog({ entry: entry({ renewal: renewalRecord({ mode: "local", serverName: "", period: null, keyOnServer: false }) }) });
    expect(local).not.toContain(de["renewal.discard.note"]);
    expect(local).toContain("example.test-2026-12-06");
  });
  it("shows a live key with a warning and keeps it and its folder out of the commands", () => {
    const html = dialog({ live: livePaths(scan([vhost(certificate(90), { tls: { ...vhost(certificate(90)).tls, certificateKeyFiles: [remote.keyPath] } })])) });
    expect(html).toContain(de["renewal.discard.live"].replace("{path}", "/etc/ssl.key/example.test/12.2026-06.2027/it&#x27;s.key"));
    expect(html).toMatch(/class="cert-notice cert-notice-warn">Wird von Apache verwendet/);
    expect(html).not.toContain("rm -- &#x27;/etc/ssl.key/");
    expect(html).not.toContain("rmdir -- &#x27;/etc/ssl.key/");
    expect(html).toContain("rm -- &#x27;/etc/ssl.csr/example.test/12.2026-06.2027/a.csr&#x27;");
    expect(html).not.toContain(de["renewal.discard.unchecked"]);
  });
  it("shows no commands at all when every path is live", () => {
    const html = dialog({ live: new Set([remote.keyPath, remote.csrPath]) });
    expect(html).not.toContain("rm -- ");
    expect(html).not.toContain("rmdir -- ");
    expect(html).not.toContain(de["renewal.discard.copyCommands"]);
    expect(html).not.toContain(de["renewal.discard.noPaths"]);
    expect(count(html, "Wird von Apache verwendet")).toBe(2);
  });
  it("notes an unchecked server and shows no commands (overview without a snapshot)", () => {
    const live = snapshotLivePaths(undefined, "key");
    const html = dialog({ live });
    expect(live).toBeNull();
    expect(html).toContain(de["renewal.discard.unchecked"]);
    expect(html).not.toContain("rm -- ");
    setLanguage("en");
    expect(dialog({ live: null })).toContain(en["renewal.discard.unchecked"]);
  });
  it("has texts in both languages and no leftovers of the server discard", () => {
    for (const catalog of [de, en] as Record<string, string>[]) {
      for (const key of ["live", "unchecked", "note", "commands", "rmdirNote", "noPaths", "copyCommands", "server", "local", "run", "busy", "done", "archived"]) {
        expect(catalog).toHaveProperty([`renewal.discard.${key}`]);
      }
      expect(catalog).not.toHaveProperty(["error.SERVER_CERTS_RENEWAL_DISCARD_INCOMPLETE"]);
      expect(catalog).not.toHaveProperty(["renewal.discard.kept"]);
    }
  });
});

describe("server-only discard", () => {
  const periods = [
    { period: "12.2026-06.2027", keyPath: "/etc/ssl.key/example.test/12.2026-06.2027/a.key", csrPath: "/etc/ssl.csr/example.test/12.2026-06.2027/a.csr" },
    { period: "06.2027-12.2027", keyPath: "/etc/ssl.key/example.test/06.2027-12.2027/a.key", csrPath: null },
  ];
  const html = render(<ServerOnlyDiscardDialog info={{ serverName: server.name, name: "example.test", periods }} live={new Set()} onCopy={async () => true} onClose={noop} />);

  it("enables discard but not import for a row with scanned periods and no local entry", () => {
    const row = render(<RenewalRowActions cert={certificate(90, { preparedPeriods: periods })} connection={server} name="example.test" entries={[]} folderReady onAction={noop} />);
    expect(button(row, de["renewal.discard.open"])?.disabled).toBe(false);
    expect(button(row, de["renewal.import.open"])?.disabled).toBe(true);
  });

  it("shows server, periods, paths, quoted commands and the note, without archive step", () => {
    for (const value of [
      server.name, "12.2026-06.2027, 06.2027-12.2027", "rm -- &#x27;/etc/ssl.key/example.test/12.2026-06.2027/a.key&#x27;",
      "rm -- &#x27;/etc/ssl.csr/example.test/12.2026-06.2027/a.csr&#x27;", "rmdir -- &#x27;/etc/ssl.key/example.test/06.2027-12.2027&#x27;",
      de["renewal.discard.note"], de["renewal.discard.copyCommands"],
    ]) expect(html).toContain(value);
    expect(html).not.toContain(de["renewal.discard.run"]);
    expect(html).not.toContain(de["renewal.discard.local"].slice(0, 12));
    expect(count(html, "cert-primary")).toBe(1);
    expect(button(html, de["common.close"])).toBeDefined();
  });

  it("keeps a live key of a prepared period and its folder out of the commands", () => {
    const live = livePaths(scan([vhost(certificate(90), { tls: { ...vhost(certificate(90)).tls, certificateKeyFiles: ["/etc/ssl.key//example.test/06.2027-12.2027/a.key"] } })]));
    const shown = render(<ServerOnlyDiscardDialog info={{ serverName: server.name, name: "example.test", periods }} live={live} onCopy={async () => true} onClose={noop} />);
    expect(shown).toContain(de["renewal.discard.live"].replace("{path}", "/etc/ssl.key/example.test/06.2027-12.2027/a.key"));
    expect(shown).not.toContain("rm -- &#x27;/etc/ssl.key/example.test/06.2027-12.2027/a.key&#x27;");
    expect(shown).not.toContain("rmdir -- &#x27;/etc/ssl.key/example.test/06.2027-12.2027&#x27;");
    expect(shown).toContain("rmdir -- &#x27;/etc/ssl.key/example.test/12.2026-06.2027&#x27;");
  });
});

describe("plan block for an already prepared period", () => {
  const exists = plan({ warnings: ["SERVER_CERTS_RENEWAL_PERIOD_EXISTS"] });
  it("shows the specific text when the period is prepared on the server, the generic one otherwise", () => {
    const specific = planView({ plan: exists, preparedPeriods: ["12.2026-06.2027"], blockReason: serverPrepareBlock(exists, ["12.2026-06.2027"]) });
    expect(specific).toContain(de["renewal.block.prepared"]);
    expect(specific).not.toContain(de["error.SERVER_CERTS_RENEWAL_PERIOD_EXISTS"]);
    expect(serverPrepareBlock(exists, ["12.2026-06.2027"])).toBe(de["renewal.block.prepared"]);
    const other = planView({ plan: exists, preparedPeriods: ["01.2027-06.2027"], blockReason: serverPrepareBlock(exists, ["01.2027-06.2027"]) });
    expect(other).toContain(de["error.SERVER_CERTS_RENEWAL_PERIOD_EXISTS"]);
    expect(other).not.toContain(de["renewal.block.prepared"]);
    expect(planView({ plan: exists })).toContain(de["error.SERVER_CERTS_RENEWAL_PERIOD_EXISTS"]);
    setLanguage("en");
    expect(planView({ plan: exists, preparedPeriods: ["12.2026-06.2027"] })).toContain(en["renewal.block.prepared"]);
  });
});

describe("renewal actions of a certificate", () => {
  const row = (daysLeft: number, patch: { entries?: ReturnType<typeof entry>[]; folderReady?: boolean; prepared?: boolean } = {}) => render(
    <RenewalRowActions cert={certificate(daysLeft, patch.prepared ? { preparedPeriods: [{ period: "12.2026-06.2027", keyPath: "/k", csrPath: "/c" }] } : {})}
      connection={server} name="example.test" entries={patch.entries ?? []} folderReady={patch.folderReady ?? true} onAction={noop} />);

  it("shows the prominent prepare button only in the warn period or when expired", () => {
    expect(row(90)).not.toContain("renewal-prominent");
    expect(row(31)).not.toContain("renewal-prominent");
    for (const days of [30, 5, 0, -3]) {
      const html = row(days);
      expect(count(html, "renewal-prominent")).toBe(1);
      expect(html).toMatch(/<button type="button" class="renewal-prominent"/);
      expect(html).not.toContain("renewal-menu");
    }
  });

  it("keeps the prepare entry reachable through the overflow menu otherwise", () => {
    const html = row(90);
    expect(html).toContain('<details class="renewal-menu"><summary aria-label="Weitere Aktionen: example.test">Weitere Aktionen</summary>');
    expect(button(html, de["renewal.prepare"])?.disabled).toBe(false);
  });

  it("replaces the prominent button by the status with import and discard once prepared", () => {
    const html = row(5, { entries: [entry()] });
    expect(html).toContain("Erneuerung vorbereitet (12.2026-06.2027)");
    expect(html).not.toContain("renewal-prominent");
    expect(button(html, de["renewal.import.open"])?.disabled).toBe(false);
    expect(button(html, de["renewal.discard.open"])?.disabled).toBe(false);
    expect(html).toContain("renewal-menu");
    expect(button(html, de["renewal.prepare"])).toBeDefined();
  });

  it("recognises a period found on the server and explains a missing local folder", () => {
    const html = row(90, { prepared: true });
    expect(html).toContain("Erneuerung vorbereitet (12.2026-06.2027)");
    expect(button(html, de["renewal.import.open"])?.disabled).toBe(true);
    expect(button(html, de["renewal.discard.open"])?.disabled).toBe(false);
    expect(html).toContain(de["renewal.status.noLocal"]);
  });

  it("disables the prepare button with a reason while no certificate folder is set", () => {
    const html = row(5, { folderReady: false });
    expect(button(html, de["renewal.prepare"])?.disabled).toBe(true);
    expect(html).toContain(de["renewal.noFolder"]);
  });

  it("names the certificate in each button for screen readers", () => {
    expect(row(5)).toContain('aria-label="Erneuerung vorbereiten: example.test"');
  });

  it("does not show a renewal of another connection with the same display name", () => {
    const other = entry({ renewal: renewalRecord({ serverId: "apache-2" }) });
    const html = row(5, { entries: [other] });
    expect(html).not.toContain("Erneuerung vorbereitet");
    expect(html).toContain("renewal-prominent");
  });
});

describe("server section", () => {
  const section = (hosts: ReturnType<typeof vhost>[], warnings: string[] = [], renewal = true) => render(
    <ServerSectionView connection={server} state={{ kind: "data", scan: scan(hosts, warnings) }} query="" onlyProblems={false} onRefresh={noop} onEdit={noop}
      renewal={renewal ? { folderReady: true, entries: [], onAction: noop } : undefined} />);

  it("offers the renewal per certificate and prominently only for the expiring one", () => {
    const html = section([vhost(certificate(90), { serverName: "fine.example.test" }), vhost(certificate(10), { serverName: "soon.example.test" })]);
    expect(count(html, "renewal-prominent")).toBe(1);
    expect(count(html, `>${de["renewal.prepare"]}</button>`)).toBe(2);
    expect(section([vhost(certificate(10))], [], false)).not.toContain("renewal-actions");
  });

  it("hides the per-vhost unreadable notice while the global key folder warning is shown", () => {
    const unreadable = vhost(certificate(90), { warnings: ["SERVER_CERTS_PREPARED_UNREADABLE"] });
    const text = de["error.SERVER_CERTS_PREPARED_UNREADABLE"];
    expect(count(section([unreadable]), text)).toBe(1);
    const withGlobal = section([unreadable, unreadable], ["SERVER_CERTS_KEY_FOLDER_UNREADABLE"]);
    expect(withGlobal).not.toContain(text);
    expect(count(withGlobal, de["error.SERVER_CERTS_KEY_FOLDER_UNREADABLE"])).toBe(1);
    expect(count(section([unreadable, unreadable]), text)).toBe(2);
  });
});

describe("overview entries with a renewal record", () => {
  const card = (patch: { onImport?: () => void; onDiscard?: () => void }) => render(
    <EntryCard entry={entry()} now={1_800_000_000} onView={noop} onReveal={noop} onExport={noop} {...patch} />);

  it("offers import and discard only when the handlers are given", () => {
    const html = card({ onImport: noop, onDiscard: noop });
    expect(button(html, de["renewal.import.open"])?.disabled).toBe(false);
    expect(button(html, de["renewal.discard.open"])?.disabled).toBe(false);
    const plain = card({});
    expect(button(plain, de["renewal.import.open"])).toBeUndefined();
    expect(button(plain, de["renewal.discard.open"])).toBeUndefined();
  });
});

describe("install action of a certificate", () => {
  const row = (patch: { entries?: ReturnType<typeof entry>[]; installAvailable?: boolean; days?: number } = {}) => render(
    <RenewalRowActions cert={certificate(patch.days ?? 5)} connection={server} name="example.test" entries={patch.entries ?? [importedEntry()]}
      folderReady installAvailable={patch.installAvailable ?? true} onAction={noop} />);
  const installButton = (html: string) => button(html, de["renewal.install.open"]);

  it("is offered for an imported server renewal, as accent outline, and replaces the prominent prepare button", () => {
    const html = row();
    expect(installButton(html)?.disabled).toBe(false);
    expect(html).toContain('aria-label="Auf Server installieren: example.test"');
    expect(html).toContain("Zertifikat importiert, bereit zur Installation (12.2026-06.2027)");
    expect(count(html, "renewal-prominent")).toBe(1);
    expect(html).toMatch(/<button type="button" class="renewal-prominent"[^>]*>Auf Server installieren<\/button>/);
    expect(count(html, "cert-primary")).toBe(0);
    expect(button(html, de["renewal.prepare"])).toBeDefined();
  });

  it("is not offered while the certificate is not imported, for local or foreign renewals, or when the host cannot read the certificate", () => {
    expect(installButton(row({ entries: [entry()] }))).toBeUndefined();
    expect(row({ entries: [entry()] })).toContain("Erneuerung vorbereitet");
    expect(installButton(row({ entries: [importedEntry({ renewal: renewalRecord({ mode: "local", keyOnServer: false, keyPath: "/k", csrPath: "/c" }) })] }))).toBeUndefined();
    expect(installButton(row({ entries: [importedEntry({ renewal: renewalRecord({ serverId: "apache-2", keyPath: "/k", csrPath: "/c" }) })] }))).toBeUndefined();
    expect(installButton(row({ entries: [] }))).toBeUndefined();
    expect(installButton(row({ installAvailable: false }))).toBeUndefined();
    expect(row({ installAvailable: false })).not.toContain("renewal-prominent");
  });

  it("keeps importing possible after an import and shows one status line, not a prepared and a missing-folder state at once", () => {
    const html = row();
    expect(button(html, de["renewal.import.open"])?.disabled).toBe(false);
    // A record with an imported certificate is never discarded (its server key may be in use).
    expect(button(html, de["renewal.discard.open"])?.disabled).toBe(true);
    expect(html).not.toContain("Erneuerung vorbereitet");
    expect(html).not.toContain(de["renewal.status.noLocal"]);
    expect(count(html, "renewal-status")).toBe(1);
  });

  it("matches the server period to the imported folder of the later server preparation (live test scenario)", () => {
    const prepared = certificate(5, { preparedPeriods: [{ period: "12.2026-06.2027", keyPath: "/k", csrPath: "/c" }] });
    const second = importedEntry({ folderName: "lambda.werkterm.test-2026-12-06-2", path: "/certs/lambda.werkterm.test-2026-12-06-2" });
    const html = render(<RenewalRowActions cert={prepared} connection={server} name="lambda" entries={[second]} folderReady installAvailable onAction={noop} />);
    expect(html).toContain("Zertifikat importiert, bereit zur Installation (12.2026-06.2027)");
    expect(html).not.toContain("Erneuerung vorbereitet");
    expect(html).not.toContain(de["renewal.status.noLocal"]);
    expect(button(html, de["renewal.import.open"])?.disabled).toBe(false);
    expect(installButton(html)?.disabled).toBe(false);
    expect(count(html, "renewal-prominent")).toBe(1);
  });

  it("offers no import, discard or install for a record marked installed", () => {
    const installed = importedEntry({ renewal: renewalRecord({
      keyPath: "/k", csrPath: "/c", installed: { at: 1_800_000_000, serverId: server.id, certificatePath, backupDir: "/var/backups/werkterm/20261206-101500" },
    }) });
    const html = row({ entries: [installed] });
    expect(installButton(html)).toBeUndefined();
    expect(button(html, de["renewal.import.open"])).toBeUndefined();
    expect(button(html, de["renewal.discard.open"])).toBeUndefined();
    expect(html).toContain("renewal-prominent");
  });

  it("shows when and where a record was installed on its card, and no import button", () => {
    const installed = importedEntry({ renewal: renewalRecord({
      keyPath: "/k", csrPath: "/c", installed: { at: 1_800_000_000, serverId: server.id, certificatePath, backupDir: "/var/backups/werkterm/20261206-101500" },
    }) });
    const html = render(<EntryCard entry={installed} now={1_800_000_000} onView={noop} onReveal={noop} onExport={noop} />);
    expect(html).toContain(`Installiert am ${new Date(1_800_000_000 * 1000).toLocaleDateString("de-DE")} auf ${server.name}`);
    expect(html).not.toContain(`>${de["cert.state.pending"]}</span>`);
    expect(html).not.toContain(`>${de["renewal.import.open"]}</button>`);
    setLanguage("en");
    expect(render(<EntryCard entry={installed} now={1_800_000_000} onView={noop} onReveal={noop} onExport={noop} />)).toContain(" on apache.example.test");
  });
});

describe("install preview", () => {
  const view = (patch: Parameters<typeof installPlan>[0] = {}, sudo = true) => render(<InstallPlanView plan={installPlan(patch)} sudo={sudo} blockId="block" />);

  it("lists new files with mode and owner, new folders, the config diff, links and the backup folder", () => {
    const html = view();
    for (const value of [
      "/etc/apache2/ssl.crt/example.test/12.2026-06.2027/example.test.crt", "/etc/apache2/ssl.crt/example.test/12.2026-06.2027/chain.pem",
      "Modus 0644, Besitzer 0:0", de["renewal.install.folders"], "Modus 0755, Besitzer 0:0",
      "/etc/apache2/sites-enabled/secure.conf", "Zeile 12 (example.test:443)",
      "SSLCertificateFile /old/example.test.crt", "SSLCertificateFile /etc/apache2/ssl.crt/example.test/12.2026-06.2027/example.test.crt",
      "/etc/apache2/current.crt", "zeigt bisher auf ssl.crt/old.crt, künftig auf ssl.crt/new.crt", "/var/backups/werkterm/20261206-101500",
    ]) expect(html).toContain(value);
  });

  it("marks a removed config line without a replacement and names old and new lines for screen readers", () => {
    const html = view();
    expect(html).toContain("SSLCertificateChainFile /old/chain.pem");
    expect(count(html, de["renewal.install.diff.removed"])).toBe(1);
    expect(count(html, "renewal-diff-new")).toBe(1);
    expect(count(html, "renewal-diff-old")).toBe(2);
    expect(html).toContain(`<span class="renewal-sr-only">${de["renewal.install.diff.old"]}</span>`);
    expect(html).toContain(`<span class="renewal-sr-only">${de["renewal.install.diff.new"]}</span>`);
  });

  it("shows no chain file when the chain is bundled and no link section without link changes", () => {
    const html = view({ chain: null, symlinkChanges: [], createFolders: [] });
    expect(html).not.toContain(`<strong>${de["renewal.install.file.chain"]}</strong>`);
    expect(view()).toContain(`<strong>${de["renewal.install.file.chain"]}</strong>`);
    expect(html).not.toContain(de["renewal.install.links"]);
    expect(html).not.toContain(de["renewal.install.folders"]);
  });

  it("passes all checks without blockers or warnings", () => {
    const html = view();
    for (const value of [de["renewal.install.check.key.ok"], de["renewal.install.check.names.ok"], de["renewal.install.check.valid"]]) expect(html).toContain(value);
    expect(count(html, "cert-badge-ok")).toBe(3);
    expect(html).not.toContain("cert-notice-bad");
    expect(html).not.toContain("cert-notice-warn");
  });

  it("blocks on a key mismatch and missing names with the reason in a red notice the button points to", () => {
    const html = view({ checks: { keyMatchesCertificate: false, namesMissing: ["www.example.test"], notYetValid: false, expired: false } });
    expect(html).toMatch(/<div id="block" class="cert-notice cert-notice-bad">/);
    expect(html).toContain(de["renewal.install.block.key"]);
    expect(html).toContain("Im neuen Zertifikat fehlen Namen des bisherigen: www.example.test.");
    expect(html).toContain("Im neuen Zertifikat fehlen Namen: www.example.test");
    expect(count(html, "cert-badge-bad")).toBe(2);
    expect(count(html, "cert-notice-warn")).toBe(0);
  });

  it("asks for sudo as the only blocker without it", () => {
    const html = view({}, false);
    expect(html).toContain(de["renewal.install.block.sudo"]);
    expect(html).not.toContain(de["renewal.install.block.key"]);
    expect(count(html, "cert-badge-bad")).toBe(0);
    expect(view({}, true)).not.toContain('id="block"');
  });

  it("reports validity problems as hints, not as blockers", () => {
    const html = view({ checks: { keyMatchesCertificate: true, namesMissing: [], notYetValid: true, expired: true }, warnings: ["SERVER_CERTS_INSTALL_NOT_YET_VALID", "SERVER_CERTS_INSTALL_EXPIRED"] });
    expect(html).toContain(de["renewal.install.check.notYetValid"]);
    expect(html).toContain(de["renewal.install.check.expired"]);
    expect(count(html, "cert-badge-warn")).toBe(2);
    expect(html).not.toContain('id="block"');
    expect(html).not.toContain("cert-notice-warn");
  });

  it("explains the three plan warnings in both languages and shows unknown codes as they are", () => {
    const codes = ["CLIENT_CA_KEPT", "OLD_PERIOD_STILL_REFERENCED", "LINK_SHARED_OUTSIDE_APACHE"];
    const html = view({ warnings: [...codes, "SOMETHING_NEW"] });
    expect(html).toContain('class="cert-notice cert-notice-warn"');
    for (const code of codes) expect(html).toContain(de[`renewal.install.warning.${code}` as keyof typeof de]);
    expect(html).toContain("SOMETHING_NEW");
    setLanguage("en");
    const english = view({ warnings: codes });
    for (const code of codes) expect(english).toContain(en[`renewal.install.warning.${code}` as keyof typeof en]);
    expect(english).toContain(en["renewal.install.files"]);
  });
});

describe("install dialog", () => {
  it("opens in the loading state with a disabled install button, the bundle option and a single primary button", () => {
    const html = render(<RenewalInstallDialog server={{ ...server, sudo: true }} cert={certificate(5)} name="example.test"
      source={{ entry: importedEntry(), period: { from: [2026, 12], to: [2027, 6] }, keyPath: "/k", csrPath: "/c" }}
      loadMaterial={async () => ({ certificatePem: "LEAF", chainPem: null })} promptChannel={() => ({}) as never} onCopy={async () => true}
      onChanged={noop} onClose={noop} />);
    expect(html).toContain("Auf Server installieren: example.test");
    expect(html).toContain(de["renewal.install.loading"]);
    expect(html).toMatch(/<p[^>]*tabindex="-1"[^>]*role="status"/);
    expect(html).toContain(`>${de["renewal.install.bundle"]}</label>`);
    expect(button(html, de["renewal.install.run"])?.disabled).toBe(true);
    expect(count(html, "cert-primary")).toBe(1);
    expect(button(html, de["common.cancel"])?.attributes).toContain("data-autofocus");
  });
});

describe("install failures", () => {
  const view = (failure: ReturnType<typeof classifyInstallError>, busy = false) => render(<InstallFailureView failure={failure} busy={busy} onReloadPlan={noop} />);
  const wire = (code: string, args: Record<string, string>, detail?: string) => `${code}: ${JSON.stringify({ args, detail })}`;

  it("offers a new preview for a changed server and nothing else", () => {
    const html = view(classifyInstallError("SERVER_CERTS_INSTALL_CHANGED"));
    expect(html).toContain('role="alert"');
    expect(html).toContain(de["error.SERVER_CERTS_INSTALL_CHANGED"]);
    expect(button(html, de["renewal.install.reloadPlan"])?.disabled).toBe(false);
    expect(html).not.toContain("<pre");
    expect(button(view(classifyInstallError("SERVER_CERTS_INSTALL_CHANGED"), true), de["renewal.install.reloadPlan"])?.disabled).toBe(true);
  });

  it.each(["SERVER_CERTS_INSTALL_CONFIGTEST_FAILED", "SERVER_CERTS_INSTALL_KEY_MISMATCH"])("shows the output of %s scrollable and escaped, and says it was rolled back", code => {
    const html = view(classifyInstallError(wire(code, {}, "AH00526: <script>alert(1)</script>")));
    expect(html).toContain(de[`error.${code}` as keyof typeof de]);
    expect(html).toContain(de["renewal.install.failure.rolledBack"]);
    expect(html).toMatch(/<pre class="cert-mono renewal-output" tabindex="0"[^>]*>AH00526: &lt;script&gt;alert\(1\)&lt;\/script&gt;<\/pre>/);
    expect(html).not.toContain("<script>");
    expect(button(html, de["renewal.install.reloadPlan"])?.disabled).toBe(false);
  });

  it("shows an incomplete rollback in the error colour with the remaining paths and the backup folder", () => {
    const html = view(classifyInstallError(wire("SERVER_CERTS_INSTALL_ROLLBACK_INCOMPLETE",
      { cause: "SERVER_CERTS_INSTALL_WRITE_FAILED", paths: "/etc/apache2/sites-enabled/secure.conf, /etc/apache2/current.crt", backupDir: "/var/backups/werkterm/20261206-101500" }, "Undo failed")));
    expect(html).toMatch(/<div class="cert-notice cert-notice-bad" role="alert">/);
    expect(html).toContain(de["error.SERVER_CERTS_INSTALL_ROLLBACK_INCOMPLETE"]);
    expect(html).toContain("/etc/apache2/sites-enabled/secure.conf");
    expect(html).toContain("/etc/apache2/current.crt");
    expect(html).toContain(de["renewal.install.failure.backup"]);
    expect(html).toContain("/var/backups/werkterm/20261206-101500");
    expect(html).toContain(">Undo failed</pre>");
    expect(html).toContain(de["renewal.install.failure.recheck"]);
    expect(button(html, de["renewal.install.reloadPlan"])?.disabled).toBe(false);
    expect(html).not.toContain(de["renewal.install.failure.rolledBack"]);
    expect(html).not.toContain("cert-notice-good");
  });

  it("makes every install and reload error code understandable in both languages", () => {
    const codes = [
      ...["CHANGED", "CONFIG_UNREADABLE", "UNRESOLVED", "INVALID_CERTIFICATE", "INVALID_CSR", "KEY_MISMATCH", "NAMES_MISSING", "NOT_YET_VALID", "EXPIRED", "TIMEOUT",
        "DUMP_UNAVAILABLE", "NO_VHOST", "CHAIN_REQUIRED", "SUDO_REQUIRED", "ROLLBACK_INCOMPLETE", "WRITE_FAILED", "CONFIGTEST_FAILED"].map(name => `SERVER_CERTS_INSTALL_${name}`),
      ...["SUDO_REQUIRED", "NO_INSTALL", "FAILED", "CONFIGTEST_FAILED", "BUSY", "NOT_RUNNING"].map(name => `SERVER_CERTS_RELOAD_${name}`),
    ];
    for (const catalog of [de, en] as Record<string, string>[]) for (const code of codes) expect(catalog, code).toHaveProperty([`error.${code}`]);
  });
});

describe("install result", () => {
  const result = (reloaded: boolean, patch: Parameters<typeof installResult>[0] = {}, copied = false) =>
    render(<InstallResultView result={installResult(patch)} reloaded={reloaded} copied={copied} onCopy={noop} headingId="h" />);

  it("shows the checks, the changed files and links, the backup folder, and that Apache still runs the old configuration", () => {
    const html = result(false);
    for (const value of [
      de["renewal.install.result.heading"], de["renewal.install.result.notLoaded"], de["renewal.install.result.configtest"], de["renewal.install.result.keyCheck"],
      "/etc/apache2/sites-enabled/secure.conf", "/etc/apache2/current.crt", "/var/backups/werkterm/20261206-101500",
    ]) expect(html).toContain(value);
    expect(count(html, "cert-badge-ok")).toBe(2);
    expect(html).toMatch(/class="cert-notice cert-notice-warn">Apache nutzt noch die alte Konfiguration/);
    expect(result(true)).not.toContain(de["renewal.install.result.notLoaded"]);
  });

  it("offers the revert commands for copying with the revert.sh and FORCE=1 hint", () => {
    const html = result(false);
    expect(html).toContain("&#x27;/var/backups/werkterm/20261206-101500/revert.sh&#x27;");
    expect(html).toContain("# Check installed config checksums.");
    expect(html).toContain("FORCE=1");
    expect(html).toContain("revert.sh");
    expect(button(html, de["renewal.install.revert.copy"])?.disabled).toBe(false);
    expect(button(result(false, {}, true), de["cert.req.copied"])).toBeDefined();
    expect(count(html, "cert-primary")).toBe(0);
  });

  it("warns about a marker file that could not be removed and omits the empty parts", () => {
    const html = result(false, { configtest: { syntaxOk: true, output: "", warning: "Could not remove the .installing marker" }, chainPath: null, changedLinks: [] });
    expect(html).toContain(de["renewal.install.result.markerWarning"]);
    expect(html).toContain(">Could not remove the .installing marker</pre>");
    expect(html).not.toContain(de["renewal.install.result.links"]);
    expect(html).not.toContain(`<dt>${de["renewal.install.file.chain"]}</dt>`);
    expect(result(false)).not.toContain(de["renewal.install.result.markerWarning"]);
  });
});

describe("reload and served certificate", () => {
  it("reports an active Apache in green and an inactive one in red, with the method", () => {
    const ok = render(<ReloadResultView reload={reloadResult()} headingId="h" />);
    expect(ok).toContain("cert-notice-good");
    expect(ok).toContain(de["renewal.install.reload.done"]);
    expect(ok).toContain("systemctl reload");
    const inactive = render(<ReloadResultView reload={reloadResult({ method: "graceful", active: false })} headingId="h" />);
    expect(inactive).toContain("cert-notice-bad");
    expect(inactive).toContain(de["renewal.install.reload.inactive"]);
    expect(inactive).toContain("graceful (Signal USR1)");
  });

  it.each([
    ["SERVER_CERTS_RELOAD_NOT_RUNNING"], ["SERVER_CERTS_RELOAD_BUSY"], ["SERVER_CERTS_RELOAD_FAILED"],
  ] as const)("explains the reload error %s and keeps the server output apart", code => {
    const html = render(<ReloadErrorView failure={classifyReloadError(`${code}: ${JSON.stringify({ args: {}, detail: "systemctl status output" })}`)} />);
    expect(html).toMatch(/<p class="cert-notice cert-notice-bad" role="alert">/);
    expect(html).toContain(de[`error.${code}`]);
    expect(html).toContain(">systemctl status output</pre>");
  });

  const list = (entries: Parameters<typeof ServedCheckList>[0]["entries"] = {}) => render(
    <ServedCheckList targets={installPlan().checkTargets} entries={entries} disabled={false} onVerify={noop} onVerifyAll={noop} headingId="h" />);

  it("lists each name with its own check button, shows no result before a click, and never starts a check on its own", () => {
    const html = list();
    expect(count(html, `>${de["renewal.install.verify.run"]}</button>`)).toBe(2);
    expect(html).toContain("example.test:443");
    expect(html).toContain("www.example.test:443");
    expect(html).toContain('aria-label="Prüfen: example.test:443"');
    expect(button(html, de["renewal.install.verify.runAll"])?.disabled).toBe(false);
    expect(html).not.toContain("cert-badge");
    expect(html).toContain('aria-live="polite"');
  });

  it("shows new, old and failed results with the short fingerprint", () => {
    const html = list({
      "example.test:443": { status: "done", state: "new", result: verifyResult() },
      "www.example.test:443": { status: "done", state: "old", result: verifyResult({ served: false, servedSha256: "ab".repeat(32) }) },
    });
    expect(html).toContain(`<span class="cert-badge cert-badge-ok">${de["renewal.install.verify.state.new"]}</span>`);
    expect(html).toContain(`<span class="cert-badge cert-badge-warn">${de["renewal.install.verify.state.old"]}</span>`);
    expect(html).toContain("Fingerabdruck 11:11:11:11:11:11:11:11…");
    expect(html).toContain("Fingerabdruck AB:AB:AB:AB:AB:AB:AB:AB…");
    const failed = list({
      "example.test:443": { status: "done", state: "error", result: verifyResult({ served: false, servedSha256: null, handshakeError: "connection refused" }) },
      "www.example.test:443": { status: "error", message: "Gespeicherte SSH-Sitzung auswählen." },
    });
    expect(count(failed, "cert-badge-bad")).toBe(2);
    expect(failed).toContain("connection refused");
    expect(failed).toContain("Gespeicherte SSH-Sitzung auswählen.");
  });

  it("disables a name while its check runs and offers no combined check for a single name", () => {
    const html = list({ "example.test:443": { status: "busy" } });
    expect(html).toContain(de["renewal.install.verify.busy"]);
    expect(button(html, de["renewal.install.verify.runAll"])?.disabled).toBe(true);
    const single = render(<ServedCheckList targets={[{ serverName: "example.test", port: 443 }]} entries={{}} disabled={false} onVerify={noop} onVerifyAll={noop} headingId="h" />);
    expect(button(single, de["renewal.install.verify.runAll"])).toBeUndefined();
    const none = render(<ServedCheckList targets={[]} entries={{}} disabled={false} onVerify={noop} onVerifyAll={noop} headingId="h" />);
    expect(none).toContain(de["renewal.install.verify.none"]);
  });
});
