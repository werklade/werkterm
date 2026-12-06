import type { NpmPromptChannel } from "../../lib/npm";
import type { InstallMaterialLoader } from "../../lib/renewalInstall";
import type { CertOrgProfile } from "../../lib/settings";
import type { RenewalAction } from "./RenewalActions";
import { RenewalDialog } from "./RenewalDialog";
import { RenewalDiscardDialog, ServerOnlyDiscardDialog } from "./RenewalDiscardDialog";
import { RenewalImportDialog } from "./RenewalImportDialog";
import { RenewalInstallDialog } from "./RenewalInstallDialog";

export interface RenewalContext {
  /** Main folder of the local certificate store. */
  folder: string;
  profiles: readonly CertOrgProfile[];
  promptChannel: NpmPromptChannel;
  onCopy(value: string): Promise<boolean>;
  /** Reads the imported certificate and chain of a local record; without it the install action is not offered. */
  loadInstallMaterial?: InstallMaterialLoader;
  /**
   * Data changed: "server" after a server preparation (key and CSR on the server, rescan needed),
   * "local" when only the local store changed (local preparation, import, discard).
   */
  onChanged(scope: "server" | "local"): void;
}

/** The dialog for one renewal action; the caller owns which action is open. */
export function RenewalHost({ action, context, onClose }: { action: RenewalAction | null; context: RenewalContext; onClose(): void }) {
  if (!action) return null;
  if (action.kind === "prepare") {
    return <RenewalDialog server={action.server} cert={action.cert} name={action.name} promptChannel={context.promptChannel}
      storeBase={context.folder} profiles={context.profiles} onCopy={context.onCopy} onChanged={context.onChanged} onClose={onClose} />;
  }
  if (action.kind === "install") {
    if (!context.loadInstallMaterial) return null;
    return <RenewalInstallDialog server={action.server} cert={action.cert} name={action.name} source={action.source}
      loadMaterial={context.loadInstallMaterial} promptChannel={context.promptChannel} onCopy={context.onCopy}
      onChanged={() => context.onChanged("server")} onClose={onClose} />;
  }
  const localChanged = () => context.onChanged("local");
  if (action.kind === "import") return <RenewalImportDialog entry={action.entry} onChanged={localChanged} onClose={onClose} />;
  if (!action.entry) {
    return action.serverOnly ? <ServerOnlyDiscardDialog info={action.serverOnly} live={action.live} onCopy={context.onCopy} onClose={onClose} /> : null;
  }
  return <RenewalDiscardDialog entry={action.entry} remote={action.remote} live={action.live} baseDir={context.folder} onCopy={context.onCopy}
    onChanged={localChanged} onClose={onClose} />;
}
