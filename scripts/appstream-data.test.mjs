import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, truncateSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { gunzipSync } from "node:zlib";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  buildAppstreamData, dep11Yaml, iconTarballs, parseMetainfoScreenshots, pngSize, readScreenshotFiles, tarFiles,
} from "./appstream-data.mjs";
import { inspectTar } from "./release-bundle.mjs";

const iconDir = resolve(import.meta.dirname, "../src-tauri/icons");
const iconName = "werkterm_de.werklade.werkterm.png";
const screenshotName = "werkterm-terminal-1.png";
const url = `https://pkg.werklade.de/werkterm/media/${screenshotName}`;
const screenshotBlock = `
<screenshots>
  <screenshot type="default">
    <caption>Terminal &amp; editor</caption>
    <caption xml:lang="de">Terminal &quot;Editor&quot;</caption>
    <image type="source" width="1600" height="900">${url}</image>
  </screenshot>
</screenshots>`;
const metainfo = `
<component type="desktop-application">
  <id>de.werklade.werkterm</id>
  <name>Werkterm</name><name xml:lang="de">Werkterm</name>
  <summary>SSH terminal</summary><summary xml:lang="de">SSH-Terminal</summary>
  <developer><name>Developer</name></developer>
  <description>
    <p>Terminal &amp; editor</p><p xml:lang="de">Terminal &lt;Editor&gt;</p>
    <ul><li>Tabs</li><li xml:lang="de">Reiter</li></ul>
  </description>
  <project_license>GPL-3.0-or-later</project_license>
  <url type="homepage">https://example.org</url>
  <url type="bugtracker">https://example.org/issues</url>
  <categories><category>System</category><category>TerminalEmulator</category></categories>
  <keywords><keyword>ssh</keyword><keyword>tunnel</keyword></keywords>
  <provides><binary>werkterm</binary></provides>
  <content_rating type="oars-1.1"/>
  ${screenshotBlock}
  <releases><release version="1.0.0" date="2025-01-01"/></releases>
</component>`;

function pngHeader(width, height) {
  const header = Buffer.alloc(33);
  Buffer.from("89504e470d0a1a0a0000000d49484452", "hex").copy(header);
  header.writeUInt32BE(width, 16);
  header.writeUInt32BE(height, 20);
  return header;
}

function sha256(data) {
  return createHash("sha256").update(data).digest("hex");
}

it("reads IHDR dimensions and rejects invalid PNG headers", () => {
  const png = pngHeader(1600, 900);
  expect(pngSize(png)).toEqual({ width: 1600, height: 900 });
  expect(() => pngSize(png.subarray(0, 24))).toThrow(/PNG/);
  expect(() => pngSize(Buffer.alloc(33))).toThrow(/PNG/);
  expect(() => pngSize(pngHeader(0, 900))).toThrow(/PNG/);
  png.write("IDAT", 12);
  expect(() => pngSize(png)).toThrow(/PNG/);
});

it("parses the source URL, default flag and localized captions", () => {
  expect(parseMetainfoScreenshots(metainfo)).toEqual([
    { url, captions: { C: "Terminal & editor", de: 'Terminal "Editor"' }, default: true },
  ]);
  expect(parseMetainfoScreenshots(`<!-- ${screenshotBlock} -->`)).toEqual([]);
  const second = `<screenshot><image>${url.replace("-1.png", "-2.png")}</image></screenshot>`;
  expect(parseMetainfoScreenshots(screenshotBlock.replace("</screenshots>", `${second}</screenshots>`))[1].default).toBe(false);
});

it.each([
  screenshotBlock.replace(url, url.replace("https:", "http:")),
  screenshotBlock.replace(url, url.replace(screenshotName, "../" + screenshotName)),
  screenshotBlock.replace(url, url + "?v=1"),
  screenshotBlock.replace(url, url.replace(screenshotName, "terminal-1.png")),
  screenshotBlock.replace(' type="default"', ""),
  screenshotBlock.replace('type="source"', 'type="thumbnail"'),
  screenshotBlock.replace("</screenshot>", "<video>unexpected</video></screenshot>"),
  screenshotBlock.repeat(2),
  "<screenshots/>",
])("rejects unexpected screenshot metadata (%#)", xml => {
  expect(() => parseMetainfoScreenshots(xml)).toThrow();
});

