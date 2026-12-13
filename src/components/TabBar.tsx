import { tabToolIcons, type TabToolName } from "../lib/toolTabs";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { KindIcon } from "./KindIcon";
import { Icon } from "./Icon";
import { InlineRename } from "./InlineRename";
import { MenuBar } from "./MenuBar";
import type { ShellKind, ShellProfile } from "../lib/pty";
import { isElevatedProfile, profileFromAction, profileKind, profileMenuItems } from "../lib/shellProfiles";
import type { ConnectionKind } from "../lib/kindIcon";
import { pageTarget, revealTarget, tabScrollState, wheelTarget } from "../lib/tabScroll";
import { cleanTabTitle, displayTitle, isTerminalTab } from "../lib/tabTitle";
import { normalizeTabColor, resolveTabColor, TAB_PALETTE, tabColorStyle, themeOf } from "../lib/tabColors";
import { useT } from "../i18n";

export interface TerminalTab { profile?: string; startCommand?: string; recording?: boolean; id: number; kind: ConnectionKind; tool?: TabToolName; title: string; customTitle?: string; color?: string; exited: boolean; tooltip?: string; dirty?: boolean; shell?: string; logPath?: string; connected?: boolean }
interface Props {
  onLogToggle?(id: number): void; onOpenLogFolder?(): void;
  showNumbers?: boolean; showClose?: boolean;
  tabs: TerminalTab[]; activeId: number | null; hasWsl: boolean;
  /** Installed shells (Windows); the shell menu lists them when there is more than one. */
  profiles?: ShellProfile[]; /** Explain missing administrator entries (per-user install). */ adminHint?: boolean; onMenuOpen?: () => void;
  onColor: (id: number, color: string | undefined) => void;
  onRename: (id: number, title: string | undefined) => void;
  onSelect: (id: number) => void; onClose: (id: number) => void; onOpen: (kind: ShellKind, startCommand?: undefined, profile?: string) => void;
}
function tabIcon(tab: TerminalTab) {
  if (tab.tool) return <Icon name={tabToolIcons[tab.tool]}/>;
  if (tab.startCommand === "hardware") return <Icon name="tools"/>;
  if (tab.startCommand === "processes") return <Icon name="view"/>;
  return <KindIcon kind={tab.kind} shell={tab.shell} profile={tab.profile}/>;
}

function tabTooltip(tab: TerminalTab) {
  if (tab.customTitle === undefined) return tab.tooltip ?? tab.title;
  return [...new Set([tab.customTitle, tab.tooltip ?? tab.title])].join("\n");
}

function navigationIcon(path: string) {
  return <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round"><path d={path}/></svg>;
}

function revealActiveTab(viewport: HTMLDivElement, activeChanged = false) {
  const tab = viewport.querySelector<HTMLElement>('[aria-selected="true"]')?.parentElement;
  if (!tab) return;
  const target = revealTarget(viewport, { start: tab.offsetLeft, width: tab.offsetWidth });
  if (target !== null || activeChanged) viewport.scrollTo({ left: target ?? viewport.scrollLeft, behavior: "instant" });
}

function readTabColors() {
  if (typeof document === "undefined" || typeof getComputedStyle === "undefined") return { bgTab: "", bgTabActive: "", fg: "" };
  const style = getComputedStyle(document.documentElement);
  return { bgTab: style.getPropertyValue("--bg-tab"), bgTabActive: style.getPropertyValue("--bg-tab-active"), fg: style.getPropertyValue("--fg-primary") };
}

