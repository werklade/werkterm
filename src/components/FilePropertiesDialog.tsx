import { useId, type ReactNode } from "react";
import { currentLocale, useT } from "../i18n";
import type { DirEntry } from "../lib/fs";
import { modeToRwx, octal } from "../lib/permissions";
import { useModal } from "./useModal";

export function FilePropertiesDialog({ entry, path, windowsPaths, onClose }: { entry: DirEntry; path: string; windowsPaths: boolean; onClose: () => void }) {
  const t = useT();
  const dialog = useModal();
  const titleId = useId();
  const directory = entry.kind === "dir" || (entry.kind === "symlink" && entry.targetIsDir);
  const fields: [string, ReactNode][] = [
    [t("browser.column.name"), entry.name],
    [t("browser.properties.path"), path],
    [t("browser.properties.type"), t(`browser.properties.kind.${entry.kind === "other" ? "special" : entry.kind}`)],
    [t("browser.column.size"), directory ? "—" : t("browser.properties.bytes", { size: entry.size.toLocaleString(currentLocale()) })],
  ];
  if (!windowsPaths) {
    const owner = entry.user ?? entry.uid;
    const group = entry.group ?? entry.gid;
    if (owner != null) fields.push([t("permissions.who.owner"), owner]);
    if (group != null) fields.push([t("permissions.who.group"), group]);
    if (entry.permissions != null) fields.push([t("permissions.colPermission"), <code>{octal(entry.permissions)} ({modeToRwx(entry.permissions)})</code>]);
  }
  fields.push([t("browser.column.modified"), entry.modified == null ? "—" : new Date(entry.modified * 1000).toLocaleString(currentLocale())]);
  return <dialog ref={dialog} className="ssh-dialog file-properties-dialog" aria-labelledby={titleId} onCancel={event => { event.preventDefault(); onClose(); }}>
    <h2 id={titleId}>{t("browser.action.properties")}</h2>
    <dl>{fields.map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}</dl>
    <div className="dialog-actions"><button type="button" data-autofocus onClick={onClose}>{t("common.close")}</button></div>
  </dialog>;
}