it("emits deterministic DEP-11 YAML with localized text and absolute media URLs", () => {
  const screenshots = parseMetainfoScreenshots(metainfo).map(screenshot => ({ ...screenshot, width: 1600, height: 900 }));
  const options = {
    dist: "test", metainfo, screenshots, version: "1.0.0",
    icons: [{ name: iconName, width: 64, height: 64, scale: 2 }],
    remoteIcons: [{ url: "https://pkg.werklade.de/werkterm/media/werkterm-icon-64.png", width: 64, height: 64 }],
    stockIcon: "werkterm",
  };
  const yaml = dep11Yaml(options);
  expect(yaml).toBe(dep11Yaml(options));
  expect(yaml.startsWith("---\nFile: DEP-11\nVersion: '0.16'\nOrigin: werklade-test-main\n---\n")).toBe(true);
  expect(yaml.split("\n").filter(line => /^(Package|ID):/.test(line))).toEqual([
    "ID: de.werklade.werkterm", "Package: werkterm",
  ]);
  expect(yaml).toContain('Categories:\n  - "System"\n  - "TerminalEmulator"\n');
  expect(yaml).toContain('Keywords:\n  "C":\n    - "ssh"\n    - "tunnel"\nProvides:\n  binaries:\n    - "werkterm"\n');
  expect(yaml).toContain("ContentRating:\n  oars-1.1: {}\n");
  expect(yaml).toContain('Summary:\n  "C": "SSH terminal"\n  "de": "SSH-Terminal"');
  expect(yaml).toContain('  "de": "<p>Terminal &lt;Editor&gt;</p><ul><li>Reiter</li></ul>"');
  expect(yaml).toContain(`Icon:\n  stock: "werkterm"\n  cached:\n    - name: "${iconName}"\n      width: 64\n      height: 64\n      scale: 2\n` +
    '  remote:\n    - url: "https://pkg.werklade.de/werkterm/media/werkterm-icon-64.png"\n      width: 64\n      height: 64\n');
  expect(() => dep11Yaml({ ...options, stockIcon: "../x" })).toThrow(/Stock-Icon/);
  expect(() => dep11Yaml({ ...options, remoteIcons: [{ url: "https://example.com/x.png", width: 64, height: 64 }] })).toThrow();
  expect(yaml).toContain('Screenshots:\n  - default: true');
  expect(yaml).toContain('    caption:\n      "C": "Terminal & editor"\n      "de": "Terminal \\"Editor\\""');
  expect(yaml).toContain(`    source-image:\n      url: "${url}"\n      width: 1600\n      height: 900`);
  expect(yaml).toContain('Releases:\n  - version: "1.0.0"\n    unix-timestamp: 1735689600');
  expect(yaml).not.toContain("MediaBaseUrl");
  expect(yaml).not.toContain("Developer");
});

it("includes translated keyword lists and OARS attributes", () => {
  const xml = metainfo.replace("</keywords>", '<keyword xml:lang="de">Tunnel &amp; SSH</keyword></keywords>')
    .replace('<content_rating type="oars-1.1"/>', `<content_rating type="oars-1.1">
      <content_attribute id="violence-cartoon">none</content_attribute>
      <content_attribute id="language-profanity">mild</content_attribute>
    </content_rating>`);
  const yaml = dep11Yaml({ dist: "test", metainfo: xml, icons: [] });
  expect(yaml).toContain('Keywords:\n  "C":\n    - "ssh"\n    - "tunnel"\n  "de":\n    - "Tunnel & SSH"\n');
  expect(yaml).toContain('ContentRating:\n  oars-1.1:\n    "violence-cartoon": "none"\n    "language-profanity": "mild"\n');
});

