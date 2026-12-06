import { resolveManualLink, type ManualLang } from "./manual";

/** One visited manual page. `lang` is null while the page follows the app language. */
export interface ManualEntry { lang: ManualLang | null; page: string; anchor: string | null }

export type ManualHistoryAction = { type: "go"; entry: ManualEntry } | { type: "back" };

export function manualHistory(history: ManualEntry[], action: ManualHistoryAction): ManualEntry[] {
  if (action.type === "go") return [...history, action.entry];
  return history.length > 1 ? history.slice(0, -1) : history;
}

export interface ManualLinkTargets {
  navigate(entry: ManualEntry): void;
  scrollTo(anchor: string): void;
  /** Only ever called with an https URL, and only from a click handler. */
  openExternal(url: string): void;
}

/** Acts on a clicked link: pages navigate, anchors scroll, https links open outside, everything else is ignored. */
export function followManualLink(lang: ManualLang, page: string, href: string, targets: ManualLinkTargets) {
  const link = resolveManualLink(lang, page, href);
  switch (link.kind) {
    case "page": targets.navigate({ lang: link.lang, page: link.page, anchor: link.anchor }); break;
    case "anchor": targets.scrollTo(link.anchor); break;
    case "external": targets.openExternal(link.url); break;
    case "image": case "invalid": break;
  }
}

export function manualImage(lang: ManualLang, page: string, src: string): string | null {
  const link = resolveManualLink(lang, page, src);
  return link.kind === "image" ? link.url : null;
}
