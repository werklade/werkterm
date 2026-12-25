import type { HostKeyDecision, SshPrompt } from "../lib/ssh";
import { useT } from "../i18n";
import { useModal } from "./useModal";

interface Props {
  prompt: Extract<SshPrompt, { type: "hostKey" }>;
  onAnswer: (decision: HostKeyDecision) => void;
}

export function HostKeyDialog({ prompt, onAnswer }: Props) {
  const t = useT();
  const dialog = useModal();
  if (prompt.stored.length) {
    return <dialog ref={dialog} className="ssh-dialog" aria-modal="true" aria-labelledby="hostkey-title" aria-describedby="hostkey-warning"
      onCancel={event => { event.preventDefault(); onAnswer("reject"); }}>
      <h2 id="hostkey-title">{t("hostKey.changed", { host: prompt.host, port: prompt.port })}</h2>
      <p id="hostkey-warning" className="hostkey-warning">{t("hostKey.warning")}</p>
      {prompt.stored.map(key => <div key={key.line}>
        <p>{t("hostKey.stored", { type: key.keyType, line: key.line })}</p>
        <code className="hostkey-fingerprint" tabIndex={0}>{key.fingerprint}</code>
      </div>)}
      <p>{t("hostKey.new", { type: prompt.keyType })}</p>
      <code className="hostkey-fingerprint" tabIndex={0}>{prompt.fingerprint}</code>
      <p><strong>{t("hostKey.replace")}</strong> — {t("hostKey.replaceHint")}</p>
      <p><strong>{t("hostKey.add")}</strong> — {t("hostKey.addHint")}</p>
      <div className="dialog-actions">
        <button type="button" data-autofocus onClick={() => onAnswer("reject")}>{t("common.cancel")}</button>
        <button type="button" onClick={() => onAnswer("replace")}>{t("hostKey.replace")}</button>
        <button type="button" onClick={() => onAnswer("add")}>{t("hostKey.add")}</button>
      </div>
    </dialog>;
  }
  return <dialog ref={dialog} className="ssh-dialog" role="dialog" aria-modal="true" aria-labelledby="hostkey-title" onCancel={event => { event.preventDefault(); onAnswer("reject"); }}>
    <form onSubmit={event => { event.preventDefault(); onAnswer("accept"); }}>
      <h2 id="hostkey-title">{t("hostKey.title", { host: prompt.host, port: prompt.port })}</h2>
      <p>{t("hostKey.keyType", { type: prompt.keyType })}</p>
      <p>{t("hostKey.fingerprint")}</p>
      <code className="hostkey-fingerprint" tabIndex={0}>{prompt.fingerprint}</code>
      <div className="dialog-actions">
        <button type="submit" autoFocus>{t("hostKey.trust")}</button>
        <button type="button" onClick={() => onAnswer("reject")}>{t("common.cancel")}</button>
      </div>
    </form>
  </dialog>;
}
