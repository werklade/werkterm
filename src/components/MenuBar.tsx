import { useEffect, useId, useRef, useState } from "react";
import { allowMenuMnemonic, menuMove, shortcutAction } from "../lib/menu";
import { useT } from "../i18n";
export interface MenuItem { heading?: boolean; radio?: boolean; icon?: React.ReactNode; label: string; action: string; shortcut?: string; disabled?: boolean; tooltip?: string; checked?: boolean; separator?: boolean; inlineCheck?: boolean; hideCheck?: boolean }
/** `id` is language independent (lookups, React keys); `label` is the translated name. */
export interface AppMenu { id: string; label: string; mnemonic: number; items: MenuItem[] }
export function MenuBar({ menus, onAction, onOpen, toolbarIcon, iconOnly = false, focusChecked = false }: { menus: AppMenu[]; onAction(action: string): void; /** Called when a menu opens from the closed state (not when moving between menus). */ onOpen?(): void; toolbarIcon?: React.ReactNode; iconOnly?: boolean; focusChecked?: boolean }) {
  const t = useT();
  const menuId = useId();
  const root = useRef<HTMLElement>(null);
  const previous = useRef<HTMLElement | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const [item, setItem] = useState(-1);
  const [top, setTop] = useState(0);
  const itemCount = open === null ? 0 : (menus[open]?.items.length ?? 0);
  const previousMenu = useRef({ open, itemCount });
  const close = (restore: boolean) => { setOpen(null); setItem(-1); if (restore) (focusChecked ? root.current?.querySelector<HTMLElement>(`[data-top="${top}"]`) : previous.current)?.focus(); };
  const show = (index: number, last = false) => {
    if (open === null) onOpen?.();
    if (open === null && !root.current?.contains(document.activeElement)) previous.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const entries = menus[index].items;
    const checked = focusChecked && open === null
      ? entries.findIndex(entry => entry.radio && entry.checked && !entry.disabled)
      : -1;
    setTop(index); setOpen(index); setItem(checked >= 0 ? checked : menuMove(-1, last ? "End" : "Home", entries.map(entry => !!entry.disabled || !!entry.separator || !!entry.heading)));
  };
  useEffect(() => {
    if (open !== null) root.current?.querySelector<HTMLElement>(`[data-entry="${open}-${item}"]`)?.focus();
  }, [open, item]);
  useEffect(() => {
    const previous = previousMenu.current;
    previousMenu.current = { open, itemCount };
    if (open === null || open !== previous.open || itemCount >= previous.itemCount) return;
    if (itemCount === 0) { close(true); return; }
    // React keeps the focused entry by key; follow it to its new index instead of focusing its old one.
    const focused = document.activeElement?.closest<HTMLElement>(`[data-entry^="${open}-"]:not([aria-disabled="true"])`);
    if (focused && root.current?.contains(focused)) { setItem(Number(focused.dataset.entry?.split("-")[1])); return; }
    const next = Math.min(item, itemCount - 1);
    const entry = root.current?.querySelector<HTMLElement>(`[data-entry="${open}-${next}"]:not([aria-disabled="true"])`);
    const fallback = root.current?.querySelectorAll<HTMLElement>(`[data-entry^="${open}-"]:not([aria-disabled="true"])`);
    const target = entry ?? (fallback && fallback[fallback.length - 1]);
    if (target) target.focus();
    else close(true);
  }, [open, itemCount]);
  useEffect(() => {
    const outside = (e: PointerEvent) => { if (!root.current?.contains(e.target as Node)) close(false); };
    const key = (e: KeyboardEvent) => {
      if (toolbarIcon || document.querySelector("dialog[open]")) return;
      // Typing a new name (tab or file browser entry) must not trigger menus or shortcuts such as Ctrl+Shift+W.
      if (e.target instanceof Element && e.target.closest(".browser-rename")) return;
      if (e.key === "F10" && !e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
        e.preventDefault(); e.stopPropagation();
        previous.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        setOpen(null); setTop(0); root.current?.querySelector<HTMLElement>('[data-top="0"]')?.focus(); return;
      }
      if (allowMenuMnemonic(e, !!(e.target instanceof Element && e.target.closest(".terminal-panel, .editor-view, .cm-editor")))) {
        const index = menus.findIndex(menu => menu.label[menu.mnemonic].toLowerCase() === e.key.toLowerCase());
        if (index >= 0) { e.preventDefault(); e.stopPropagation(); show(index); return; }
      }
      const action = shortcutAction(e, !!(e.target instanceof Element && e.target.closest(".terminal-panel")));
      if (action) { e.preventDefault(); e.stopPropagation(); if (!e.repeat) { close(false); onAction(action); } }
    };
    document.addEventListener("pointerdown", outside); document.addEventListener("keydown", key, true);
    return () => { document.removeEventListener("pointerdown", outside); document.removeEventListener("keydown", key, true); };
  });
  return <nav ref={root} className={toolbarIcon ? "toolbar-menu" : "menubar"} role="menubar" aria-label={toolbarIcon ? t("menubar.tools") : t("menubar.main")} onBlur={e => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) close(false); }} onKeyDown={e => {
    const index = open ?? top;
    if (["ArrowLeft", "ArrowRight"].includes(e.key)) {
      e.preventDefault();
      if (open !== null && menus.length === 1) return;
      const next = menuMove(index, e.key, menus.map(() => false));
      if (open !== null) show(next); else { setTop(next); root.current?.querySelector<HTMLElement>(`[data-top="${next}"]`)?.focus(); }
    } else if (["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) {
      e.preventDefault(); if (open === null) show(index, e.key === "ArrowUp"); else setItem(menuMove(item, e.key, menus[index].items.map(entry => !!entry.disabled || !!entry.separator || !!entry.heading)));
    } else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); close(true); }
    else if (e.key === "Tab") close(false);
  }}>{menus.map((menu, index) => <div className="menu-root" key={menu.id}>
    <button className={iconOnly ? "menu-icon-button" : toolbarIcon ? "toolbar-button" : undefined} aria-label={iconOnly ? menu.label : undefined} role="menuitem" data-top={index} tabIndex={top === index ? 0 : -1} aria-haspopup="menu" aria-expanded={open === index} aria-controls={`${menuId}-menu-${index}`} title={menu.label} onFocus={() => setTop(index)} onClick={() => open === index ? close(true) : show(index)}>{toolbarIcon}{iconOnly ? null : toolbarIcon ? <span>{menu.label}</span> : <>{menu.label.slice(0, menu.mnemonic)}<u>{menu.label[menu.mnemonic]}</u>{menu.label.slice(menu.mnemonic + 1)}</>}</button>
    {open === index && <div id={`${menuId}-menu-${index}`} className="app-menu" role="menu" aria-label={menu.label}>{menu.items.map((entry, i) => entry.separator ? <hr key={entry.action} role="separator" /> : entry.heading ? <div key={entry.action} className="menu-heading" role="presentation">{entry.label}</div> : <button key={entry.action} data-entry={`${index}-${i}`} tabIndex={-1} role={entry.radio ? "menuitemradio" : entry.checked === undefined ? "menuitem" : "menuitemcheckbox"} aria-checked={entry.checked} aria-disabled={entry.disabled || undefined} title={entry.tooltip} onFocus={() => setItem(i)} onClick={() => { if (entry.disabled) return; close(true); onAction(entry.action); }}><span>{entry.icon}{entry.hideCheck || entry.checked === undefined || (entry.inlineCheck && !entry.checked) ? "" : entry.checked ? "✓ " : "　"}{entry.hideCheck ? <span className="menu-item-label">{entry.label}</span> : entry.label}</span><kbd>{entry.shortcut}</kbd></button>)}</div>}
  </div>)}</nav>;
}
