import { useId, type ReactNode } from "react";
import { useT } from "../i18n";

export interface ToolPresentation { relocate?: { destination: "tab" | "window"; run(): void } }

interface FrameProps {
  className?: string;
  title: string;
  children: ReactNode;
}

export function ToolFrame({ relocate, className, title, children }: FrameProps & ToolPresentation) {
  const t = useT();
  const titleId = useId();
  const action = relocate && t(relocate.destination === "window" ? "tool.openWindow" : "tool.openTab");
  return <section className={className ? `tool-page ${className}` : "tool-page"} aria-labelledby={titleId}>
    <header className="tool-page-header">
      <h2 id={titleId} tabIndex={-1}>{title}</h2>
      {relocate && <button type="button" onClick={relocate.run} title={action} aria-label={action}>
        <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" aria-hidden="true">
          {relocate.destination === "window" ? <path d="M7 3H3v10h10V9M9 3h4v4M13 3 7 9" />
            : <path d="M3 5h4l2 2h4v6H3zM12 2 9 5m0-3v3h3" />}
        </svg>
        {relocate.destination === "tab" && action}
      </button>}
    </header>
    {children}
  </section>;
}
