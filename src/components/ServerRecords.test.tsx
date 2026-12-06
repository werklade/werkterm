import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import { setLanguage, tp } from "../i18n";
import { OverviewResults } from "./CertificateOverview";
import { summarize, type StoreEntry } from "../lib/certs";
import { recordsWithoutRow, splitServerRecords } from "../lib/renewal";
import type { ScannedVhost, ServerConnection, ServerScan } from "../lib/servers";
import { ServerSection, ServerSectionView } from "./ServerSection";

const noop = () => undefined;
const now = 1_800_000_000;
const day = 86400;
const connection: ServerConnection = { id: "apache-1", name: "apache.example.test", sessionId: "ssh-1", sudo: true, schemeFolder: "/etc/apache2/cer" };

const record = (name: string, patch: Partial<NonNullable<StoreEntry["renewal"]>> | null = {}, entryPatch: Partial<StoreEntry> = {}): StoreEntry => ({
  folderName: name, path: `/store/${name}`, domain: `${name}.example.test`, created: "2026-12-03", project: null,
  csr: { file: `${name}.csr`, names: [`${name}.example.test`], keyDescription: "RSA 3072" },
  key: { file: `${name}.key`, encrypted: false }, certificate: null, errors: [],
  ...(patch ? { renewal: {
    mode: "server", serverId: connection.id, serverName: connection.name, certificatePath: `/certs/${name}.pem`,
    period: null, keyOnServer: true, keyPath: null, csrPath: null, ...patch,
  } } : {}),
  ...entryPatch,
});
const installed = { at: now, serverId: connection.id, certificatePath: "/certs/x.pem", backupDir: "/backup" };

const host = (name: string): ScannedVhost => ({
  address: "*", port: 443, serverName: `${name}.example.test`, aliases: [], file: "/etc/apache2/sites-enabled/secure.conf", line: 12, isDefault: false,
  tls: {
    serverName: null, aliases: [], sslEngine: "on", certificateFiles: [`/certs/${name}.pem`], certificateKeyFiles: ["/certs/key.pem"],
    certificateChainFiles: [], caCertificateFiles: [], macroUses: [], conditional: false, unresolved: false,
  },
  certificates: [{ path: `/certs/${name}.pem`, subjectCn: `${name}.example.test`, subjectOrg: null, publicKey: { kind: "ec", curve: "P-256" },
    sans: [`DNS:${name}.example.test`], issuer: "ca.example.test", notBefore: now - 90 * day, notAfter: now + 5 * day,
    fingerprintSha256: "ab".repeat(32), daysLeft: 5, preparedPeriods: [] }],
  certificateError: null, chain: { status: "present", count: 2 }, key: { status: "match" }, keys: [{ status: "match" }],
  sanCoversName: true, expiryState: "warn", warnings: [],
});
const scan: ServerScan = {
  serverId: connection.id, scannedAt: now, status: "ok", apacheFound: true, serverRoot: "/etc/apache2", sudoStatus: "notNeeded",
  vhosts: [host("shown")], folders: [], domains: [], warnings: [], skipped: 0,
};

afterEach(() => setLanguage("de"));

describe("splitServerRecords", () => {
  it("moves server-mode records of a known server to that server", () => {
    const mine = record("mine");
    const { local, byServer } = splitServerRecords([mine], [connection.id]);
    expect(local).toEqual([]);
    expect(byServer.get(connection.id)).toEqual([mine]);
  });
  it("keeps records of a deleted server connection local", () => {
    const orphan = record("orphan");
    const { local, byServer } = splitServerRecords([orphan], ["other"]);
    expect(local).toEqual([orphan]);
    expect(byServer.size).toBe(0);
  });
  it("keeps local-mode renewals and entries without a renewal local", () => {
    const localMode = record("local", { mode: "local" });
    const plain = record("plain", null);
    const { local, byServer } = splitServerRecords([localMode, plain], [connection.id]);
    expect(local).toEqual([localMode, plain]);
    expect(byServer.size).toBe(0);
  });
  it("leaves server records out of the local summary", () => {
    // Open requests without a certificate count as "pending".
    const entries = [record("a", null), record("b", {})];
    expect(summarize(entries, now).pending).toBe(2);
    expect(summarize(splitServerRecords(entries, [connection.id]).local, now).pending).toBe(1);
  });
});

