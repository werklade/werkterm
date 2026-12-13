# Release von Werkterm

Die CI baut und prüft die Pakete, veröffentlicht aber nichts. Veröffentlicht wird vom Veröffentlichungsrechner per SSH
über den Forced Command `werklade-publish` (Protokoll: internes Betriebshandbuch, privates Repo `werklade/packages`).
Den GitHub-Release legt der Veröffentlichende per `gh` an (Abschnitt 4).

| Schritt | Wo | Was |
|---|---|---|
| 1 | Entwicklungs-PC | Version erhöhen, CHANGELOG, Commit, Tag |
| 2 | GitHub Actions | Workflow `Release build` (`.github/workflows/release.yml`) baut und bündelt |
| 3 | Veröffentlichungsrechner | Artefakt `werkterm-<version>` prüfen |
| 4 | Veröffentlichungsrechner | Release per `gh` anlegen |
| 5 | Veröffentlichungsrechner | `npm run publish-pkg`: Testbuilds nach `test`, stabile Versionen (x.y.0) direkt nach `stable` |

## Voraussetzungen

- Repository-Secrets (Settings > Secrets and variables > Actions):
  - `TAURI_SIGNING_PRIVATE_KEY`: privater Updater-Schlüssel (Inhalt der Schlüsseldatei). Ohne ihn bricht der
    Build ab, weil keine `.sig` entstehen.
  - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: Passwort dazu (leer lassen, wenn der Schlüssel keines hat).
  - Der öffentliche Schlüssel steht in `src-tauri/tauri.conf.json` unter `plugins.updater.pubkey`.
- Veröffentlichungsrechner: Node.js 22 oder neuer, OpenSSH-Client (`ssh`), GitHub CLI (`gh`, angemeldet),
  Repo-Klon mit `npm ci`.
- SSH-Alias in `~/.ssh/config` (Windows: `%USERPROFILE%\.ssh\config`). Host, Adresse und Schlüssel stehen nur
  dort, nie im Repo. Beispiel mit Platzhaltern:

  ```
  Host werklade-pkg
      HostName <PKG_HOST>
      User <PKG_USER>
      IdentityFile ~/.ssh/werklade-deploy
      IdentitiesOnly yes
  ```

  Den Schlüssel und die Zeile in `authorized_keys` beschreibt das interne Betriebshandbuch
  (privates Repo `werklade/packages`). Ein anderer Alias geht mit `--host <alias>`.
- Optional `ssh-agent`, damit die Passphrase nur einmal abgefragt wird (sonst fragt `ssh` bei jedem der bis zu
  vier Aufrufe):

  ```powershell
  # PowerShell als Administrator, einmalig: Dienst auf manuellen Start stellen
  Get-Service ssh-agent | Set-Service -StartupType Manual
  # PowerShell als Nutzer
  Start-Service ssh-agent
  ssh-add $HOME\.ssh\werklade-deploy
  ```

## 1. Version erhöhen

Die Version (SemVer `MAJOR.MINOR.PATCH`, ohne Buchstaben-Suffix und ohne führende Nullen) steht in drei Dateien
und muss überall gleich sein:

- `package.json` (`version`)
- `src-tauri/Cargo.toml` (`[package] version`)
- `src-tauri/tauri.conf.json` (`version`)

`cargo` passt `src-tauri/Cargo.lock` beim nächsten Build an. In `CHANGELOG.md` den Abschnitt `## [Unreleased]`
in `## [<version>] – <JJJJ-MM-TT>` umbenennen und darüber einen leeren `## [Unreleased]` anlegen. Dieser Abschnitt
wird Text der Update-Meldung (`notes` in `latest.json`, höchstens 20000 Zeichen) und des GitHub-Release.

In `src-tauri/linux/de.werklade.werkterm.metainfo.xml` (AppStream-Metadaten im .deb) oben in `<releases>` einen
neuen Eintrag ergänzen; ältere Einträge bleiben stehen. Während der Entwicklung (nur `[Unreleased]` im
CHANGELOG): `<release version="<version>" date="<JJJJ-MM-TT>" type="development"/>`. Beim Release, wenn der
CHANGELOG-Abschnitt `## [<version>] – <JJJJ-MM-TT>` entsteht: `type` entfernen und dasselbe Datum setzen.
`npm test` (`scripts/metainfo.test.mjs`) schlägt fehl, solange der oberste Eintrag nicht der Version entspricht,
und ebenso, wenn Datum und `type` nicht zum CHANGELOG passen.

