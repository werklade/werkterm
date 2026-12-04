import type { ReactNode } from "react";
import { useT } from "../i18n";
import { useModal } from "./useModal";

export type ToolPresentation = { variant: "page"; onClose?: never; relocate?: { destination: "tab" | "window"; run(): void } } | { variant?: "dialog"; relocate?: never; onClose(): void };

interface FrameProps {
  className: string;
  titleId: string;
  title: string;
  children: ReactNode;
}

export function ToolFrame({ variant, onClose, relocate, className, titleId, title, children }: FrameProps & ToolPresentation) {
  const t = useT();
  if (variant === "page") {
    const action = relocate && t(relocate.destination === "window" ? "tool.openWindow" : "tool.openTab");
    return <section className={`tool-page ${className}`} aria-labelledby={titleId}>
      <header className="tool-page-header">
        <h2 id={titleId}>{title}</h2>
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
  return <ModalToolFrame className={className} titleId={titleId} title={title} onClose={onClose}>{children}</ModalToolFrame>;
}

function ModalToolFrame({ className, titleId, title, children, onClose }: FrameProps & { onClose(): void }) {
  const t = useT();
  const dialog = useModal();
  return <dialog ref={dialog} className={`ssh-dialog ${className}`} aria-modal="true" aria-labelledby={titleId} onCancel={event => { event.preventDefault(); onClose(); }}>
    <h2 id={titleId}>{title}</h2>
    {children}
    <div className="dialog-actions"><button onClick={onClose}>{t("common.close")}</button></div>
  </dialog>;
}
