import { mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { gzipSync } from "node:zlib";

const ROOT = resolve(import.meta.dirname, "..");
const MEDIA_DIR = join(ROOT, "docs", "appstream");
const ICON_DIR = join(ROOT, "src-tauri", "icons");
const METAINFO = join(ROOT, "src-tauri", "linux", "de.werklade.werkterm.metainfo.xml");
const MEDIA_URL = "https://pkg.werklade.de/werkterm/media/";
const MEDIA_NAME = /^werkterm-[a-z0-9-]+-[0-9]+\.png$/;
const MAX_MEDIA_BYTES = 8 * 1024 * 1024;
const MAX_TOTAL_MEDIA_BYTES = 40 * 1024 * 1024;
const MAX_MEDIA_FILES = 20;
const ICON_NAME = "werkterm_de.werklade.werkterm.png";
const ICONS = [
  { size: 64, scale: 1, source: "64x64.png" },
  { size: 64, scale: 2, source: "128x128.png" },
  { size: 128, scale: 1, source: "128x128.png" },
  { size: 128, scale: 2, source: "128x128@2x.png" },
];
// App Center (Ubuntu) ignores cached icons and only uses stock or remote ones; it takes the first remote icon.
const STOCK_ICON = "werkterm";
const REMOTE_ICONS = [
  { size: 128, source: "128x128.png" },
  { size: 64, source: "64x64.png" },
];
const PNG_SIGNATURE = Buffer.from("89504e470d0a1a0a", "hex");

export function pngSize(buffer) {
  if (buffer.length < 33 || !buffer.subarray(0, 8).equals(PNG_SIGNATURE) ||
      buffer.readUInt32BE(8) !== 13 || buffer.toString("latin1", 12, 16) !== "IHDR") {
    throw new Error("Ungültiger PNG-Header");
  }
  const width = buffer.readUInt32BE(16);
  const height = buffer.readUInt32BE(20);
  if (!width || !height || width > 0x7fffffff || height > 0x7fffffff) {
    throw new Error("Ungültige PNG-Bildgröße");
  }
  return { width, height };
}

const XML_ENTITIES = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };

function xmlText(text) {
  return text.trim().replace(/&(?:([a-z]+)|#(?:(\d+)|x([0-9a-fA-F]+)));|&/g, (entity, named, decimal, hex) => {
    if (Object.hasOwn(XML_ENTITIES, named)) return XML_ENTITIES[named];
    if (decimal || hex) return String.fromCodePoint(hex ? parseInt(hex, 16) : Number(decimal));
    throw new Error(`Ungültige XML-Entität: ${entity}`);
  });
}

function attributes(text) {
  const values = Object.create(null);
  while (text.trim()) {
    const match = /^\s+([\w:-]+)\s*=\s*(?:"([^"<]*)"|'([^'<]*)')/.exec(text);
    if (!match || Object.hasOwn(values, match[1])) throw new Error(`Ungültige XML-Attribute: ${text}`);
    values[match[1]] = xmlText(match[2] ?? match[3]);
    text = text.slice(match[0].length);
  }
  return values;
}

function locale(attrs) {
  const lang = attrs["xml:lang"];
  if (Object.keys(attrs).some(key => key !== "xml:lang") ||
      (lang !== undefined && !/^[a-zA-Z][a-zA-Z0-9_@-]*$/.test(lang))) {
    throw new Error("Ungültige Übersetzungsattribute in der Metainfo");
  }
  return lang ?? "C";
}

function mediaName(url) {
  const name = url.slice(MEDIA_URL.length);
  if (!url.startsWith(MEDIA_URL) || !MEDIA_NAME.test(name) || name.length > 67 || name !== name.trim()) {
    throw new Error(`Ungültige Screenshot-URL: ${url}`);
  }
  return name;
}

const withoutComments = xml => xml.replace(/<!--[\s\S]*?-->/g, "");