```bash
# Git Bash, im Repo
node scripts/release-bundle.mjs --print-version     # gibt die Version aus oder nennt die abweichende Datei
cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
npm test
git commit -am "Release 0.1.9"      # Beispielversion
git tag v0.1.9
git push origin main v0.1.9
```

Eine veröffentlichte Version wird nie neu gebaut. Korrektur = neue, höhere Version.

## 2. CI

Der Tag `v<version>` startet den Workflow. Ohne Tag: Actions > `Release build` > `Run workflow`; die Version kommt
dann aus den drei Dateien. Jobs:

- `check`: Versionsgleichheit (bei Tag-Lauf auch mit dem Tag), `npm run build` (tsc und Vite), `npm test`,
  `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, `appstreamcli validate --no-net --explain` für die Metainfo
  (jede Warnung und jeder Fehler bricht ab). `npm run check-design` läuft nicht, weil es das private Nachbar-Repo `../design` braucht;
  vor dem Tag lokal ausführen.
- `linux` und `windows`: `npm run tauri build` mit Updater-Signaturen, `npm run check-paths`, Prüfung der
  Dateinamen; `linux` prüft zusätzlich per `dpkg-deb -c`, dass das .deb die Metainfo enthält.
- `bundle`: `scripts/release-bundle.mjs` erzeugt das Artefakt `werkterm-<version>` (30 Tage aufbewahrt). Bei einem
  Tag-Lauf muss `CHANGELOG.md` den Abschnitt `## [<version>]` enthalten (`--require-changelog-section`), sonst
  bricht der Job ab; ein manueller Lauf nimmt ersatzweise `## [Unreleased]`.

Caches: Nur der `check`-Job schreibt den Rust-Cache. Die Jobs `linux` und `windows` haben den Signierschlüssel und
schreiben keine Caches (`linux` liest den Rust-Cache von `check`, `windows` baut ohne Rust-Cache; npm-Cache nur in
`check`). So kann ein manipulierter Cache aus einem Signierlauf nicht in spätere Läufe gelangen.

## 3. Artefakt prüfen

Inhalt von `werkterm-<version>`:

| Datei | Zweck |
|---|---|
| `Werkterm_<v>_amd64.AppImage`, `Werkterm_<v>_x64-setup.exe`, `Werkterm_<v>_x64_en-US.msi` und je `.sig` | Updater-Artefakte |
| `Werkterm_<v>_amd64.deb` | APT (Distribution `test` bzw. `stable`) |
| `SHA256SUMS` | Server-Fassung (ohne .deb) |
| `latest.json` | Update-Daten |
| `release-<v>.tar` | Eingabe für `release`/`release-test` |
| `github/SHA256SUMS` | Prüfsummen aller vier Pakete inkl. .deb, für den GitHub-Release |
| `github/RELEASE-TEXT.md` | Release-Text (Added/Changed/Fixed, Downloads, Hinweis APT/Updater) |
| `github/Werkterm-appimage-sources-<hash>.tar` und `.tar.sha256` | Nur wenn neu: Quellcode der (L)GPL-Bibliotheken im AppImage (#103); kommt an den eigenen Release `appimage-sources-<hash>` |

```bash
# Git Bash, im Repo; <run-id> aus der Actions-Seite oder "gh run list --workflow release.yml"
gh run download <run-id> -n werkterm-0.1.9 -D ../werkterm-release-0.1.9
cd ../werkterm-release-0.1.9
sha256sum -c SHA256SUMS && sha256sum -c github/SHA256SUMS
```

Die Pakete stichprobenartig installieren (Windows: NSIS-Installer; Linux in WSL: AppImage und .deb).

## 4. GitHub-Release

Per `gh` nach der Veröffentlichung in `stable`: Tag `v<version>`, Titel `Werkterm <version>`, Text aus
`github/RELEASE-TEXT.md`, als „Latest“. Anhänge: die vier Pakete und `github/SHA256SUMS` (als `SHA256SUMS`). Das
APT-Setup-Skript liegt im Repo (`install/werklade-apt-setup.sh`), nicht am Release. Das AppImage-Quellarchiv
hängt nicht hier, sondern am eigenen Release `appimage-sources-<hash>` (siehe unten).

```bash
cd ../werkterm-release-<version>
gh release create v<version> --repo werklade/werkterm --verify-tag --latest   --title "Werkterm <version>" --notes-file github/RELEASE-TEXT.md   Werkterm_<version>_amd64.AppImage Werkterm_<version>_amd64.deb Werkterm_<version>_x64-setup.exe   Werkterm_<version>_x64_en-US.msi github/SHA256SUMS
```

**AppImage-Quellarchiv (#103).** Das AppImage enthält `usr/lib/Werkterm/THIRD-PARTY-APPIMAGE.md` mit der URL des
Quellarchivs der (L)GPL-Bibliotheken: `https://github.com/werklade/werkterm/releases/download/appimage-sources-<hash>/Werkterm-appimage-sources-<hash>.tar`.
Jedes Archiv hat einen eigenen, dauerhaften Release `appimage-sources-<hash>`; er wird **nie gelöscht**, auch nicht
beim Aufräumen alter Testbuilds. Der Release-Workflow baut ein neues Archiv nur, wenn dieser Release fehlt, und meldet
das als Hinweis („Neues Quellarchiv …“). Dann liegt `github/Werkterm-appimage-sources-<hash>.tar` im Artefakt, und der
Release wird **vor** `publish-pkg` angelegt (sonst liefert die URL im veröffentlichten AppImage 404):

```bash
cd ../werkterm-release-<version>
h=$(ls github/Werkterm-appimage-sources-*.tar | sed 's/.*sources-\([0-9a-f]*\)\.tar/\1/')
gh release create "appimage-sources-$h" --repo werklade/werkterm --target main --latest=false \
  --title "AppImage sources $h" \
  --notes "Corresponding source code of the libraries bundled into Werkterm AppImages built with these versions (see THIRD-PARTY-APPIMAGE.md in the AppImage). Do not delete." \
  "github/Werkterm-appimage-sources-$h.tar" "github/Werkterm-appimage-sources-$h.tar.sha256"
curl -fsIL "https://github.com/werklade/werkterm/releases/download/appimage-sources-$h/Werkterm-appimage-sources-$h.tar" >/dev/null && echo ok
```

Ohne neues Archiv vor `publish-pkg` nur die URL prüfen:
`./Werkterm_<v>_amd64.AppImage --appimage-extract usr/lib/Werkterm/THIRD-PARTY-APPIMAGE.md` und
`curl -fsIL "$(grep -m1 -o 'https://github.com/[^ ]*appimage-sources[^ ]*' squashfs-root/usr/lib/Werkterm/THIRD-PARTY-APPIMAGE.md)"`.

Testbuilds (seit 1.3.5) bekommen ebenfalls einen GitHub-Release, als Pre-release. Anders als der stabile Release
wird er seit 1.3.6 nach der Veröffentlichung im Testkanal per `gh` angelegt, nicht von Hand:

- Tag `test-<version>` auf dem Branch `test/<version>`. Kein `v<version>`: ein `v*`-Tag startet den
  Release-Workflow neu, und der verlangt für Tags einen eigenen CHANGELOG-Abschnitt.
- Titel `Werkterm <version> (test build)`, Text `github/RELEASE-TEXT-prerelease.md`, von Hand geschrieben: Testhinweis,
  nur die Änderungen seit dem vorigen Testbuild, Downloads, Update-Kanal „Test“, APT `test`.
- Anhänge: die vier Pakete und `github/SHA256SUMS`. Das `SHA256SUMS` des Artefakts deckt das `.deb` nicht ab, deshalb
  im Release-Ordner neu erzeugen:
  `sha256sum Werkterm_<v>_amd64.AppImage Werkterm_<v>_amd64.deb Werkterm_<v>_x64-setup.exe Werkterm_<v>_x64_en-US.msi | sed 's/ \*/  /' > github/SHA256SUMS`

```bash
cd ../werkterm-release-<version>
gh release create test-<version> --repo werklade/werkterm --target test/<version> --prerelease \
  --title "Werkterm <version> (test build)" --notes-file github/RELEASE-TEXT-prerelease.md \
  Werkterm_<version>_amd64.AppImage Werkterm_<version>_amd64.deb Werkterm_<version>_x64-setup.exe \
  Werkterm_<version>_x64_en-US.msi github/SHA256SUMS
gh release list --limit 3   # Pre-release markiert, „Latest“ bleibt der stabile Release
```

Wird der Testbuild durch einen neueren abgelöst, kann der alte Pre-release samt Tag weg (nur nach Rückfrage).
Releases `appimage-sources-<hash>` bleiben immer stehen (#103).

## 5. Veröffentlichen

Vorher die Server-Sicherung nach dem internen Betriebshandbuch (privates Repo `werklade/packages`). Das Skript sichert bei `stable`
zusätzlich die öffentliche `latest.json` als `werkterm-updates-<vorige Version>.json` in einen festen Ordner und
nennt den Pfad am Ende:

| System | Ordner |
|---|---|
| Windows | `%LOCALAPPDATA%\werkterm-publish\backups` |
| Linux | `$XDG_STATE_HOME/werkterm-publish/backups`, sonst `~/.local/state/werkterm-publish/backups` |

Eine vorhandene gleichnamige Sicherung mit anderem Inhalt wird nicht überschrieben (neue Datei mit Zeitstempel).

```bash
# Git Bash oder PowerShell, im Repo
npm run publish-pkg -- 0.1.9 --channel stable --run <run-id> --dry-run   # zeigt nur die Befehle
npm run publish-pkg -- 0.1.9 --channel stable --run <run-id>
```

Stabile Versionen (x.y.0) gehen direkt in den Kanal `stable`, nicht vorher in `test`: ihr Inhalt ist mit den
Testbuilds davor schon geprüft. Der Kanal `test` ist nur für Testbuilds (`--channel test`).

Mit bereits heruntergeladenem Ordner statt `--run`: `--from ../werkterm-release-0.1.9`. Ohne `--from` lädt das
Skript per `gh run download` in einen temporären Unterordner und benennt ihn erst nach Erfolg in
`<Temp>/werkterm-publish/<version>/run-<run-id>` um (ein vorhandener Download wird wiederverwendet und erneut
geprüft).

Ablauf des Skripts (Abbruch beim ersten Fehler, der Exit-Code des Servers wird durchgereicht, Meldungen
`werklade-publish:` erscheinen unverändert; jeder Abbruch nennt, was auf dem Server schon geändert ist):

1. Artefakt bereitstellen.
2. Dateien, `SHA256SUMS`, `github/SHA256SUMS` (auch für das .deb) und `latest.json` nach den Server-Regeln prüfen;
   `release-<v>.tar` wird in Node gelesen (ustar-Header): nur reguläre Dateien mit erlaubten Namen, Inhalt
   identisch mit den geprüften Einzeldateien.
3. `ssh werklade-pkg "status werkterm"` anzeigen. Abbruch, wenn die Version zurückgenommen ist, bei einer neuen
   Version schon 40 Versionsordner auf dem Server liegen oder bei `stable` eine höhere Version auf `stable` oder in
   APT steht (Downgrade). Liegt `downloads/<v>/` schon auf dem Server, wird dessen `SHA256SUMS` geladen und
   byteweise mit dem lokalen verglichen; bei Abweichung Abbruch, bevor etwas hochgeladen wird. Bei `test`:
   Abbruch, wenn der Server `apt_test` nicht meldet oder die APT-Distribution `test` schon eine höhere Version
   enthält. Bei `stable`: `latest.json` sichern.
4. `ssh werklade-pkg "deb-test werkterm <v>"` (Kanal `test`, APT-Distribution `test`) bzw. `"deb werkterm <v>"`
   (Kanal `stable`, APT-Distribution `stable`) mit `Werkterm_<v>_amd64.deb`. Pakete in `test` bekommen nur
   Rechner, die `test` in `Suites:` ihrer `werklade.sources` eingetragen haben.
5. `ssh werklade-pkg "release-test werkterm <v>"` bzw. `"release werkterm <v>"` mit `release-<v>.tar`.
6. Erneut `status`: `release_test` bzw. `release` muss `<v>` sein. Bei `stable` muss `apt` `<v>` enthalten, bei
   `test` das Feld `apt_test` (Feldname als `APT_TEST_FIELD` in `scripts/publish-release.mjs`).

Der Kanal `test` braucht auf dem Server den Befehl `deb-test` (Rollout nach dem internen Betriebshandbuch,
privates Repo `werklade/packages`). `test` und `stable` teilen sich den APT-Pool:
Dieselbe Version muss in beiden Kanälen aus demselben Build stammen (derselbe `--run`), sonst scheitert `deb`
(includedeb nach `stable`) mit einem Prüfsummenkonflikt.

Ein Wiederholungslauf derselben Version mit demselben Artefakt ist unkritisch (Server antwortet idempotent).

Verifikation von außen:

```bash
# Git Bash, beliebiger Rechner
curl -fsS https://pkg.werklade.de/werkterm/updates/latest.json | head -c 300
curl -fsS https://pkg.werklade.de/werkterm/updates-test/latest.json | head -c 300
```

Scheitert `release`/`release-test` nach einem erfolgreichen `deb`/`deb-test`, ist das .deb im APT-Repo,
`latest.json` aber unverändert. Denselben Aufruf wiederholen: `deb`, `deb-test` und `release` sind für denselben
Inhalt idempotent.

## Handbuch

Vor jeder stabilen Version (x.y.0) das Handbuch in `docs/manual/de/` und `docs/manual/en/` an die neuen und
geänderten Funktionen des Meilensteins anpassen (CHANGELOG-Abschnitt als Liste) und die Versionsangabe auf den
Startseiten erhöhen. Beide Sprachen gleich halten. Die App bündelt das Handbuch beim Build (Hilfe > Handbuch,
Kurzanleitung, #74), es zeigt also immer den Stand der installierten Version. Die AppStream-Metainfo hat keine `<url type="help">`,
weil das Handbuch in der App steckt (Hilfe > Handbuch). Links im Handbuch auf Dateien außerhalb von
`docs/manual` (README, CHANGELOG, `docs/elevate.md`) öffnen auf Klick die GitHub-Fassung auf `main`.

## AppStream-Daten und Screenshots

Nach jedem stabilen Release `npm run publish-appstream -- --dist stable` ausführen.
Dafür einen sauberen Checkout des stabilen Tags oder von `main` auf der stabilen Version verwenden.
Nach jedem Testbuild mit geänderter Metainfo oder geänderten [Screenshots](appstream/README.md)
`npm run publish-appstream -- --dist test` ausführen.

Der Server ergänzt bei Medien-Uploads die vorhandenen Dateien. Alte Screenshots bleiben auf dem
Server, bis sie von Hand entfernt werden.

Der Paketserver benötigt die neuen SSH-Kommandos `media werkterm` und
`appstream werkterm <stable|test>` (internes Betriebshandbuch, privates Repo `werklade/packages`).

## Hinweis für Tests unter Windows

NSIS- und MSI-Installation nie auf demselben Rechner mischen. Das MSI übernimmt einen vorhandenen NSIS-Ordner
(`%LOCALAPPDATA%\Werkterm`) und überschreibt dessen `werkterm.exe`; danach stehen zwei Einträge in „Installierte Apps“.
Aufräumen: MSI-Eintrag deinstallieren, dann den NSIS-Installer der gewünschten Version erneut ausführen.

## Härtung (optional)

Derzeit sind die Signier-Secrets Repository-Secrets; Schreibrecht auf das Repo hat nur der Betreiber. Strenger:

1. Settings > Environments > `release` anlegen, unter „Deployment branches and tags“ nur Tags `v*` und den Branch
   `main` zulassen.
2. `TAURI_SIGNING_PRIVATE_KEY` und `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` dorthin verschieben (als Repository-Secrets
   löschen) und in den Jobs `linux` und `windows` `environment: release` setzen.
3. Erledigt 2026-11-15 (Settings > Rules > Rulesets): „Protect version tags“ – Tags `v*` anlegen, ändern und löschen nur
   mit Admin-Rolle des Repos; „Protect main“ – kein Löschen und kein Force-Push auf `main`, ohne Ausnahme.

Rückweg: Secrets wieder als Repository-Secrets anlegen, `environment:` entfernen, Ruleset deaktivieren.

## Rücknahme

Fehlerhafte Version: internes Betriebshandbuch (privates Repo `werklade/packages`; sperren, `latest.json` aus der Sicherung
zurücksetzen, APT). Danach eine höhere, korrigierte Version mit diesem Ablauf veröffentlichen.
