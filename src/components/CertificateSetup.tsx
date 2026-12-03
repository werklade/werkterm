import { useId, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { errorText } from "../lib/backendError";
import { useT, type TextKey } from "../i18n";
import "./CertificateTool.css";

/** Folder picker for the main folder; null when the user cancels. */
export async function chooseCertFolder(title: string, defaultPath?: string): Promise<string | null> {
  const path = await open({ directory: true, multiple: false, title, defaultPath: defaultPath || undefined });
  return typeof path === "string" ? path : null;
}

const guideKeys: TextKey[] = ["cert.guide.folders", "cert.guide.certificates", "cert.guide.overview", "cert.guide.own"];

/** Short explanation of the main folder layout; shown in the first setup and on demand in the overview. */
export function CertGuide({ id }: { id?: string }) {
  const t = useT();
  return <div id={id} className="cert-notice cert-notice-info cert-guide" role="note" aria-label={t("cert.guide.label")}>
    {guideKeys.map(key => <p key={key}>{t(key)}</p>)}
  </div>;
}

/** Shown in Übersicht and Antrag as long as no main folder is set. */
export function CertSetupPanel({ onChosen }: { onChosen(path: string): void }) {
  const t = useT();
  const headingId = useId();
  const [error, setError] = useState("");
  const choose = async () => {
    setError("");
    try {
      const path = await chooseCertFolder(t("cert.setup.dialogTitle"));
      if (path) onChosen(path);
    } catch (reason: unknown) { setError(errorText(reason)); }
  };
  return <section className="cert-block cert-setup" aria-labelledby={headingId}>
    <h3 id={headingId}>{t("cert.setup.heading")}</h3>
    <CertGuide />
    <div className="cert-row"><button type="button" className="cert-primary" onClick={() => void choose()}>{t("cert.setup.choose")}</button></div>
    {error && <p className="cert-notice cert-notice-bad" role="alert">{error}</p>}
  </section>;
}