export function TabBar({ onLogToggle, onOpenLogFolder, tabs, activeId, hasWsl, profiles = [], adminHint = false, onMenuOpen, onSelect, onClose, onOpen, onRename, onColor, showNumbers = false, showClose = true }: Props) {
  const t = useT();
  const [context, setContext] = useState<{ id: number; x: number; y: number } | null>(null);
  const [colorExpanded, setColorExpanded] = useState(false);
  const colorPicker = useRef<HTMLInputElement>(null);
  const [vars, setVars] = useState(readTabColors);
  useEffect(() => {
    const refresh = () => setVars(previous => {
      const next = readTabColors();
      return previous.bgTab === next.bgTab && previous.bgTabActive === next.bgTabActive && previous.fg === next.fg ? previous : next;
    });
    const observer = new MutationObserver(refresh);
    observer.observe(document.documentElement, { attributes: true });
    refresh();
    return () => observer.disconnect();
  }, []);
  const [renamingId, setRenamingId] = useState<number | null>(null);
  const renameFocusId = useRef<number>(null);
  useLayoutEffect(() => {
    if (renamingId !== null || renameFocusId.current === null) return;
    const id = renameFocusId.current; renameFocusId.current = null;
    // Enter/Escape leave the focus nowhere: return it to the tab. After Tab or a click into the terminal the new
    // target takes the focus only after the blur, so wait a frame and leave it there.
    const frame = requestAnimationFrame(() => { if (!document.activeElement || document.activeElement === document.body) document.getElementById(`tab-${id}`)?.focus(); });
    return () => cancelAnimationFrame(frame);
  }, [renamingId]);
  const menu = useRef<HTMLDivElement>(null);
  const viewport = useRef<HTMLDivElement>(null);
  const navigation = useRef<HTMLDivElement>(null);
  const viewportWidth = useRef<number>(null);
  const activeVisible = useRef(true);
  const previousActiveId = useRef(activeId);
  const signature = JSON.stringify([showNumbers, showClose, renamingId, tabs.map(tab => [
    tab.id, displayTitle(tab), tab.exited, !!tab.dirty, !!tab.recording, !!tab.logPath, tab.profile, tab.startCommand,
  ])]);
  const [scroll, setScroll] = useState({ overflow: false, canLeft: false, canRight: false });
  const measuredScroll = useRef(scroll);
  const updateScroll = useCallback(() => {
    if (!viewport.current) return;
    const next = tabScrollState(viewport.current);
    const previous = measuredScroll.current;
    if (previous.overflow === next.overflow && previous.canLeft === next.canLeft && previous.canRight === next.canRight) return;
    measuredScroll.current = next;
    setScroll(next);
  }, []);
  const trackVisible = useCallback(() => {
    const element = viewport.current;
    if (!element) return;
    const tab = element.querySelector<HTMLElement>('[aria-selected="true"]')?.parentElement;
    activeVisible.current = !tab || (tab.offsetLeft >= element.scrollLeft - 1 &&
      tab.offsetLeft + tab.offsetWidth <= element.scrollLeft + element.clientWidth + 1);
  }, []);
  const measure = useCallback(() => {
    const element = viewport.current;
    if (!element) return;
    if (viewportWidth.current !== element.clientWidth) {
      viewportWidth.current = element.clientWidth;
      revealActiveTab(element);
    }
    if (navigation.current) {
      const { right, bottom } = navigation.current.getBoundingClientRect();
      navigation.current.style.setProperty("--tab-menu-available-width", `${right}px`);
      navigation.current.style.setProperty("--tab-menu-top", `${bottom}px`);
    }
    updateScroll();
    trackVisible();
  }, [trackVisible, updateScroll]);
  useLayoutEffect(() => {
    const activeChanged = previousActiveId.current !== activeId;
    previousActiveId.current = activeId;
    if (viewport.current && (activeChanged || activeVisible.current)) revealActiveTab(viewport.current, activeChanged);
  }, [activeId, signature]);
  useLayoutEffect(() => { measure(); });
  useEffect(() => {
    const element = viewport.current;
    if (!element) return;
    const wheel = (event: WheelEvent) => {
      const target = wheelTarget(element, event);
      if (target === null) return;
      event.preventDefault();
      element.scrollLeft = target;
    };
    const handleScroll = () => { trackVisible(); updateScroll(); };
    element.addEventListener("scroll", handleScroll);
    element.addEventListener("wheel", wheel, { passive: false });
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    observer?.observe(element);
    return () => {
      observer?.disconnect();
      element.removeEventListener("scroll", handleScroll);
      element.removeEventListener("wheel", wheel);
    };
  }, [measure, trackVisible, updateScroll]);

  const selectTab = (id: number) => {
    onSelect(id);
    if (id === activeId && viewport.current) revealActiveTab(viewport.current);
  };

  const page = (direction: -1 | 1) => {
    const element = viewport.current;
    if (!element) return;
    const { canLeft, canRight } = tabScrollState(element);
    if (!(direction === -1 ? canLeft : canRight)) return;
    element.scrollTo({
      left: pageTarget(element, direction),
      behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth",
    });
  };
  useEffect(() => {
    if (!context) return;
    menu.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
    const dismiss = (event: PointerEvent) => { if (!menu.current?.contains(event.target as Node)) setContext(null); };
    document.addEventListener("pointerdown", dismiss);
    return () => document.removeEventListener("pointerdown", dismiss);
  }, [context]);
  const contextTab = tabs.find(tab => tab.id === context?.id);
  const canRenameContextTab = contextTab !== undefined && isTerminalTab(contextTab);
  const contextColor = normalizeTabColor(contextTab?.color);
  const theme = themeOf(vars.bgTab);
  const contextMenuHeight = 140 + (canRenameContextTab ? 64 + (contextTab.customTitle === undefined ? 0 : 32) + (colorExpanded ? 146 : 0) : 0);
  const chooseColor = (id: number, color: string | undefined) => {
    onColor(id, color);
    setContext(null);
    document.getElementById(`tab-${id}`)?.focus();
  };
  const startRename = (tab: TerminalTab) => {
    if (!isTerminalTab(tab)) return;
    setContext(null);
    setRenamingId(tab.id);
  };
  const finishRename = (tab: TerminalTab, value: string | null) => {
    if (value !== null) {
      // An unchanged name keeps the automatic (translated) title; typing the original name resets.
      const cleaned = cleanTabTitle(value);
      if (cleaned !== displayTitle(tab)) onRename(tab.id, cleaned === tab.title ? undefined : cleaned);
    }
    renameFocusId.current = tab.id;
    setRenamingId(null);
  };
  const tabTitle = (tab: TerminalTab, index: number) =>
    `${showNumbers ? `${index + 1}. ` : ""}${tab.dirty ? "● " : ""}${displayTitle(tab)}${tab.exited ? ` (${t("tab.exited")})` : ""}`;

  return <div className="tabbar">
    <div ref={viewport} className="tabs" role="tablist" aria-label={t("tabs.label")}>
      <div className={`tab tab-home ${activeId === 0 ? "active" : ""}`}><button type="button" role="tab" id="tab-home" aria-controls="home-panel" aria-selected={activeId === 0} onClick={() => selectTab(0)} title={t("tab.home")}><Icon name="home"/><span>{t("tab.home")}</span></button></div>
      {tabs.map((tab, index) => {
        const editing = renamingId === tab.id;
        const TabControl = editing ? "div" : "button";
        const colorStyle = tabColorStyle(tab.color, vars, tab.id === activeId);
        return <div key={tab.id} className={`tab ${tab.id === activeId ? "active" : ""} ${colorStyle ? "tab-colored" : ""}`}
            style={colorStyle as CSSProperties | undefined}
            onContextMenu={event => { event.preventDefault(); setColorExpanded(false); setContext({ id: tab.id, x: event.clientX, y: event.clientY }); }}
            onAuxClick={event => { if (event.button === 1) { event.preventDefault(); onClose(tab.id); } }}
            onMouseDown={event => { if (event.button === 1) event.preventDefault(); }}>
          <TabControl type={editing ? undefined : "button"} role="tab" id={`tab-${tab.id}`} aria-controls={`${isTerminalTab(tab) ? "terminal" : tab.kind}-${tab.id}`} aria-selected={tab.id === activeId} aria-label={editing ? tabTitle(tab, index) : undefined} onClick={editing ? undefined : () => selectTab(tab.id)} onDoubleClick={editing ? undefined : () => startRename(tab)} onKeyDown={event => { if (!editing && event.key === "F2" && isTerminalTab(tab)) { event.preventDefault(); event.stopPropagation(); startRename(tab); } }} onAuxClick={editing ? event => event.stopPropagation() : undefined} onMouseDown={editing ? event => event.stopPropagation() : undefined} title={tabTooltip(tab)}>
            {tabIcon(tab)}
            {isElevatedProfile(tab.profile) && <span className="elevated-indicator" role="img" title={t("tab.elevated")} aria-label={t("tab.elevated")}><Icon name="shield"/></span>}
            {tab.recording && <span className="record-indicator" aria-label={t("tab.recording")}>●</span>}
            {editing ? <InlineRename name={displayTitle(tab)} file={false} label={t("tab.renameLabel", { title: displayTitle(tab) })} onDone={value => finishRename(tab, value)}/> : <span className="tab-title">{tabTitle(tab, index)}</span>}
            {tab.logPath && !tab.exited && <span className="log-indicator" title={t("tab.logIndicator", { path: tab.logPath })} aria-label={t("tab.logIndicator", { path: tab.logPath })}>●</span>}
          </TabControl>
          {showClose && <button type="button" className="tab-close" aria-label={t("tab.closeNamed", { title: displayTitle(tab) })} title={t("menu.terminal.close")} onClick={() => onClose(tab.id)}>×</button>}
        </div>;
      })}
    </div>
    <div ref={navigation} className="tab-nav">
      {scroll.overflow && <>
        <button type="button" aria-label={t("tab.scrollLeft")} title={t("tab.scrollLeft")} aria-disabled={!scroll.canLeft} onClick={() => page(-1)}>{navigationIcon("M15 6l-6 6l6 6")}</button>
        <button type="button" aria-label={t("tab.scrollRight")} title={t("tab.scrollRight")} aria-disabled={!scroll.canRight} onClick={() => page(1)}>{navigationIcon("M9 6l6 6l-6 6")}</button>
      </>}
      {tabs.length > 1 && <MenuBar menus={[{
        id: "tab-list", label: t("tab.list"), mnemonic: 0,
        items: tabs.map((tab, index) => ({
          radio: true, checked: tab.id === activeId, hideCheck: true,
          icon: tabIcon(tab), label: tabTitle(tab, index), tooltip: tabTooltip(tab),
          action: `tab:${tab.id}`,
        })),
      }]} toolbarIcon={navigationIcon("M9 6h11M9 12h11M9 18h11M5 6v.01M5 12v.01M5 18v.01")} iconOnly focusChecked
        onAction={action => {
          const id = Number(action.slice("tab:".length));
          selectTab(id);
          if (id === activeId) document.querySelector<HTMLElement>(`#terminal-${id} .xterm-helper-textarea`)?.focus();
        }}/>}
    </div>
    <div className="new-tab"><button type="button" aria-label={t("tab.newLocal")} title={t("tab.newLocal")} onClick={() => onOpen("local")}>+</button>{profiles.length > 1 ? <MenuBar menus={[{ id: "shell", label: t("tab.chooseShell"), mnemonic: 0, items: profileMenuItems(profiles, "profiles", adminHint) }]} toolbarIcon={<span aria-hidden="true">▾</span>} iconOnly onOpen={onMenuOpen} onAction={action => { const profile = profileFromAction(action); if (profile) onOpen(profileKind(profile), undefined, profile); }}/>
      : hasWsl && <MenuBar menus={[{ id: "shell", label: t("tab.chooseShell"), mnemonic: 0, items: [{ label: t("menu.terminal.local"), action: "local" },{ label: "WSL", action: "wsl" }] }]} toolbarIcon={<span aria-hidden="true">▾</span>} iconOnly onOpen={onMenuOpen} onAction={action => onOpen(action === "wsl" ? "wsl" : "local")}/>}</div>
    {context && contextTab && <div ref={menu} role="menu" className="session-context tab-context" style={{ left: Math.max(0, Math.min(context.x, window.innerWidth - 240)), top: Math.max(0, Math.min(context.y, window.innerHeight - contextMenuHeight)) }} onKeyDown={event => {
      if (event.key === "Escape") { setContext(null); document.getElementById(`tab-${context.id}`)?.focus(); }
      if (event.key === "ArrowDown" || event.key === "ArrowUp") { event.preventDefault(); const buttons = Array.from(menu.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? []); const index = buttons.indexOf(document.activeElement as HTMLButtonElement); buttons[(index + (event.key === "ArrowDown" ? 1 : buttons.length - 1)) % buttons.length]?.focus(); }
    }}>{canRenameContextTab && <><button role="menuitem" aria-keyshortcuts="F2" onClick={() => startRename(contextTab)}>{t("tab.rename")}</button>{contextTab.customTitle !== undefined && <button role="menuitem" onClick={() => { onRename(contextTab.id, undefined); setContext(null); document.getElementById(`tab-${contextTab.id}`)?.focus(); }}>{t("tab.resetName")}</button>}
      <button type="button" role="menuitem" aria-haspopup="menu" aria-expanded={colorExpanded} onClick={() => setColorExpanded(!colorExpanded)}>{t("tab.color")}</button>
      {colorExpanded && <div role="menu" aria-label={t("tab.color")}><div className="tab-color-swatches">
        {TAB_PALETTE.map(color => <button key={color} type="button" role="menuitemradio" className="tab-color-swatch" aria-checked={contextColor === color} aria-label={t(`tab.color.${color}`)} title={t(`tab.color.${color}`)} style={{ background: resolveTabColor(color, theme) }} onClick={() => chooseColor(contextTab.id, color)} />)}
      </div>
      <button type="button" role="menuitem" onClick={() => colorPicker.current?.click()}>{t("tab.color.custom")}</button>
      <input type="color" hidden defaultValue={contextColor ? resolveTabColor(contextColor, theme) : "#58a6ff"} ref={input => {
        colorPicker.current = input;
        if (!input) return;
        // The native change event fires when the picker commits the colour.
        const commit = () => chooseColor(contextTab.id, normalizeTabColor(input.value));
        input.addEventListener("change", commit);
        return () => { input.removeEventListener("change", commit); colorPicker.current = null; };
      }} />
      <button type="button" role="menuitem" disabled={!contextColor} onClick={() => chooseColor(contextTab.id, undefined)}>{t("tab.color.reset")}</button></div>}</>}<button role="menuitem" disabled={!canRenameContextTab || contextTab.exited || contextTab.connected === false} onClick={() => { onLogToggle?.(context.id); setContext(null); }}>{contextTab.logPath ? t("menu.terminal.logStop") : t("menu.terminal.logStart")}</button><button role="menuitem" onClick={() => { onOpenLogFolder?.(); setContext(null); }}>{t("menu.terminal.logFolder")}</button><button role="menuitem" onClick={() => { onClose(context.id); setContext(null); }}>{t("menu.terminal.close")}</button></div>}
  </div>;
}