export function parseMetainfoScreenshots(xml) {
  const source = withoutComments(xml);
  const block = /<screenshots>\s*([\s\S]*?)<\/screenshots>/.exec(source);
  const remaining = block ? source.replace(block[0], "") : source;
  if (/<\/?screenshots?(?=[\s/>])/.test(remaining)) {
    throw new Error("Unerwarteter Screenshot-Block in der Metainfo");
  }
  if (!block) return [];

  const screenshots = [];
  let body = block[1].trim();
  while (body) {
    const entry = /^<screenshot([^>]*?)>([\s\S]*?)<\/screenshot>/.exec(body);
    if (!entry) throw new Error("Unerwarteter Eintrag in <screenshots>");
    const attrs = attributes(entry[1]);
    if (Object.keys(attrs).some(key => key !== "type") ||
        (attrs.type !== undefined && !["default", "normal"].includes(attrs.type))) {
      throw new Error("Unerwartete Attribute in <screenshot>");
    }

    const captions = new Map();
    let url;
    let children = entry[2].trim();
    while (children) {
      const child = /^<(caption|image)([^>]*?)>([^<]*)<\/\1>/.exec(children);
      if (!child) throw new Error("Unerwarteter Inhalt in <screenshot>");
      const childAttrs = attributes(child[2]);
      const value = xmlText(child[3]);
      if (child[1] === "caption") {
        const lang = locale(childAttrs);
        if (!value || captions.has(lang)) throw new Error(`Ungültige Screenshot-Beschriftung: ${lang}`);
        captions.set(lang, value);
      } else {
        if (url || (childAttrs.type !== undefined && childAttrs.type !== "source") ||
            Object.entries(childAttrs).some(([key, value]) => key !== "type" &&
              (!["width", "height"].includes(key) || !/^[1-9][0-9]*$/.test(value)))) {
          throw new Error("Genau ein Quellbild pro Screenshot erwartet");
        }
        mediaName(value);
        url = value;
      }
      children = children.slice(child[0].length).trim();
    }
    if (!url) throw new Error("Quellbild in <screenshot> fehlt");
    screenshots.push({ url, captions: Object.fromEntries(captions), default: attrs.type === "default" });
    body = body.slice(entry[0].length).trim();
  }
  if (screenshots.filter(screenshot => screenshot.default).length !== 1) {
    throw new Error("Genau ein Standard-Screenshot erwartet");
  }
  return screenshots;
}

function localizedText(xml, tag) {
  return Object.fromEntries([...xml.matchAll(new RegExp(`<${tag}([^>]*?)>([^<]*)</${tag}>`, "g"))]
    .map(([, attrs, value]) => [locale(attributes(attrs)), xmlText(value)]));
}

function descriptions(xml) {
  const body = xml.match(/<description>([\s\S]*?)<\/description>/)?.[1];
  if (!body) throw new Error("<description> fehlt in der Metainfo");
  const localized = new Map();
  const append = (lang, html) => localized.set(lang, (localized.get(lang) ?? "") + html);
  const htmlText = text => xmlText(text).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  let remaining = body.trim();
  while (remaining) {
    const block = /^<(p|ul)([^>]*?)>([\s\S]*?)<\/\1>/.exec(remaining);
    if (!block) throw new Error("Unerwarteter Inhalt in <description>");
    if (block[1] === "p" && !block[3].includes("<")) {
      append(locale(attributes(block[2])), `<p>${htmlText(block[3])}</p>`);
    } else if (block[1] === "ul" && !block[2].trim()) {
      const items = new Map();
      let list = block[3].trim();
      while (list) {
        const item = /^<li([^>]*?)>([^<]*)<\/li>/.exec(list);
        if (!item) throw new Error("Unerwarteter Inhalt in <ul>");
        const lang = locale(attributes(item[1]));
        items.set(lang, (items.get(lang) ?? "") + `<li>${htmlText(item[2])}</li>`);
        list = list.slice(item[0].length).trim();
      }
      for (const [lang, html] of items) append(lang, `<ul>${html}</ul>`);
    } else {
      throw new Error("Unerwarteter Inhalt in <description>");
    }
    remaining = remaining.slice(block[0].length).trim();
  }
  return Object.fromEntries(localized);
}

