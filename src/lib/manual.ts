const pages = import.meta.glob<string>("../../docs/manual/*/*.md", {
  query: "?raw", import: "default", eager: true,
});
const images = import.meta.glob<string>("../../docs/{screenshots,appstream}/*.png", {
  query: "?url", import: "default", eager: true,
});

export type ManualLang = "de" | "en";
export const MANUAL_HOME = "README.md";
export const MANUAL_QUICK_START = "quick-start.md";

export function manualLang(appLanguage: string): ManualLang {
  return /^de(?:-|$)/i.test(appLanguage) ? "de" : "en";
}

function isPageName(page: string): boolean {
  return page === MANUAL_HOME || /^[a-z0-9-]+\.md$/.test(page);
}

export function manualPage(
  lang: ManualLang,
  page: string,
): { lang: ManualLang; page: string; markdown: string } | null {
  if (!isPageName(page)) return null;
  const markdown = pages[`../../docs/manual/${lang}/${page}`];
  if (typeof markdown === "string") return { lang, page, markdown };
  return lang === "de" ? manualPage("en", page) : null;
}

export type ManualLink =
  | { kind: "page"; lang: ManualLang; page: string; anchor: string | null }
  | { kind: "anchor"; anchor: string }
  | { kind: "image"; url: string }
  | { kind: "external"; url: string }
  | { kind: "invalid" };

function resolveRepoPath(lang: ManualLang, path: string): string | null {
  const segments: string[] = ["docs", "manual", lang];
  for (const segment of path.split("/")) {
    if (!segment || segment === ".") continue;
    if (segment === "..") {
      if (!segments.length) return null;
      segments.pop();
    } else {
      segments.push(segment);
    }
  }
  return segments.join("/");
}

export function resolveManualLink(lang: ManualLang, page: string, href: string): ManualLink {
  const target = href.trim();
  if (/^https:/i.test(target)) {
    try {
      new URL(target);
      return { kind: "external", url: href };
    } catch {
      return { kind: "invalid" };
    }
  }
  if (!target || /^(?:\/|[a-z][a-z\d+.-]*:)/i.test(target) || /[\\\u0000-\u001f\u007f]/.test(target)) {
    return { kind: "invalid" };
  }

  const hash = target.indexOf("#");
  const fragment = hash === -1 ? null : target.slice(hash + 1);
  let anchor: string | null;
  let path: string;
  try {
    anchor = fragment === null ? null : decodeURIComponent(fragment);
    path = decodeURIComponent(hash === -1 ? target : target.slice(0, hash));
  } catch {
    return { kind: "invalid" };
  }

  if (!path && anchor !== null) return { kind: "anchor", anchor };
  if (!isPageName(page) || path.startsWith("/") || /[\\\u0000-\u001f\u007f]/.test(path)) {
    return { kind: "invalid" };
  }
  const repoPath = resolveRepoPath(lang, path);
  if (!repoPath || path.endsWith("/")) return { kind: "invalid" };

  const manual = /^docs\/manual\/(de|en)\/(.*)$/.exec(repoPath);
  if (manual) {
    const targetLang: ManualLang = manual[1] === "de" ? "de" : "en";
    const targetPage = manual[2];
    if (!isPageName(targetPage)) return { kind: "invalid" };
    return typeof pages[`../../${repoPath}`] === "string"
      ? { kind: "page", lang: targetLang, page: targetPage, anchor }
      : { kind: "invalid" };
  }

  const image = images[`../../${repoPath}`];
  if (image) return { kind: "image", url: image };
  if (/\.(?:png|jpe?g|gif|webp|svg|avif|bmp|ico)$/i.test(repoPath)) return { kind: "invalid" };

  const urlPath = repoPath.split("/").map(encodeURIComponent).join("/");
  const suffix = fragment === null ? "" : `#${fragment}`;
  return { kind: "external", url: `https://github.com/werklade/werkterm/blob/main/${urlPath}${suffix}` };
}

export function headingSlug(text: string): string {
  return text.toLowerCase().replace(/[^\p{L}\p{Nd} _-]/gu, "").replace(/ /g, "-");
}
