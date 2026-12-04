import type { ReactNode } from "react";
import { useT } from "../i18n";
import { useModal } from "./useModal";

export type ToolPresentation = { variant: "page"; onClose?: never } | { variant?: "dialog"; onClose(): void };

interface FrameProps {
  className: string;
  titleId: string;
  children: ReactNode;
}

export function ToolFrame({ variant, onClose, className, titleId, children }: FrameProps & ToolPresentation) {
  if (variant === "page") return <section className={`tool-page ${className}`} aria-labelledby={titleId}>{children}</section>;
  return <ModalToolFrame className={className} titleId={titleId} onClose={onClose}>{children}</ModalToolFrame>;
}

function ModalToolFrame({ className, titleId, children, onClose }: FrameProps & { onClose(): void }) {
  const t = useT();
  const dialog = useModal();
  return <dialog ref={dialog} className={`ssh-dialog ${className}`} aria-modal="true" aria-labelledby={titleId} onCancel={event => { event.preventDefault(); onClose(); }}>
    {children}
    <div className="dialog-actions"><button onClick={onClose}>{t("common.close")}</button></div>
  </dialog>;
}