function checkDist(dist) {
  if (dist !== "stable" && dist !== "test") throw new Error("--dist test oder --dist stable angeben");
}

function scalar(value) {
  if (typeof value !== "string" || !value) throw new Error("Textwert in der Metainfo fehlt");
  // YAML needs explicit escapes for C1 controls and Unicode line breaks as well as JSON escapes.
  return JSON.stringify(value).replace(/[\u007f-\u009f\u2028\u2029]/g, char =>
    `\\u${char.charCodeAt(0).toString(16).padStart(4, "0")}`);
}

function localizedYaml(lines, key, values, indent = "") {
  lines.push(`${indent}${key}:`);
  for (const lang of Object.keys(values).sort()) {
    lines.push(`${indent}  ${scalar(lang)}: ${scalar(values[lang])}`);
  }
}

function metadataBlock(xml, tag, allowedAttributes = "") {
  const block = new RegExp(`<${tag}(${allowedAttributes})(?:\\s*/>|>([\\s\\S]*?)</${tag}>)`).exec(xml);
  const remaining = block ? xml.replace(block[0], "") : xml;
  if (new RegExp(`</?${tag}(?=[\\s/>])`).test(remaining)) {
    throw new Error(`Unerwarteter <${tag}>-Block in der Metainfo`);
  }
  return block;
}

function metadataEntries(body, tag, parseAttributes) {
  const entries = [];
  const pattern = new RegExp(`^<${tag}((?:\\s+[^>]*?)?)>([^<]*)</${tag}>`);
  let remaining = body.trim();
  while (remaining) {
    const entry = pattern.exec(remaining);
    if (!entry) throw new Error(`Unerwarteter Eintrag für <${tag}>`);
    const value = xmlText(entry[2]);
    if (!value) throw new Error(`Leerer <${tag}>-Eintrag`);
    entries.push([parseAttributes(attributes(entry[1])), value]);
    remaining = remaining.slice(entry[0].length).trim();
  }
  return entries;
}

function metadataList(xml, block, tag, parseAttributes = attrs => {
  if (Object.keys(attrs).length) throw new Error(`Unerwartete Attribute in <${tag}>`);
}) {
  return metadataEntries(metadataBlock(xml, block, "\\s*")?.[2] ?? "", tag, parseAttributes);
}

function appendMetadata(lines, xml) {
  const categories = metadataList(xml, "categories", "category");
  if (categories.length) lines.push("Categories:", ...categories.map(([, value]) => `  - ${scalar(value)}`));

  const keywords = new Map();
  for (const [lang, value] of metadataList(xml, "keywords", "keyword", locale)) {
    if (!keywords.has(lang)) keywords.set(lang, []);
    keywords.get(lang).push(value);
  }
  if (keywords.size) lines.push("Keywords:");
  for (const lang of [...keywords.keys()].sort()) {
    lines.push(`  ${scalar(lang)}:`, ...keywords.get(lang).map(value => `    - ${scalar(value)}`));
  }

  const binaries = metadataList(xml, "provides", "binary");
  if (binaries.length) lines.push("Provides:", "  binaries:", ...binaries.map(([, value]) => `    - ${scalar(value)}`));

  const rating = metadataBlock(xml, "content_rating", "[^>]*?");
  if (!rating) return;
  const attrs = attributes(rating[1]);
  if (Object.keys(attrs).length !== 1 || attrs.type !== "oars-1.1") {
    throw new Error("Ungültige Attribute in <content_rating>");
  }
  const ratings = new Map();
  for (const [id, value] of metadataEntries(rating[2] ?? "", "content_attribute", attrs => {
    if (Object.keys(attrs).length !== 1 || !/^[a-z0-9]+(?:-[a-z0-9]+)+$/.test(attrs.id ?? "")) {
      throw new Error("Ungültige Attribute in <content_attribute>");
    }
    return attrs.id;
  })) {
    if (ratings.has(id) || !["none", "mild", "moderate", "intense"].includes(value)) {
      throw new Error(`Ungültiger <content_attribute>-Eintrag: ${id}`);
    }
    ratings.set(id, value);
  }
  lines.push("ContentRating:", ratings.size ? "  oars-1.1:" : "  oars-1.1: {}");
  for (const [id, value] of ratings) lines.push(`    ${scalar(id)}: ${scalar(value)}`);
}

