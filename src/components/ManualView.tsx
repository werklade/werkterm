import { useEffect, useMemo, useReducer, useRef } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useLanguage, useT } from "../i18n";
import { MANUAL_HOME, MANUAL_QUICK_START, manualLang, manualPage, type ManualLang } from "../lib/manual";
import { followManualLink, manualHistory, manualImage, type ManualEntry } from "../lib/manualNav";
import { MarkdownView, parseMarkdown, HEADING_ID_PREFIX } from "../lib/markdown";
import { ToolFrame } from "./ToolFrame";
import "./ManualView.css";

export function ManualView({ request }: { request?: { key: number; page: string } }) {
  const t = useT();
  const appLang = manualLang(useLanguage());
  const [history, dispatch] = useReducer(manualHistory, undefined, (): ManualEntry[] => [
    { lang: null, page: request?.page ?? MANUAL_HOME, anchor: null },
  ]);
  const handledKey = useRef(request?.key);
  const content = useRef<HTMLDivElement>(null);
  const focusAfterNavigation = useRef(false);

  // Opening the manual again from the menu navigates the existing tab.
  useEffect(() => {
    if (!request || request.key === handledKey.current) return;
    handledKey.current = request.key;
    focusAfterNavigation.current = false;
    dispatch({ type: "go", entry: { lang: null, page: request.page, anchor: null } });
  }, [request]);

  const entry = history[history.length - 1];
  const lang: ManualLang = entry.lang ?? appLang;
  const loaded = useMemo(() => manualPage(lang, entry.page), [lang, entry.page]);
  const blocks = useMemo(() => loaded ? parseMarkdown(loaded.markdown) : [], [loaded]);

  const scrollToAnchor = (anchor: string | null) => {
    const view = content.current;
    if (!view) return;
    const id = anchor === null ? null : `${HEADING_ID_PREFIX}${anchor}`;
    const target = id === null ? undefined : Array.from(view.querySelectorAll<HTMLElement>("[id]")).find(element => element.id === id);
    if (target) target.scrollIntoView?.({ block: "start" });
    else view.scrollTop = 0;
  };

  useEffect(() => {
    scrollToAnchor(entry.anchor);
    if (focusAfterNavigation.current) {
      focusAfterNavigation.current = false;
      // Focus the page title so screen readers announce the new page; fall back to the content area.
      const title = content.current?.querySelector<HTMLElement>("h1");
      (title ?? content.current)?.focus({ preventScroll: true });
    }
  }, [entry]);

  const go = (target: ManualEntry) => {
    focusAfterNavigation.current = true;
    dispatch({ type: "go", entry: target });
  };
  const open = (page: string) => go({ lang: null, page, anchor: null });
  const onLink = (href: string) => followManualLink(lang, entry.page, href, {
    navigate: go,
    scrollTo: scrollToAnchor,
    openExternal: url => { void openUrl(url).catch(() => undefined); },
  });

  return <ToolFrame className="manual-view" title={t("menu.help.manual")}>
    <nav className="manual-toolbar" aria-label={t("manual.nav")}>
      <button type="button" disabled={history.length < 2} onClick={() => { focusAfterNavigation.current = true; dispatch({ type: "back" }); }}>{t("manual.back")}</button>
      <button type="button" onClick={() => open(MANUAL_HOME)}>{t("manual.contents")}</button>
      <button type="button" onClick={() => open(MANUAL_QUICK_START)}>{t("manual.quickGuide")}</button>
    </nav>
    <div className="manual-content" ref={content} tabIndex={-1}>
      <article className="manual-article" lang={loaded?.lang ?? lang}>
        {loaded
          ? <MarkdownView blocks={blocks} onLink={onLink} resolveImage={src => manualImage(lang, entry.page, src)} />
          : <>
            <p role="alert">{t("manual.notFound")}</p>
            <p><a href={MANUAL_HOME} onClick={event => { event.preventDefault(); open(MANUAL_HOME); }}>{t("manual.contents")}</a></p>
          </>}
      </article>
    </div>
  </ToolFrame>;
}
