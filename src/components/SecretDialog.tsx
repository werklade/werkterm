import { usePasswordInput } from "../lib/passwordInput";
import { PasswordField } from "./PasswordField";
import type { SshPrompt } from "../lib/ssh";
import { useT } from "../i18n";
import { useModal } from "./useModal";

interface Props {
  prompt: Extract<SshPrompt, { type: "secret" }>;
  title?: string;
  onAnswer: (secret: string | null) => void;
}

export function SecretDialog({ prompt, onAnswer, title }: Props) {
  const t = useT();
  const dialog = useModal();
  const secret = usePasswordInput();
  const cancel = () => { secret.reset(); onAnswer(null); };
  const labelKeys = { username: "secret.label.username", password: "secret.label.password", passphrase: "secret.label.passphrase" } as const;
  const label = title ?? t(labelKeys[prompt.kind], { label: prompt.label });
  return <dialog ref={dialog} className="ssh-dialog" role="dialog" aria-modal="true" aria-labelledby="secret-title" aria-describedby={prompt.notice ? "secret-notice" : undefined} onCancel={event => { event.preventDefault(); cancel(); }}>
    <form autoComplete="off" onSubmit={event => {
      event.preventDefault();
      const value = secret.value;
      secret.reset();
      if (dialog.current) {
        const input = dialog.current.querySelector("input");
        if (input) input.value = "";
      }
      onAnswer(value);
    }}>
      <h2 id="secret-title">{label}</h2>
      {prompt.notice && <p id="secret-notice" className="secret-notice">{t(`secret.keyFile.${prompt.notice.reason}`, { path: prompt.notice.path })}</p>}
      {prompt.kind === "username" ? <input autoFocus required autoComplete="off" aria-label={label} value={secret.value} onChange={event => secret.change(event.target.value)} /> : <PasswordField autoFocus autoComplete="off" aria-label={label} value={secret.value} visible={secret.visible} onToggle={secret.toggle} onChange={event => secret.change(event.target.value)} />}
      <div className="dialog-actions">
        <button type="submit">{t("common.ok")}</button>
        <button type="button" onClick={cancel}>{t("common.cancel")}</button>
      </div>
    </form>
  </dialog>;
}