export function dep11Yaml({ dist, metainfo, screenshots = [], icons, remoteIcons = [], stockIcon, version }) {
  checkDist(dist);
  const xml = withoutComments(metainfo);
  const component = xml.replace(/<developer\b[^>]*>[\s\S]*?<\/developer>/g, "");
  const license = xml.match(/<project_license>([^<]*)<\/project_license>/)?.[1];
  const urls = Object.fromEntries([...xml.matchAll(/<url\s+type="(homepage|bugtracker)">([^<]*)<\/url>/g)]
    .map(([, type, value]) => [type, xmlText(value)]));
  const releaseBlock = xml.match(/<releases>([\s\S]*?)<\/releases>/)?.[1] ?? "";
  const releases = [...releaseBlock.matchAll(/<release\s+([^>]*?)(?:\/>|>)/g)].map(([, attrs]) => {
    const release = attributes(` ${attrs}`);
    const timestamp = Date.parse(`${release.date}T00:00:00Z`);
    if (!Number.isFinite(timestamp) || new Date(timestamp).toISOString().slice(0, 10) !== release.date) {
      throw new Error(`Ungültiges Release-Datum: ${release.date}`);
    }
    return { version: release.version, timestamp: timestamp / 1000, type: release.type };
  }).filter(release => dist === "test" || release.type === undefined);
  if (version !== undefined && releases[0]?.version !== version) {
    throw new Error(`Erster Metainfo-Release muss Version ${version} haben`);
  }

  const packageName = "werkterm";
  const id = xmlText(metadataBlock(component, "id")?.[2] ?? "");
  if (!/^[a-z0-9][a-z0-9.+-]+$/.test(packageName)) throw new Error(`Ungültiger Paketname: ${packageName}`);
  if (!/^[a-z0-9.]+$/.test(id)) throw new Error(`Ungültige Metainfo-ID: ${id}`);
  const lines = [
    "---", "File: DEP-11", "Version: '0.16'", `Origin: werklade-${dist}-main`,
    "---",
    `Type: ${scalar("desktop-application")}`,
    `ID: ${id}`,
    `Package: ${packageName}`,
  ];
  localizedYaml(lines, "Name", localizedText(component, "name"));
  localizedYaml(lines, "Summary", localizedText(component, "summary"));
  localizedYaml(lines, "Description", descriptions(component));
  lines.push("Launchable:", "  desktop-id:", `    - ${scalar("Werkterm.desktop")}`,
    `ProjectLicense: ${scalar(license && xmlText(license))}`, "Url:",
    `  homepage: ${scalar(urls.homepage)}`, `  bugtracker: ${scalar(urls.bugtracker)}`);
  appendMetadata(lines, component);
  lines.push("Icon:");
  if (stockIcon !== undefined) {
    if (!/^[a-z0-9][a-z0-9._-]*$/.test(stockIcon)) throw new Error(`Ungültiger Stock-Icon-Name: ${stockIcon}`);
    lines.push(`  stock: ${scalar(stockIcon)}`);
  }
  lines.push("  cached:");
  for (const { name, width, height, scale } of icons) {
    lines.push(`    - name: ${scalar(name)}`, `      width: ${width}`, `      height: ${height}`);
    if (scale === 2) lines.push("      scale: 2");
  }
  if (remoteIcons.length) {
    lines.push("  remote:");
    for (const { url, width, height } of remoteIcons) {
      mediaName(url);
      lines.push(`    - url: ${scalar(url)}`, `      width: ${width}`, `      height: ${height}`);
    }
  }
  if (screenshots.length) {
    lines.push("Screenshots:");
    for (const screenshot of screenshots) {
      lines.push(`  - default: ${screenshot.default}`);
      if (Object.keys(screenshot.captions).length) localizedYaml(lines, "caption", screenshot.captions, "    ");
      lines.push("    source-image:", `      url: ${scalar(screenshot.url)}`,
        `      width: ${screenshot.width}`, `      height: ${screenshot.height}`);
    }
  }
  if (releases.length) {
    lines.push("Releases:");
    for (const release of releases) {
      lines.push(`  - version: ${scalar(release.version)}`, `    unix-timestamp: ${release.timestamp}`);
    }
  }
  return lines.join("\n") + "\n";
}

