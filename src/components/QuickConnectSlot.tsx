import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useT } from "../i18n";
import { clampQuickConnect, QUICK_CONNECT_MIN_WIDTH } from "../lib/browserWidths";
import { ResizeGrip } from "./ResizeGrip";

interface Props {
  sidebarWidth: number;
  width: number | null;
  reverse: boolean;
  onWidthChange(width: number | null): void;
  children: ReactNode;
}

export function QuickConnectSlot({ sidebarWidth, width, reverse, onWidthChange, children }: Props) {
  const t = useT();
  const slot = useRef<HTMLDivElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const [pixelWidth, setPixelWidth] = useState(sidebarWidth);
  const [menu, setMenu] = useState<{ x: number; y: number; grip: HTMLDivElement } | null>(null);
  // Track the window width so the grip's maximum follows a larger window even when no width changes.
  const [windowWidth, setWindowWidth] = useState(() => window.innerWidth);
  useEffect(() => {
    const resize = () => setWindowWidth(window.innerWidth);
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  }, []);
  const max = clampQuickConnect(Infinity, windowWidth);

  useLayoutEffect(() => {
    if (slot.current) setPixelWidth(slot.current.getBoundingClientRect().width);
  }, [sidebarWidth, width]);

  useLayoutEffect(() => {
    const element = menuRef.current;
    if (!menu || !element) return;
    const rect = element.getBoundingClientRect();
    element.style.left = `${Math.max(0, Math.min(menu.x, window.innerWidth - rect.width))}px`;
    element.style.top = `${Math.max(0, Math.min(menu.y, window.innerHeight - rect.height))}px`;
    (element.querySelector<HTMLButtonElement>("button:not(:disabled)") ?? element).focus();
  }, [menu]);

  useEffect(() => {
    if (!menu) return;
    const dismiss = (event: PointerEvent) => { if (!menuRef.current?.contains(event.target as Node)) setMenu(null); };
    window.addEventListener("pointerdown", dismiss);
    return () => window.removeEventListener("pointerdown", dismiss);
  }, [menu]);

  const reset = () => onWidthChange(null);
  const closeMenu = () => { setMenu(null); menu?.grip.focus(); };

  return <div ref={slot} className="quick-connect-slot" style={{ width: width === null ? `calc(var(--sidebar-icon-width) + ${sidebarWidth}px)` : `${width}px` }}>
    {children}
    <ResizeGrip className="quick-connect-resize" reverse={reverse} label={t("quick.resize")} value={width ?? pixelWidth}
      measure={() => slot.current?.getBoundingClientRect().width ?? width ?? pixelWidth} min={QUICK_CONNECT_MIN_WIDTH} max={max}
      onResize={w => onWidthChange(clampQuickConnect(w, window.innerWidth))} onAuto={reset} onContextMenu={(x, y, grip) => setMenu({ x, y, grip })} />
    {menu && <div ref={menuRef} className="quick-connect-menu" role="menu" aria-label={t("quick.resize")} tabIndex={-1}
      onKeyDown={event => { if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); closeMenu(); } }}
      onBlur={event => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setMenu(null); }}>
      <button type="button" role="menuitem" disabled={width === null} onClick={() => { reset(); closeMenu(); }}>{t("quick.resetWidth")}</button>
    </div>}
  </div>;
}
