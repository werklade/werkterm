import { useT } from "../i18n";

/** Status bar button: compact mode hides the menu bar and toolbar, so it needs a visible way back (issue #107). */
export function LeaveCompactButton({ compact, onAction }: { compact: boolean; onAction(action: string): void }) {
  const t = useT();
  return compact ? <button type="button" className="leave-compact" title={t("app.footer.leaveCompactHint")} onClick={() => onAction("compact")}>{t("app.footer.leaveCompact")}</button> : null;
}