export function tarFiles(files) {
  const blocks = [];
  for (const { name, data } of files) {
    if (!/^[A-Za-z0-9][A-Za-z0-9.@_-]{0,99}$/.test(name) || name !== name.trim()) {
      throw new Error(`Ungültiger tar-Dateiname: ${name}`);
    }
    const header = Buffer.alloc(512);
    const octal = (offset, length, value) => {
      header.write(value.toString(8).padStart(length - 1, "0"), offset, length - 1, "ascii");
    };
    header.write(name, 0, 100, "ascii");
    octal(100, 8, 0o644);
    octal(108, 8, 0);
    octal(116, 8, 0);
    octal(124, 12, data.length);
    octal(136, 12, 0);
    header.fill(32, 148, 156);
    header.write("0", 156, "ascii");
    header.write("ustar\0" + "00", 257, "ascii");
    octal(148, 7, header.reduce((sum, byte) => sum + byte, 0));
    header[154] = 0;
    blocks.push(header, data, Buffer.alloc((512 - data.length % 512) % 512));
  }
  blocks.push(Buffer.alloc(1024));
  return Buffer.concat(blocks);
}

export function iconTarballs(iconDir) {
  const tarballs = new Map();
  for (const { size, scale, source } of ICONS) {
    const data = readFileSync(join(iconDir, source));
    const { width, height } = pngSize(data);
    if (width !== size * scale || height !== size * scale) {
      throw new Error(`Falsche PNG-Bildgröße für ${source}: ${width}x${height}`);
    }
    const suffix = scale === 2 ? "@2" : "";
    tarballs.set(`icons-${size}x${size}${suffix}.tar.gz`, gzipSync(tarFiles([{ name: ICON_NAME, data }])));
  }
  return tarballs;
}

export function remoteIconFiles(iconDir) {
  return REMOTE_ICONS.map(({ size, source }) => {
    const data = readFileSync(join(iconDir, source));
    const { width, height } = pngSize(data);
    if (width !== size || height !== size) throw new Error(`Falsche PNG-Bildgröße für ${source}: ${width}x${height}`);
    const name = `werkterm-icon-${size}.png`;
    return { name, data, icon: { url: MEDIA_URL + name, width, height } };
  });
}

