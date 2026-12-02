import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { buildAppstreamData } from "./appstream-data.mjs";
import { DEFAULT_HOST, displayCommand, run, sshArgs, UsageError } from "./publish-release.mjs";

const USAGE = "Aufruf: npm run publish-appstream -- --dist test|stable [--host <ssh-alias>] [--dry-run]";

function parseArgs(argv) {
  const options = { host: DEFAULT_HOST, dryRun: false };
  for (let i = 0; i < argv.length; i++) {
    const [arg, inline] = argv[i].split(/=(.*)/s);
    if (arg === "--help" || arg === "-h") return { help: true };
    if (arg === "--dry-run" && inline === undefined) options.dryRun = true;
    else if (arg === "--dist" || arg === "--host") {
      const value = inline ?? argv[++i];
      if (!value || value.startsWith("--")) throw new UsageError(`${arg} braucht einen Wert`);
      options[arg.slice(2)] = value;
    } else throw new UsageError(`Unbekannte Option: ${argv[i]}`);
  }
  if (!["test", "stable"].includes(options.dist)) throw new UsageError("--dist test oder --dist stable angeben");
  return options;
}

async function main() {
  const { dist, host, dryRun, help } = parseArgs(process.argv.slice(2));
  if (help) {
    console.log(USAGE);
    return 0;
  }
  const mediaArgs = sshArgs(host, "media werkterm");
  const appstreamArgs = sshArgs(host, `appstream werkterm ${dist}`);
  const out = mkdtempSync(join(tmpdir(), "werkterm-appstream-"));
  const cleanup = () => rmSync(out, { recursive: true, force: true });
  const onSignal = code => () => {
    try {
      cleanup();
    } finally {
      process.exit(code);
    }
  };
  const onInterrupt = onSignal(130);
  const onTerminate = onSignal(143);
  process.once("SIGINT", onInterrupt);
  process.once("SIGTERM", onTerminate);
  try {
    console.log(`AppStream-Daten für ${dist} erstellen${dryRun ? " (Probelauf)" : ""}`);
    const { appstreamPath, mediaPath } = buildAppstreamData({ dist, out });
    const uploads = [[mediaArgs, mediaPath], [appstreamArgs, appstreamPath]];
    let mediaUploaded = false;
    for (const [args, inputPath] of uploads) {
      if (!inputPath) continue;
      console.log(`  ${displayCommand("ssh", args, inputPath)}`);
      if (dryRun) continue;
      const { code, error } = await run("ssh", args, { inputPath });
      if (code !== 0) {
        console.error(`Abbruch: ${error ? `ssh nicht ausführbar: ${error.message}` : `ssh "${args[2]}" endete mit Exit ${code}`}`);
        if (mediaUploaded) console.error("Die Screenshots wurden bereits hochgeladen.");
        return code;
      }
      mediaUploaded = args === mediaArgs;
    }
    console.log(dryRun ? "Probelauf beendet, nichts veröffentlicht" : `AppStream-Daten für ${dist} veröffentlicht`);
    return 0;
  } finally {
    process.off("SIGINT", onInterrupt);
    process.off("SIGTERM", onTerminate);
    cleanup();
  }
}

if (process.argv[1] && resolve(process.argv[1]) === import.meta.filename) {
  main().then(code => {
    process.exitCode = code;
  }).catch(error => {
    if (error instanceof UsageError) {
      console.error(`${error.message}\n${USAGE}`);
      process.exitCode = 2;
    } else {
      console.error(`Abbruch: ${error.message}`);
      process.exitCode = 1;
    }
  });
}