describe("recordsWithoutRow", () => {
  const certs = scan.vhosts.flatMap(vhost => vhost.certificates);
  it("leaves out the record a row shows", () => {
    const shown = record("shown");
    expect(recordsWithoutRow(certs, connection, [shown])).toEqual([]);
  });
  it("returns installed, unmatched and further records", () => {
    const shown = record("shown");
    const second = record("second", { certificatePath: "/certs/shown.pem" });
    const done = record("done", { certificatePath: "/certs/shown.pem", installed });
    const unmatched = record("unmatched");
    const result = recordsWithoutRow(certs, connection, [shown, second, done, unmatched]);
    expect(result.map(entry => entry.folderName)).toEqual(["second", "done", "unmatched"]);
  });
  it("returns all records of this server without rows, none of other servers or local mode", () => {
    const other = record("other", { serverId: "apache-2" });
    const localMode = record("local", { mode: "local" });
    const result = recordsWithoutRow([], connection, [record("a"), record("b", { installed }), other, localMode]);
    expect(result.map(entry => entry.folderName)).toEqual(["a", "b"]);
  });
});

describe("more renewals group", () => {
  const view = (state: Parameters<typeof ServerSectionView>[0]["state"], entries: StoreEntry[], query = "", onlyProblems = false) => renderToStaticMarkup(
    <ServerSectionView connection={connection} state={state} query={query} onlyProblems={onlyProblems} onRefresh={noop} onEdit={noop}
      renewal={{ folderReady: true, entries, onAction: noop, renderRecord: entry => <span data-card={entry.folderName} /> }} />,
  );
  const cardsIn = (html: string) => [...html.matchAll(/data-card="([^"]+)"/g)].map(match => match[1]);
  /** Cards inside the "Weitere Erneuerungen" group (it is the last block of the section). */
  const groupCards = (html: string) => {
    const index = html.indexOf("Weitere Erneuerungen");
    return index < 0 ? [] : cardsIn(html.slice(index));
  };
  const scanWith = (...vhosts: ScannedVhost[]): ServerScan => ({ ...scan, vhosts });

  it("lists installed and unmatched records, not the one a row shows", () => {
    const html = view({ kind: "data", scan }, [record("shown"), record("done", { installed }), record("unmatched")]);
    expect(groupCards(html)).toEqual(["done", "unmatched"]);
    expect(html).toContain("Weitere Erneuerungen (2)");
  });
  it("offers the full card of the record in its row", () => {
    const html = view({ kind: "data", scan }, [record("shown")]);
    expect(cardsIn(html)).toEqual(["shown"]);
    expect(html).toContain("Ordner anzeigen");
    setLanguage("en");
    expect(view({ kind: "data", scan }, [record("shown")])).toContain("Show folder");
  });
  it("lists every record while the scan is not loaded", () => {
    const entries = [record("shown"), record("done", { installed })];
    for (const state of [{ kind: "idle" }, { kind: "loading" }, { kind: "error", error: "failed" }] as const) {
      expect(groupCards(view(state, entries))).toEqual(["shown", "done"]);
    }
  });
  it("keeps a non-matching record of a hidden vhost row out of the group", () => {
    const html = view({ kind: "data", scan: scanWith(host("shown"), host("other")) }, [record("shown"), record("other")], "shown");
    expect(cardsIn(html)).toEqual(["shown"]);
    expect(html).not.toContain("Weitere Erneuerungen");
  });
  it("lists a record that matches the search although its vhost row does not", () => {
    const html = view({ kind: "data", scan: scanWith(host("shown"), host("other")) },
      [record("shown"), record("other", {}, { project: "alpha" })], "alpha");
    expect(cardsIn(html)).toEqual(["other"]);
    expect(groupCards(html)).toEqual(["other"]);
  });
  it("shows the card of a record once when several vhosts use its certificate", () => {
    const html = view({ kind: "data", scan: scanWith(host("shown"), host("shown")) }, [record("shown")]);
    expect(cardsIn(html)).toEqual(["shown"]);
  });
  it("renders the row card without import and discard actions, the group card with them", () => {
    const html = renderToStaticMarkup(<ServerSectionView connection={connection} state={{ kind: "data", scan }} query="" onlyProblems={false}
      onRefresh={noop} onEdit={noop} renewal={{ folderReady: true, entries: [record("shown"), record("done", { installed })], onAction: noop,
        renderRecord: (entry, options) => <span data-card={entry.folderName} data-row-actions={String(options?.rowActions ?? true)} /> }} />);
    expect(html).toContain('data-card="shown" data-row-actions="false"');
    expect(html).toContain('data-card="done" data-row-actions="true"');
  });
  it("applies the search to the group itself", () => {
    const entries = [record("done", { installed }), record("unmatched")];
    expect(groupCards(view({ kind: "data", scan }, entries, "done"))).toEqual(["done"]);
    expect(groupCards(view({ kind: "idle" }, entries, "nothing"))).toEqual([]);
  });
  it("applies the problem filter to the group", () => {
    // Records without a certificate are "pending" and no problem.
    expect(view({ kind: "idle" }, [record("done", { installed })], "", true)).not.toContain("Weitere Erneuerungen");
  });
  it("lists the record of a vhost whose certificate could not be read", () => {
    const broken = { ...host("broken"), certificates: [], certificateError: "SERVER_CERTS_READ_FAILED" };
    const html = view({ kind: "data", scan: scanWith(broken) }, [record("broken")]);
    expect(groupCards(html)).toEqual(["broken"]);
  });
  it("gives each certificate of a vhost its own row record", () => {
    const first = host("first"), second = host("second");
    const two = { ...first, certificates: [...first.certificates, ...second.certificates] };
    const html = view({ kind: "data", scan: scanWith(two) }, [record("first"), record("second")]);
    expect(cardsIn(html)).toEqual(["first", "second"]);
    expect(html).not.toContain("Weitere Erneuerungen");
  });
  it("matches by names without a recorded certificate path: one record in the row, the other in the group", () => {
    const byName = (name: string) => record(name, { certificatePath: "" }, {
      domain: "shown.example.test", csr: { file: `${name}.csr`, names: ["shown.example.test"], keyDescription: "RSA 3072" },
    });
    const html = view({ kind: "data", scan }, [byName("r1"), byName("r2")]);
    expect(groupCards(html)).toEqual(["r2"]);
    expect(cardsIn(html)).toEqual(["r1", "r2"]);
  });
  it("lists all records while the section has not loaded a scan yet", () => {
    const html = renderToStaticMarkup(<ServerSection connection={connection} scanKey="new" active={false} paused={false}
      promptChannel={noop as never} query="" onlyProblems={false} onSnapshot={noop} onEdit={noop}
      store={{ folder: "/store", entries: [record("shown"), record("done", { installed })], profiles: [], onCopy: async () => true, onLocalChange: noop,
        renderEntry: entry => <span data-card={entry.folderName} /> }} />);
    expect(groupCards(html)).toEqual(["shown", "done"]);
  });
  it("is hidden when every record has a row or there are none", () => {
    expect(view({ kind: "data", scan }, [record("shown")])).not.toContain("Weitere Erneuerungen");
    expect(view({ kind: "data", scan }, [])).not.toContain("Weitere Erneuerungen");
  });
  it("shows the project note instead of the empty text for a project with only server records", () => {
    const group = { key: "project:p", label: "p", entries: [] };
    const html = renderToStaticMarkup(<OverviewResults groups={[group]} grouped total={0} collapsed={new Set()} onToggle={noop} onReset={noop}
      renderEntry={() => null} groupNote={() => <p>{tp("cert.overview.serverRecords", 2)}</p>} />);
    expect(html).toContain("2 Erneuerungen stehen bei ihren Servern.");
    expect(html).not.toContain("Keine Ordner in diesem Projekt.");
    expect(tp("cert.overview.serverRecords", 1)).toBe("1 Erneuerung steht bei ihrem Server.");
  });
  it("shows the list and the note for a project with local and server entries", () => {
    const group = { key: "project:p", label: "p", entries: [record("local", null)] };
    const html = renderToStaticMarkup(<OverviewResults groups={[group]} grouped total={1} collapsed={new Set()} onToggle={noop} onReset={noop}
      renderEntry={entry => <span data-card={entry.folderName} />} groupNote={() => <p>{tp("cert.overview.serverRecords", 3)}</p>} />);
    expect(html).toContain('data-card="local"');
    expect(html).toContain("3 Erneuerungen stehen bei ihren Servern.");
  });
  it("is hidden without a card renderer", () => {
    const html = renderToStaticMarkup(<ServerSectionView connection={connection} state={{ kind: "idle" }} query="" onlyProblems={false}
      onRefresh={noop} onEdit={noop} renewal={{ folderReady: true, entries: [record("done", { installed })], onAction: noop }} />);
    expect(html).not.toContain("Weitere Erneuerungen");
  });
});
