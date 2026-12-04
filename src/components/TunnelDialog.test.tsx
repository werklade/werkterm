import { afterEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { setLanguage } from "../i18n";
import { isLinuxDesktop } from "../lib/platform";
import type { SavedSession } from "../lib/sessions";
import type { Tunnel, TunnelStatus } from "../lib/tunnels";
import { TunnelDialog, TunnelEditor } from "./TunnelDialog";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("../lib/platform", () => ({ isLinuxDesktop: vi.fn(() => false) }));
afterEach(() => {
  setLanguage("de");
  vi.mocked(isLinuxDesktop).mockReset();
});

const noop = () => undefined;
const session: SavedSession = {
  id: "ssh", kind: "ssh", name: "Gateway", host: "host", port: 22,
  folder: "", user: null, auth: { type: "default" }, source: null,
};
const local: Tunnel = {
  id: "one", name: "Database", kind: "local", session_id: session.id,
  bind_address: "127.0.0.1", bind_port: 8080, target_host: "localhost", target_port: 5432,
  autostart: false, reconnect: false, allow_public: false,
};
const tunnels: Record<Tunnel["kind"], Tunnel> = {
  local,
  remote: { ...local, kind: "remote", bind_port: 0 },
  dynamic: { ...local, kind: "dynamic", target_host: "", target_port: null },
};

const copy = {
  de: {
    address: "Adresse",
    listenLocal: ["Auf diesem Rechner", "127.0.0.1 = nur dieser Rechner"],
    listenRemote: ["Auf dem SSH-Server", "Port 0 = automatisch vergeben"],
    targetLocal: ["Ziel – vom SSH-Server aus gesehen", "localhost = der SSH-Server selbst"],
    targetRemote: ["Ziel – von diesem Rechner aus gesehen", "localhost = dieser Rechner"],
    preview: {
      local: "127.0.0.1:8080 → über „Gateway“ → localhost:5432",
      remote: "Server 127.0.0.1:0 → über „Gateway“ → localhost:5432",
      dynamic: "SOCKS5-Proxy 127.0.0.1:8080 → über „Gateway“ → beliebige Ziele",
    },
  },
  en: {
    address: "Address",
    listenLocal: ["On this computer", "127.0.0.1 = this computer only"],
    listenRemote: ["On the SSH server", "Port 0 = assigned automatically"],
    targetLocal: ["Target – as seen from the SSH server", "localhost = the SSH server itself"],
    targetRemote: ["Target – as seen from this computer", "localhost = this computer"],
    preview: {
      local: "127.0.0.1:8080 → via &quot;Gateway&quot; → localhost:5432",
      remote: "Server 127.0.0.1:0 → via &quot;Gateway&quot; → localhost:5432",
      dynamic: "SOCKS5 proxy 127.0.0.1:8080 → via &quot;Gateway&quot; → any target",
    },
  },
};
const renderEditor = (editing: Tunnel) => renderToStaticMarkup(
  <TunnelEditor editing={editing} sessions={[session]} busy={false} patch={noop} onSave={noop} onCancel={noop} />,
);

describe.each(["de", "en"] as const)("tunnel editor in %s", language => {
  it.each(["local", "remote", "dynamic"] as const)("shows the %s endpoints and route", kind => {
    setLanguage(language);
    const html = renderEditor(tunnels[kind]);
    const labels = copy[language];
    const [listen, target] = html.match(/<fieldset>.*?<\/fieldset>/g) ?? [];
    const [listenLegend, listenHint] = kind === "remote" ? labels.listenRemote : labels.listenLocal;
    expect(listen).toContain(`<legend>${listenLegend}</legend>`);
    expect(listen).toContain(listenHint);
    expect(listen).toContain(`<label>${labels.address}<input`);
    expect(listen).toContain("<label>Port<input");
    expect(listen).toContain(`min="${kind === "remote" ? 0 : 1}" max="65535"`);

    if (kind === "dynamic") {
      expect(target).toBeUndefined();
      expect(html).not.toContain("<label>Host<input");
    } else {
      const [targetLegend, targetHint] = kind === "remote" ? labels.targetRemote : labels.targetLocal;
      expect(target).toContain(`<legend>${targetLegend}</legend>`);
      expect(target).toContain(targetHint);
      expect(target).toContain("<label>Host<input");
      expect(target).toContain("<label>Port<input");
    }
    expect(html).toContain(`<p id="tunnel-preview" class="tunnel-preview">${labels.preview[kind]}</p>`);
    expect(html).toContain('aria-describedby="tunnel-preview"');
    expect(html).not.toContain("aria-live");
    expect(html).not.toContain("tunnel.");
  });
});

it("keeps the preview empty without a selected session", () => {
  expect(renderEditor({ ...local, session_id: "" })).toContain('<p id="tunnel-preview" class="tunnel-preview"></p>');
});

it("links the hints to the fields they explain", () => {
  const localHtml = renderEditor(local);
  expect(localHtml).toMatch(/<label>Adresse<input aria-describedby="tunnel-hint-listen"/);
  expect(localHtml).toMatch(/<label>Host<input aria-describedby="tunnel-hint-target"/);
  expect(renderEditor(tunnels.remote)).toMatch(/<label>Port<input aria-describedby="tunnel-hint-listen"/);
});

it("shows the list column and remote listeners in English", () => {
  setLanguage("en");
  const html = renderToStaticMarkup(
    <TunnelDialog sessions={[session]} tunnels={[{ ...tunnels.remote, bind_address: "::1" }]} statuses={[]}
      reload={async () => {}} start={async () => {}} onClose={noop} />,
  );
  expect(html).toContain("<th>Listens on</th>");
  expect(html).toContain('<td class="tunnel-ellipsis" title="Server [::1]:0">Server [::1]:0</td>');
});

it("shows bound listen ports and marks remote listeners in the list", () => {
  const remote = { ...tunnels.remote, id: "two", bind_address: "::1" };
  const status: TunnelStatus = {
    id: remote.id, state: "running", error: null, connections: 0,
    bytes_in: 0, bytes_out: 0, bound_port: 12345,
  };
  const html = renderToStaticMarkup(
    <TunnelDialog variant="page" sessions={[session]} tunnels={[local, remote]} statuses={[status]}
      reload={async () => {}} start={async () => {}} />,
  );
  expect(html).toContain("<th>Lauscht auf</th>");
  expect(html).toContain('<td class="tunnel-ellipsis" title="127.0.0.1:8080">127.0.0.1:8080</td>');
  expect(html).toContain('<td class="tunnel-ellipsis" title="Server [::1]:12345">Server [::1]:12345</td>');
});

it.each(["local", "dynamic"] as const)("warns about privileged %s ports on Linux without disabling save", kind => {
  vi.mocked(isLinuxDesktop).mockReturnValue(true);
  const html = renderEditor({ ...tunnels[kind], bind_port: 81 });
  expect(html).toMatch(/<label>Port<input aria-describedby="tunnel-hint-privileged-port"[^>]*value="81"/);
  expect(html).toContain('id="tunnel-hint-privileged-port"');
  expect(html).toContain("Ports unter 1024 sind unter Linux meist nur mit Root-Rechten nutzbar. Einen Port ab 1024 wählen.");
  expect(html).toContain('<button type="submit" aria-describedby="tunnel-preview">');
});

it.each([
  { kind: "local", port: 8181, linux: true },
  { kind: "remote", port: 81, linux: true },
  { kind: "local", port: 81, linux: false },
] as const)("omits the privileged port hint for $kind on port $port with Linux=$linux", ({ kind, port, linux }) => {
  vi.mocked(isLinuxDesktop).mockReturnValue(linux);
  expect(renderEditor({ ...tunnels[kind], bind_port: port })).not.toContain("tunnel-hint-privileged-port");
});

it("keeps the full status text in the title", () => {
  const error = "The existing listener on this interface could not be reached after multiple attempts.";
  const status: TunnelStatus = {
    id: local.id, state: "error", error, connections: 0, bytes_in: 0, bytes_out: 0, bound_port: null,
  };
  const html = renderToStaticMarkup(
    <TunnelDialog sessions={[session]} tunnels={[local]} statuses={[status]}
      reload={async () => {}} start={async () => {}} onClose={noop} />,
  );
  expect(html).toContain(`class="tunnel-status-text" title="Fehler: ${error}"`);
});