export function readScreenshotFiles(screenshots, mediaDir = MEDIA_DIR, warn = console.warn) {
  const names = new Set(screenshots.map(({ url }) => mediaName(url)));
  if (names.size > MAX_MEDIA_FILES) throw new Error(`Höchstens ${MAX_MEDIA_FILES} Screenshot-Dateien erlaubt`);

  const files = new Map();
  const dimensions = new Map();
  for (const entry of readdirSync(mediaDir, { withFileTypes: true }).sort((a, b) => a.name < b.name ? -1 : a.name > b.name ? 1 : 0)) {
    const { name } = entry;
    if (!/\.png$/i.test(name)) continue;
    if (!entry.isFile()) throw new Error(`Keine reguläre Screenshot-Datei: ${name}`);
    mediaName(MEDIA_URL + name);
    const path = join(mediaDir, name);
    if (statSync(path).size > MAX_MEDIA_BYTES) throw new Error(`Screenshot größer als 8 MiB: ${name}`);
    const data = readFileSync(path);
    const { width, height } = pngSize(data);
    if (width < 1280 || height < 720 || Math.abs(width * 9 / (height * 16) - 1) > 0.01) {
      throw new Error(`Screenshot muss mindestens 1280x720 und im Format 16:9 sein: ${name} (${width}x${height})`);
    }
    if (names.has(name)) {
      files.set(name, data);
      dimensions.set(name, { width, height });
    } else {
      warn(`Hinweis: Screenshot wird in der Metainfo nicht referenziert: ${name}`);
    }
  }
  for (const name of names) {
    if (!files.has(name)) throw new Error(`Screenshot-Datei fehlt: ${join(mediaDir, name)}`);
  }
  return {
    screenshots: screenshots.map(screenshot => ({ ...screenshot, ...dimensions.get(mediaName(screenshot.url)) })),
    files: [...files].map(([name, data]) => ({ name, data })),
  };
}

export function buildAppstreamData({
  dist, out, metainfo = readFileSync(METAINFO, "utf8"), mediaDir = MEDIA_DIR,
  iconDir = ICON_DIR, version = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8")).version,
}) {
  checkDist(dist);
  const { screenshots, files } = readScreenshotFiles(parseMetainfoScreenshots(metainfo), mediaDir);
  const remote = remoteIconFiles(iconDir);
  const media = [...files, ...remote.map(({ name, data }) => ({ name, data }))];
  const clash = files.find(({ name }) => remote.some(icon => icon.name === name));
  if (clash) throw new Error(`Screenshot-Name ist für ein Icon reserviert: ${clash.name}`);
  if (media.length > MAX_MEDIA_FILES) throw new Error(`Höchstens ${MAX_MEDIA_FILES} Mediendateien erlaubt`);
  if (media.reduce((sum, { data }) => sum + data.length, 0) > MAX_TOTAL_MEDIA_BYTES) {
    throw new Error("Mediendateien für den Upload sind zusammen größer als 40 MiB");
  }
  const icons = ICONS.map(({ size, scale }) => ({ name: ICON_NAME, width: size, height: size, scale }));
  const yaml = dep11Yaml({
    dist, metainfo, screenshots, icons, remoteIcons: remote.map(({ icon }) => icon), stockIcon: STOCK_ICON, version,
  });
  const tarballs = iconTarballs(iconDir);
  const appstream = tarFiles([
    { name: "Components-amd64.yml.gz", data: gzipSync(yaml) },
    ...[...tarballs].map(([name, data]) => ({ name, data })),
  ]);

  mkdirSync(out, { recursive: true });
  const appstreamPath = join(out, `appstream-${dist}.tar`);
  const mediaPath = join(out, "media.tar");
  writeFileSync(appstreamPath, appstream);
  writeFileSync(mediaPath, tarFiles(media));
  return { appstreamPath, mediaPath };
}

if (process.argv[1] && resolve(process.argv[1]) === import.meta.filename) {
  const [distFlag, dist, outFlag, out, ...extra] = process.argv.slice(2);
  if (distFlag !== "--dist" || outFlag !== "--out" || !out || out.startsWith("--") || extra.length) {
    console.error("Aufruf: node scripts/appstream-data.mjs --dist <stable|test> --out <ordner>");
    process.exitCode = 2;
  } else {
    try {
      const { appstreamPath, mediaPath } = buildAppstreamData({ dist, out });
      console.log(`Erstellt: ${appstreamPath}`);
      console.log(`Erstellt: ${mediaPath}`);
    } catch (error) {
      console.error(`Abbruch: ${error.message}`);
      process.exitCode = 1;
    }
  }
}