it.each([
  ["de.werklade.werkterm</id>", "de.werklade.werkterm: unsafe</id>", /Metainfo-ID/],
  ["</categories>", "<category extra='x'>Utility</category></categories>", /category/],
  ["</categories>", "</categories><categories/>", /categories/],
  ["</keywords>", '<keyword xml:lang="de!">Tunnel</keyword></keywords>', /Übersetzungsattribute/],
  ["</provides>", "<other>werkterm</other></provides>", /binary/],
  ['type="oars-1.1"', 'type="unknown"', /content_rating/],
  ['<content_rating type="oars-1.1"/>', '<content_rating type="oars-1.1"><content_attribute id="violence-cartoon">unknown</content_attribute></content_rating>', /content_attribute/],
])("rejects malformed AppStream metadata (%#)", (original, malformed, error) => {
  expect(() => dep11Yaml({ dist: "test", metainfo: metainfo.replace(original, malformed), icons: [] })).toThrow(error);
});

it.each([
  ["stable", "1.0.0", ["1.0.0", "0.9.0"]],
  ["test", "1.1.0", ["1.1.0", "1.0.0", "0.9.1", "0.9.0"]],
])("includes the expected releases for %s", (dist, version, expected) => {
  const xml = metainfo.replace(/<releases>.*<\/releases>/, `<releases>
    <release type="development" version="1.1.0" date="2025-01-02"/>
    <release version="1.0.0" date="2025-01-01"/>
    <release type="development" version="0.9.1" date="2024-12-31"/>
    <release version="0.9.0" date="2024-12-30"/>
  </releases>`);
  const yaml = dep11Yaml({ dist, version, metainfo: xml, icons: [] });
  expect([...yaml.matchAll(/^  - version: "([^"]+)"$/gm)].map(([, value]) => value)).toEqual(expected);
});

describe("AppStream archives", () => {
  let temp;
  beforeEach(() => {
    temp = mkdtempSync(join(tmpdir(), "werkterm-appstream-test-"));
  });
  afterEach(() => {
    rmSync(temp, { recursive: true, force: true });
  });

  it("round trips ustar entries with padding and reproducible headers", () => {
    const files = [{ name: "one.txt", data: Buffer.from("one") }, { name: "two.txt", data: Buffer.alloc(513, 2) }];
    const tar = tarFiles(files);
    expect(tar).toEqual(tarFiles(files));
    expect(tar.subarray(100, 124).toString()).toBe("0000644\x000000000\x000000000\x00");
    expect(tar.subarray(136, 148).toString()).toBe("00000000000\x00");
    expect(tar.subarray(265, 329)).toEqual(Buffer.alloc(64));
    const path = join(temp, "roundtrip.tar");
    writeFileSync(path, tar);
    expect(inspectTar(path)).toEqual(files.map(({ name, data }) => ({ name, size: data.length, type: "0", sha256: sha256(data) })));
  });

  it("packs each cache archive with the corresponding PNG", () => {
    const expected = new Map([
      ["icons-64x64.tar.gz", "64x64.png"],
      ["icons-64x64@2.tar.gz", "128x128.png"],
      ["icons-128x128.tar.gz", "128x128.png"],
      ["icons-128x128@2.tar.gz", "128x128@2x.png"],
    ]);
    const tarballs = iconTarballs(iconDir);
    expect([...tarballs.keys()]).toEqual([...expected.keys()]);
    const path = join(temp, "icon.tar");
    for (const [name, gzip] of tarballs) {
      writeFileSync(path, gunzipSync(gzip));
      const data = readFileSync(join(iconDir, expected.get(name)));
      expect(inspectTar(path)).toEqual([{ name: iconName, type: "0", size: data.length, sha256: sha256(data) }]);
    }
    writeFileSync(join(temp, "64x64.png"), pngHeader(65, 64));
    expect(() => iconTarballs(temp)).toThrow(/Falsche PNG-Bildgröße/);
  });

  it("fails the build when a referenced file is missing", () => {
    const out = join(temp, "out");
    expect(() => buildAppstreamData({ dist: "test", out, metainfo, mediaDir: temp })).toThrow(
      `Screenshot-Datei fehlt: ${join(temp, screenshotName)}`,
    );
    expect(existsSync(out)).toBe(false);
  });

  it("rejects a screenshot named like a remote icon", () => {
    const name = "werkterm-icon-64.png";
    writeFileSync(join(temp, name), pngHeader(1600, 900));
    const xml = metainfo.replace(url, url.replace(screenshotName, name));
    expect(() => buildAppstreamData({ dist: "test", out: join(temp, "out"), metainfo: xml, mediaDir: temp, version: "1.0.0" }))
      .toThrow(/für ein Icon reserviert/);
  });

  it("packs only referenced PNGs plus the remote icons", () => {
    const data = pngHeader(1600, 900);
    writeFileSync(join(temp, screenshotName), data);
    writeFileSync(join(temp, "werkterm-editor-1.png"), data);
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    try {
      const options = { dist: "stable", out: join(temp, "out"), mediaDir: temp, version: "1.0.0" };
      const { appstreamPath, mediaPath } = buildAppstreamData({ ...options, metainfo });
      expect(warn).toHaveBeenCalledWith(expect.stringContaining("werkterm-editor-1.png"));
      const iconEntries = [[128, "128x128.png"], [64, "64x64.png"]].map(([size, source]) => {
        const icon = readFileSync(join(iconDir, source));
        return { name: `werkterm-icon-${size}.png`, type: "0", size: icon.length, sha256: sha256(icon) };
      });
      expect(inspectTar(mediaPath)).toEqual([
        { name: screenshotName, type: "0", size: data.length, sha256: sha256(data) }, ...iconEntries,
      ]);
      expect(inspectTar(appstreamPath).map(entry => entry.name)).toEqual([
        "Components-amd64.yml.gz", "icons-64x64.tar.gz", "icons-64x64@2.tar.gz", "icons-128x128.tar.gz", "icons-128x128@2.tar.gz",
      ]);
      const noMedia = buildAppstreamData({ ...options, metainfo: metainfo.replace(screenshotBlock, "") });
      expect(inspectTar(noMedia.mediaPath)).toEqual(iconEntries);
      const tar = readFileSync(appstreamPath);
      const [components] = inspectTar(appstreamPath);
      expect(gunzipSync(tar.subarray(512, 512 + components.size)).toString()).not.toContain("Screenshots:");
    } finally {
      warn.mockRestore();
    }
  });

  it("rejects screenshots exceeding the size limit or outside the dimension rules", () => {
    const path = join(temp, screenshotName);
    const screenshots = parseMetainfoScreenshots(metainfo);
    for (const [width, height] of [[1279, 720], [1600, 1000]]) {
      writeFileSync(path, pngHeader(width, height));
      expect(() => readScreenshotFiles(screenshots, temp)).toThrow(/1280x720/);
    }
    const oversized = Buffer.alloc(8 * 1024 * 1024 + 1);
    pngHeader(1600, 900).copy(oversized);
    writeFileSync(path, oversized);
    expect(() => readScreenshotFiles(screenshots, temp)).toThrow(/8 MiB/);
  });

  it("accepts 40 MiB of media and rejects one byte more before writing media.tar", () => {
    const iconBytes = ["64x64.png", "128x128.png"].reduce((sum, source) => sum + readFileSync(join(iconDir, source)).length, 0);
    const images = Array.from({ length: 6 }, (_, index) => {
      const name = `werkterm-terminal-${index + 1}.png`;
      const path = join(temp, name);
      writeFileSync(path, pngHeader(1600, 900));
      truncateSync(path, (index < 4 ? 8 : 4) * 1024 * 1024 - (index === 5 ? iconBytes : 0));
      return `<screenshot${index === 0 ? ' type="default"' : ""}><image>${url.replace(screenshotName, name)}</image></screenshot>`;
    });
    const xml = metainfo.replace(screenshotBlock, `<screenshots>${images.join("")}</screenshots>`);
    const options = { dist: "test", metainfo: xml, mediaDir: temp, version: "1.0.0" };
    const { mediaPath } = buildAppstreamData({ ...options, out: join(temp, "at-limit") });
    expect(existsSync(mediaPath)).toBe(true);

    truncateSync(join(temp, "werkterm-terminal-6.png"), 4 * 1024 * 1024 - iconBytes + 1);
    const out = join(temp, "over-limit");
    expect(() => buildAppstreamData({ ...options, out })).toThrow(/zusammen größer als 40 MiB/);
    expect(existsSync(join(out, "media.tar"))).toBe(false);
  });
});
