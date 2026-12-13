import { useRef, type PointerEvent } from "react";
interface Props {
  label: string;
  reverse?: boolean;
  value: number;
  min: number;
  measure?(): number;
  max?: number;
  onResize(value: number): void;
  onAuto(): void;
  className?: string;
  onContextMenu?(x: number, y: number, grip: HTMLDivElement): void;
}
export function ResizeGrip({ reverse = false, label, value, min, max, measure, onResize, onAuto, className = "", onContextMenu }: Props) {
  const drag = useRef<{ x: number; value: number } | null>(null);
  const update = (next: number) => onResize(Math.max(min, Math.min(max ?? Infinity, next)));
  const finish = (event: PointerEvent<HTMLDivElement>) => {
    drag.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
  };
  return <div className={"resize-grip " + className} role="separator" aria-label={label}
    aria-orientation="vertical" aria-valuenow={Math.round(value)} aria-valuemin={min}
    aria-valuemax={max === undefined ? undefined : Math.round(max)} tabIndex={0}
    onPointerDown={event => { if (event.button !== 0) return; event.preventDefault(); event.stopPropagation(); event.currentTarget.focus(); drag.current = { x: event.clientX, value: measure?.() ?? value }; event.currentTarget.setPointerCapture(event.pointerId); }}
    onPointerMove={event => { if (drag.current) update(drag.current.value + (event.clientX - drag.current.x) * (reverse ? -1 : 1)); }}
    onPointerUp={finish} onPointerCancel={finish} onLostPointerCapture={() => { drag.current = null; }}
    onClick={event => event.stopPropagation()}
    onDoubleClick={event => { event.preventDefault(); event.stopPropagation(); onAuto(); }}
    onContextMenu={onContextMenu && (event => {
      event.preventDefault();
      // Context-menu key or Shift+F10: no pointer position, so the menu opens below the grip.
      const rect = event.clientX === 0 && event.clientY === 0 ? event.currentTarget.getBoundingClientRect() : null;
      onContextMenu(rect ? rect.left : event.clientX, rect ? rect.bottom : event.clientY, event.currentTarget);
    })}
    onKeyDown={event => {
      if (event.key === "ArrowLeft" || event.key === "ArrowRight") { event.preventDefault(); update((measure?.() ?? value) + (event.key === "ArrowRight" ? 10 : -10) * (reverse ? -1 : 1)); }
      if (event.key === "Home") { event.preventDefault(); onAuto(); }
    }} />;
}
