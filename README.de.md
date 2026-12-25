# Werkterm – SSH-Terminal mit SFTP-Browser und Editor für Linux und Windows

English version: [README.md](README.md)

Werkterm ist eine Desktop-Anwendung mit Tauri 2, Rust und React. Sie bietet lokale Terminals, SSH mit einem SFTP-Browser, der dem Terminal-Verzeichnis folgt, und einen integrierten Editor. Zielplattformen sind Linux (vorrangig) und Windows 10/11 x64.

> [!NOTE]
> Die aktuelle stabile Version steht auf der [GitHub-Releases-Seite](https://github.com/werklade/werkterm/releases). Rückmeldungen gehen an [Issues](https://github.com/werklade/werkterm/issues).

Handbuch und Schnellstart: [docs/manual](docs/manual/de/README.md) ([Schnellstart](docs/manual/de/quick-start.md)).

## Inhalt

- [Unabhängigkeit und Marken](#unabhängigkeit-und-marken)
- [Bildschirmansichten](#bildschirmansichten)
- [Funktionen](#funktionen)
- [Voraussetzungen](#voraussetzungen)
- [Installation](#installation)
  - [APT-Repository (Debian 13, Ubuntu 24.04 und neuer, amd64)](#apt-repository-debian-13-ubuntu-2404-und-neuer-amd64)
  - [AppImage, Windows-Installer und `.deb`-Datei](#appimage-windows-installer-und-deb-datei)
  - [Linux: Darstellungsprobleme / schwarzes Fenster](#linux-darstellungsprobleme--schwarzes-fenster)
- [Updates](#updates)
- [Datenordner](#datenordner)
- [Selbst bauen](#selbst-bauen)
- [Sicherheit](#sicherheit)
- [Technischer Überblick](#technischer-überblick)
- [Bekannte Einschränkungen](#bekannte-einschränkungen)
- [Ausblick](#ausblick)
- [Lizenz](#lizenz)
- [Herkunft](#herkunft)

## Unabhängigkeit und Marken

Werkterm ist ein unabhängiges Projekt ohne Verbindung zu Mobatek. Es wurde von Mobatek weder beauftragt noch geprüft oder unterstützt. MobaXterm ist eine Marke von Mobatek und wird ausschließlich zur Beschreibung des Imports von Sitzungen und Farben genannt. WindTerm, Debian und weitere Produktnamen sind Marken ihrer jeweiligen Inhaber. Die Software wird gemäß GPL ohne Gewährleistung bereitgestellt; siehe [LICENSE](LICENSE).

## Bildschirmansichten

| Terminal und SFTP | Editor |
| --- | --- |
| ![SSH-Terminal neben dem SFTP-Browser mit Verzeichnisverfolgung](docs/screenshots/terminal-sftp.png) | ![Editor mit Syntaxfarben und Farbcode-Hinterlegung](docs/screenshots/editor-colors.png) |
| Sitzungen und Import | Berechtigungen und sudo |
| ![Dialog zum Sitzungsimport](docs/screenshots/sessions-import.png) | ![Berechtigungsdialog des SFTP-Browsers](docs/screenshots/permissions-sudo.png) |


## Funktionen

- **Terminals:** lokal Bash/konfigurierte Shell unter Linux; PowerShell, cmd und WSL unter Windows, mit Shell-Menü neben „+“ (jede installierte PowerShell 7, Windows PowerShell 5.1, cmd und jede WSL-Distribution). Administrator-Tabs per UAC-Abfrage unter Windows, nur bei MSI-Installation für alle Benutzer; siehe [docs/elevate.md](docs/elevate.md). Überwachungsleiste auch für lokale und WSL-Tabs. Hardware-Übersicht unter Linux und Windows, Root-Terminal und Prozesse unter Linux; SSH-, Telnet- und serielle Sitzungen. Tabs, Split-Ansichten, MultiExec, Einstellungen für Schrift/Cursor/Scrollback/Farben; Schriften werden aus einer Liste gewählt, `.ttf`-/`.otf`-Dateien lassen sich importieren. Tabs schrumpfen bei Platzmangel, mit Pfeilen, Mausrad-Scrollen und Liste aller Tabs; Terminal-Tabs lassen sich für die offene Sitzung umbenennen. Der Fenstertitel zeigt Version und Update-Kanal. Kontextmenü: Kopieren, Alles kopieren, Leeren, Speichern als TXT/HTML/RTF. Bearbeitbare Einfüge-Rückfrage mit merkbarer Auswahl (pro Tab, pro gespeicherter Sitzung oder dauerhaft), Sitzungs-Logging und Schließen-Rückfrage. Ende-Menü: Return schließt, R verbindet im selben Tab erneut, S speichert die Ausgabe.
- **SSH:** eine Verbindung mit Shell- und SFTP-Kanälen, exec-Listing-Fallback, Hostkey-Prüfung gegen `known_hosts`, Agent-/Schlüssel- (einschließlich `.ppk`)/Passwortanmeldung, Keepalive und Jump-host-Ketten. SSH-Optionen je Sitzung (`-o Key=Value`, auch im Quick connect) für Schlüsselaustausch-, Hostkey-, Cipher- und MAC-Listen, Verbindungs-Timeout und Keepalive, etwa für ältere Server. Tunnel-Manager für `-L`, `-R` und SOCKS5 mit eigenen Hintergrundverbindungen, Autostart, Reconnect und Status. Monitoring-Leiste mit Tooltips für Host, CPU, RAM, Netzwerk, Laufzeit, Benutzer und Dateisysteme.
- **SFTP-Browser:** Follow Terminal Folder über OSC 7, Navigation, Sortierung, Mehrfachauswahl mit Umschalt/Strg, Datei- und Ordnertransfers mit Warteschlange, Fortschritt/Abbruch und Drag & Drop. Einträge per Ziehen auf einen Ordner verschieben; Dateien und Ordner nach kurzem Herunterladen auf den Desktop oder in einen Dateimanager herausziehen. Dateien/Ordner anlegen und umbenennen, rekursiv mit Bestätigung löschen, rekursives chmod mit getrennten Einstellungen für Dateien/Ordner, sudo-Modus und „Zum Vergleich merken“. Kontextmenü mit Pfad kopieren, Pfad ins Terminal einfügen (auch per Mittelklick) und Eigenschaften. Auch lokale und WSL-Verzeichnisse lassen sich anzeigen; WSL-Tabs öffnen eingehängte Windows-Laufwerke wie `/mnt/c` und folgen symbolischen Links auf Ordner.
- **Sitzungen:** Ordner (per Maus oder Tastatur verschieben, umbenennen, leer anlegen, mit Rückgängig), Suche, Quick connect, zuletzt verwendete Sitzungen und Wiederherstellen letzter Tabs. Wählbarer Datenordner, etwa für mehrere Geräte über einen Cloud-Client. Sitzungsimport aus MobaXterm (SSH und Telnet) und WindTerm; Farbimport aus MobaXterm. Gespeicherte Passwörter liegen im System-Schlüsselbund. Verschlüsselte importierte Passwörter werden nicht wiederhergestellt.
- **Editor:** Syntaxfarben, Faltung, Suchen/Ersetzen und direkte Farbcode-Hinterlegung mit Kontrastwahl nach BT.601. CRLF-/LF-/CR-Erkennung und Umwandlung, Warnung bei gemischten Zeilenenden, UTF-8 mit/ohne BOM, Konfliktschutz und Speichern in-place unter Erhalt der Rechte. Vor dem Speichern auf einem Server erscheint eine Rückfrage (in den Einstellungen abschaltbar).
- **Werkzeuge:** Zertifikatswerkzeug: Zertifikate, Ketten, CSRs und PKCS#12 ansehen, Schlüssel und CSR in einem Schritt in einem Domain-Ordner erzeugen (Einzeldomain, SAN, Wildcard), Übersicht des Zertifikatsordners mit Ablaufwarnung, Projektordnern, Sortierung, Gruppierung und Ablaufliste, Export als PEM, Kette, DER, PKCS#7 und PKCS#12, Zertifikatskette eines TLS-Servers abrufen, Antragsordner und Projekte archivieren, wiederherstellen und löschen. Zertifikate in Nginx Proxy Manager: ansehen, eigene Zertifikate hochladen, Let's-Encrypt-Zertifikate anfordern und erneuern und Proxy-Hosts zuordnen, bevorzugt durch einen SSH-Tunnel einer gespeicherten Sitzung. Werkzeuge öffnen als Tab neben den Terminals oder in einem eigenen Fenster (Einstellungen > Allgemein > „Werkzeuge öffnen als“). Schreibgeschützter Dateivergleich (lokal/remote/gemischt), rekursiver Ordnervergleich mit optionalem Inhaltsvergleich, Makros mit Aufnahme, Text-/Warte-/Rückfrage-Schritten und Tastenkürzeln, SSH-Schlüssel erzeugen, offene lokale Ports, ASCII-Tabelle und Tux-Wanderer als Leerlauf-Animation. Die Linux-Seriell-Berechtigungshilfe ermittelt Gerätegruppen wie dialout/uucp und bietet nach Bestätigung einen Befehl im lokalen Terminal an.

## Voraussetzungen

Windows 10/11 x64 mit Microsoft Edge WebView2 (auf aktuellem Windows vorinstalliert; fehlt es, lädt der Installer es nach).

Linux x86_64 mit WebKitGTK 4.1 und GTK 3: Laufzeitpakete auf Debian-basierten Systemen heißen unter anderem `libwebkit2gtk-4.1-0` und `libgtk-3-0`. Empfohlen: `gnome-keyring` oder ein anderer Secret-Service-Dienst sowie `fonts-noto-color-emoji`. Als SSH-Server ist OpenSSH vorgesehen; SFTP wird empfohlen. Schreibaktionen/Transfers im Browser benötigen SFTP; der sudo-Modus zusätzlich sudo-Rechte und ein externes `sftp-server`-Programm.

## Installation

Die aktuelle stabile Version steht auf der [GitHub-Releases-Seite](https://github.com/werklade/werkterm/releases). Die Pakete setzen glibc 2.39 oder neuer voraus (Debian 13, Ubuntu 24.04 und Abkömmlinge); Debian 12 und Ubuntu 22.04 werden nicht unterstützt. Getestet unter Debian 13 (WebKitGTK 2.54). Der Produktname ist `Werkterm`, Paket-/Programmname ist `werkterm`. Der dokumentierte Linux-Build verwendet folgende Dateinamen mit dieser Groß-/Kleinschreibung. Alternativ lassen sich die Pakete wie unten beschrieben selbst bauen.

### APT-Repository (Debian 13, Ubuntu 24.04 und neuer, amd64)

Am schnellsten: [`install/werklade-apt-setup.sh`](install/werklade-apt-setup.sh) aus diesem Repository herunterladen (auf GitHub: Datei öffnen, dann „Download raw file“) und ausführen (Bash). Alternativ direkt abrufen: `curl -fsSLO https://raw.githubusercontent.com/werklade/werkterm/main/install/werklade-apt-setup.sh`. Das Skript prüft vor jeder Änderung den Fingerprint unten; `--dry-run` zeigt die Schritte nur an, `--remove` entfernt Quelle und Schlüssel wieder.

```bash
sudo bash werklade-apt-setup.sh --install werkterm
```

Testversionen: `--test` (auch mit `--install` kombinierbar) schreibt `Suites: stable test`, z. B. `sudo bash werklade-apt-setup.sh --test --install werkterm`. Zurück: das Skript erneut ohne `--test` ausführen; ist eine Testversion installiert, gibt es den Befehl `sudo apt install werkterm=<Version>` für den Downgrade aus und führt ihn nicht selbst aus.

Von Hand:

Benötigt `curl` und `gpg` (`sudo apt install curl gpg`). Repository: `https://pkg.werklade.de/apt`, Suite `stable`, Komponente `main`, Architektur `amd64`. Der Repository-Schlüssel ist ed25519 mit diesem Fingerprint:

```
498E F081 BBC7 50A1 11DB  2EDA E0CD AE7D 9332 A76C
```

Bash, als normaler Benutzer (`sudo` wird je Befehl verwendet). Zuerst den Schlüssel herunterladen, noch nicht installieren, und den Fingerprint vergleichen:

```bash
curl -fsSL -o /tmp/werklade-archive-keyring.asc https://pkg.werklade.de/werklade-archive-keyring.asc
gpg --show-keys --with-fingerprint /tmp/werklade-archive-keyring.asc
```

Der angezeigte Fingerprint muss exakt mit dem Wert oben übereinstimmen. Weicht er ab: abbrechen und `/tmp/werklade-archive-keyring.asc` löschen. Erst danach Schlüssel installieren, Quelle anlegen und Paket installieren (ändert die Systemkonfiguration):

```bash
sudo install -d -m 0755 /etc/apt/keyrings
sudo install -m 0644 /tmp/werklade-archive-keyring.asc /etc/apt/keyrings/werklade-archive-keyring.asc
rm /tmp/werklade-archive-keyring.asc
sudo tee /etc/apt/sources.list.d/werklade.sources >/dev/null <<'EOF'
Types: deb
URIs: https://pkg.werklade.de/apt
Suites: stable
Components: main
Architectures: amd64
Signed-By: /etc/apt/keyrings/werklade-archive-keyring.asc
EOF
sudo apt update
sudo apt install werkterm
```

Prüfung: `werkterm` starten. Updates kommen mit `sudo apt update && sudo apt upgrade`. Deinstallation, Bash:

```bash
sudo apt remove werkterm
sudo rm /etc/apt/sources.list.d/werklade.sources /etc/apt/keyrings/werklade-archive-keyring.asc
sudo apt update
```

### AppImage, Windows-Installer und `.deb`-Datei

AppImage und Windows-Installer liegen unter `https://pkg.werklade.de/werkterm/downloads/<Version>/` (z. B. `1.0.0`) und auf der [GitHub-Releases-Seite](https://github.com/werklade/werkterm/releases) von `werklade/werkterm`. Die `.sig`-Dateien im Download-Ordner gehören zum eingebauten Updater und werden für die Installation nicht benötigt. Die `.deb`-Datei liegt nicht im Download-Ordner; sie gibt es über das APT-Repository oder den GitHub-Release.

Lokale `.deb` aus dem GitHub-Release, Bash (installiert ein Systempaket):

```bash
sudo apt install ./Werkterm_1.0.0_amd64.deb
```

Prüfung: `werkterm` starten. Deinstallation: `sudo apt remove werkterm`. Eine so installierte `.deb` ist nicht mit dem Repository verbunden; für Updates über APT den Abschnitt oben verwenden.

AppImage, Bash (`libfuse2` erforderlich; der Paketname kann je Distribution abweichen):

```bash
chmod +x ./Werkterm_1.0.0_amd64.AppImage
./Werkterm_1.0.0_amd64.AppImage
```

Zur Prüfung muss sich das Anwendungsfenster öffnen.

Windows: `Werkterm_1.0.0_x64-setup.exe` ausführen (installiert für den aktuellen Benutzer, ohne Adminrechte) oder `Werkterm_1.0.0_x64_en-US.msi` verteilen. Die Pakete sind nicht signiert; SmartScreen meldet beim ersten Start „Unbekannter Herausgeber“ – „Weitere Informationen“ → „Trotzdem ausführen“. Deinstallation über Einstellungen → Apps. Einstellungen und Sitzungen liegen unter `%APPDATA%\de.werklade.werkterm`. Zeigt die Taskleiste nach einem Update noch das alte Symbol, liegt das am Symbol-Cache von Windows: `ie4uinit.exe -show` ausführen oder ab- und wieder anmelden.

Downloads gegen `SHA256SUMS` prüfen (Linux: `sha256sum --check --ignore-missing SHA256SUMS`, Windows-PowerShell: `Get-FileHash <Datei>`). Die `SHA256SUMS` im Download-Ordner von pkg.werklade.de führt die `.deb` nicht auf; die im GitHub-Release schon.

### Linux: Darstellungsprobleme / schwarzes Fenster

Auf Systemen mit NVIDIA-Grafik kann das Fenster schwarz bleiben, sowohl mit dem proprietären Treiber als auch mit dem freien Treiber nouveau. Erkennt Werkterm eine solche Grafikkarte, setzt es beim Start `WEBKIT_DISABLE_DMABUF_RENDERER=1`. Beim proprietären Treiber kommt unter Wayland zusätzlich `__NV_DISABLE_EXPLICIT_SYNC=1` hinzu; bei nouveau wird nur `WEBKIT_DISABLE_DMABUF_RENDERER=1` gesetzt, auch unter Wayland. Das geschieht nicht, wenn eine dieser Variablen oder `WEBKIT_DISABLE_COMPOSITING_MODE` vom Nutzer gesetzt ist. Die Variablen werden nicht an lokale Terminals weitergegeben. Programme, die über die Desktop-Umgebung geöffnet werden (etwa der Dateimanager für den Log-Ordner), erben sie weiterhin. Auf Laptops mit zwei Grafikchips greift die Abhilfe auch, wenn Werkterm auf dem internen Chip läuft; abschalten mit `WERKTERM_NO_WEBKIT_WORKAROUND=1`.

| Variable | Wirkung |
| --- | --- |
| `WERKTERM_NO_WEBKIT_WORKAROUND=1` | Schaltet die automatische Umgehung ab. |
| `WERKTERM_WEBKIT_WORKAROUND=1` | Erzwingt die Umgehung, für betroffene Systeme ohne erkannte NVIDIA-Karte. |

Beispiel, Bash:

```bash
WERKTERM_WEBKIT_WORKAROUND=1 werkterm
```

Von einem Tester bestätigt: GeForce GTX 1060 mit nouveau unter X11 (.deb und AppImage 1.0.0) zeigt ohne `WEBKIT_DISABLE_DMABUF_RENDERER=1` ein schwarzes Fenster und funktioniert mit der Variable. Mit dem proprietären Treiber noch nicht bestätigt.

AppImage vor 1.0.0: Bleibt das Fenster trotzdem schwarz oder stürzt die Darstellung ab, fehlen dem AppImage GStreamer-Plugins. Abhilfe ist der Start mit `GST_PLUGIN_PATH_1_0=/usr/lib/x86_64-linux-gnu/gstreamer-1.0` (Debian/Ubuntu-Pfad; andere Distributionen verwenden andere Pfade). Ab 1.0.0 bringt das AppImage die Plugins selbst mit; die Variable dann entfernen, denn System-Plugins mit dem mitgelieferten GStreamer zu mischen kann abstürzen.

```bash
GST_PLUGIN_PATH_1_0=/usr/lib/x86_64-linux-gnu/gstreamer-1.0 ./Werkterm_0.1.8_amd64.AppImage
```

## Updates

Werkterm sucht auf Anforderung nach Updates: **Hilfe > Nach Updates suchen…**. Eine Prüfung beim Start ist standardmäßig an und lässt sich abschalten (Einstellungen > Updates); eine bereits als aus gespeicherte Einstellung bleibt aus. Kontaktiert wird ausschließlich `pkg.werklade.de`; es werden keine Daten übertragen.

- AppImage und die Windows-Installer (NSIS, MSI) laden das signierte Update und installieren es; Werkterm startet danach neu. Die Signatur wird gegen einen in Werkterm eingebauten Schlüssel geprüft.
- Eine `.deb`-Installation wird über das Werklade-APT-Repository aktualisiert (`sudo apt update && sudo apt upgrade`).

Testversionen: AppImage- und Windows-Installationen wählen den Update-Kanal unter Einstellungen > Updates > Update-Kanal (Stable oder Test, je Gerät gespeichert, Standard Stable). Testversionen können unfertig sein. Der Testkanal bietet die jeweils neuere Version an, die letzte Testversion oder die letzte stabile Version. Zurück auf Stable bietet Werkterm die letzte stabile Version an, auch wenn sie älter als eine installierte Testversion ist; diesen Downgrade muss man im Update-Dialog ausdrücklich bestätigen. Die Umgebungsvariable `WERKTERM_UPDATE_CHANNEL=test` bzw. `=stable` hat Vorrang vor der Einstellung (Bash: `WERKTERM_UPDATE_CHANNEL=test ./Werkterm_<version>_amd64.AppImage`; PowerShell: `$env:WERKTERM_UPDATE_CHANNEL='test'; & "$env:LOCALAPPDATA\Werkterm\werkterm.exe"`). `.deb`-Installationen bekommen Testversionen aus der APT-Distribution `test`: `sudo bash werklade-apt-setup.sh --test` ausführen (oder in `/etc/apt/sources.list.d/werklade.sources` die Zeile `Suites: stable test` von Hand setzen), dann `sudo apt update && sudo apt install werkterm`. Steht der Update-Kanal auf Test, zeigt der Update-Dialog diese Befehle zum Kopieren; zurück auf Stable zeigt er die Befehle, um `test` wieder zu entfernen und die stabile Version mit `sudo apt install werkterm=<version>` zu installieren. Werkterm führt die Befehle nicht selbst aus.

## Datenordner

Beim ersten Start fragt Werkterm nach dem Datenordner: Standardordner oder ein eigener Ordner, z. B. ein von einem Cloud-Client zwischen mehreren Geräten synchronisierter. Später änderbar unter Einstellungen > Datenordner. Werkterm startet beim Wechsel neu; laufende Tunnel werden gestoppt, offene Verbindungen nach Rückfrage getrennt. Unter Windows ist der Standardordner `%APPDATA%\de.werklade.werkterm`.

- **Im Datenordner:** `sessions.json`, `tunnels.json`, `macros.json`, `settings.json`, `designs/`, `icon-sets/`.
- **Lokal pro Gerät:** Passwörter (OS-Schlüsselbund), Zuletzt-verwendet-Liste, zuletzt offene Tabs, Editor-Cache, Logs und der Log-Ordner-Pfad, Fenster- und Spaltenbreiten.
- **Vorhandene Daten:** Enthält der gewählte Ordner schon Werkterm-Daten, werden sie verwendet. Sonst lassen sich die bisherigen Daten dorthin kopieren; nichts wird überschrieben, die Quelle bleibt unverändert.
- **Mehrere Geräte:** Änderungen von außen werden beim Wechsel zurück ins Fenster erkannt und neu geladen. Einstellungen werden vor dem Speichern gegen die zuletzt gelesene Fassung geprüft; bei Abweichung werden nur die eigenen Änderungen über die neue Fassung gelegt. Zu gleichzeitigen Änderungen siehe „Bekannte Einschränkungen“.
- **Ordner nicht erreichbar:** z. B. ein nicht eingehängtes Cloud-Laufwerk. Werkterm zeigt einen Dialog (Erneut versuchen / Anderen Ordner wählen / Standardordner verwenden) und schreibt bis dahin nichts; es gibt keinen stillen Rückfall.

Die Dateien sind nicht verschlüsselt und enthalten Hostnamen und Benutzernamen, aber keine Passwörter. Umgesetzt und automatisch getestet; im laufenden Programm noch nicht von Hand geprüft.

## Selbst bauen

Benötigt werden Linux x86_64, Rust stable mit Unterstützung für Edition 2024, Node.js mit npm und die [offiziellen Tauri-Linux-Abhängigkeiten](https://v2.tauri.app/start/prerequisites/). Windows-Pakete werden unter Windows gebaut. Das Frontend verwendet TypeScript `~6.0.3`; Manifeste und Lockdateien legen Abhängigkeiten fest. Das Projekt nennt keine minimale Node.js-Version.

Im Projektverzeichnis, Bash:

```bash
npm ci
npm run tauri dev
```

Für Linux-Pakete, Bash:

```bash
npm run tauri build
```

Ausgabe: `src-tauri/target/release/bundle/{deb,appimage}` unter Linux, `src-tauri/target/release/bundle/{nsis,msi}` unter Windows (laufende Dev-Instanz vorher beenden). Zur Prüfung die erzeugten Dateien kontrollieren und installiertes Paket oder AppImage starten.

Nach dem Release-Build die Programmdatei auf Benutzerpfade des Build-Rechners prüfen (Bash oder PowerShell, Projektverzeichnis):

```bash
npm run check-paths
```

Ohne Argumente wird `src-tauri/target/release/werkterm` geprüft (unter Windows `werkterm.exe`); andere Dateien oder Verzeichnisse, etwa ein entpacktes AppImage, lassen sich nach `--` angeben. Pakete (`.deb`, AppImage, `.msi`) sind komprimierte Container und werden nicht direkt durchsucht. Erfolg: Ausgabe `check-paths: 0 user paths in <n> file(s)`, Exit-Code 0; bei Funden ist der Exit-Code 1.

Tests, Bash:

```bash
cargo test --manifest-path src-tauri/Cargo.toml
npm test
```

Beide Befehle sollen erfolgreich enden. Der optionale Live-SSH-Test wird standardmäßig übersprungen und benötigt einen ausdrücklich konfigurierten Testserver.

## Sicherheit

Gespeicherte Anmeldepasswörter liegen ausschließlich im System-Schlüsselbund, nie in Konfigurationsdateien oder Diagnoseprotokollen der Anwendung. Anmeldedialoge halten Geheimnisse während ihrer Verwendung im Speicher; `sessions.json` enthält Einstellungen ohne gespeicherte Passwörter. Ein sudo-Passwort wird ausschließlich an sudo gesendet und nie gespeichert.

Es gibt keine Telemetrie oder automatische Dienstsuche. Verbindungen dienen den vom Nutzer konfigurierten SSH-Zielen/Jump hosts, Telnet-Zielen, Tunnel-Listenern/weitergeleiteten Zielen, im Zertifikatswerkzeug eingetragenen Nginx-Proxy-Manager-Instanzen und dort geprüften TLS-Servern; Autostart-Tunnel können sich beim Start verbinden. Telnet ist unverschlüsselt.

Werkterm prüft Hostschlüssel anhand von `known_hosts` und fragt bei unbekannten Schlüsseln nach einer Bestätigung des SHA256-Fingerabdrucks. Bei einem geänderten Schlüssel zeigt eine Warnung die gespeicherten Fingerabdrücke und den neuen an. Zur Wahl stehen Abbrechen, Ersetzen der bisherigen Schlüssel und zusätzliches Aufnehmen des neuen. Bei einem widerrufenen Schlüssel bricht Werkterm die Verbindung immer ab.

Sitzungsprotokolle/Exporte enthalten angezeigten Terminaltext; Makros speichern aufgezeichneten Text im Klartext. Geheimnisse deshalb weder aufzeichnen noch in diese Ausgaben schreiben lassen. Die Makrowiedergabe umgeht bewusst die Einfüge-Rückfrage.

## Technischer Überblick

Das Rust-Backend verwendet Tauri 2, `russh`, `russh-sftp`, `portable-pty`, `keyring` und `serialport`. Commands bearbeiten Anfragen; Tauri-Channels übertragen Terminalbytes und Transferfortschritt. React nutzt xterm.js und CodeMirror 6 einschließlich `@codemirror/merge` für Vergleiche. Siehe [Architektur](docs/architektur.md).

## Bekannte Einschränkungen

- In der experimentellen Wayland-Sitzung von Cinnamon (Linux Mint) kommen aus dem Dateimanager gezogene Dateien nicht bei Werkterm an; die Oberfläche liefert dort keine Ablege-Ereignisse. Dann den Upload-Knopf oder die normale (X11-)Cinnamon-Sitzung verwenden.
- Ordnerübertragungen überspringen symbolische Links im Ordner und sind auf 10.000 Einträge und 32 Ebenen begrenzt. Jede Datei ist eine eigene Übertragung; viele kleine Dateien dauern daher deutlich länger als eine große. Wird ein Ordner auf dem Server während der Übertragung durch einen symbolischen Link ersetzt, wird das nicht erkannt. Downloads unter Windows überspringen Namen, die Windows nicht speichern kann (z. B. `a:b`, `nul.txt`, Punkt am Ende), und lehnen Ordner ab, deren Namen sich nur in der Groß-/Kleinschreibung unterscheiden.
- Die automatische entfernte OSC-7-Einrichtung unterstützt nur Bash; andere Shells benötigen eigene Integration. Das Echo des eingespielten Befehls wird nach Ausführung gelöscht.
- Der Remote-Konfliktschutz im Editor nutzt Dateigröße und sekundengenaue Änderungszeit: Gleich große Änderungen innerhalb einer Sekunde können unbemerkt bleiben. Lokale Dateien werden zusätzlich anhand ihrer Identität und genauerer Zeitstempel geprüft.
- Der Editor unterstützt ausschließlich UTF-8-Text bis 10 MiB. Gemischte Zeilenenden müssen vor dem Speichern ausdrücklich vereinheitlicht werden.
- Auch wenn für einen Host in `known_hosts` nur ein anderer Schlüsseltyp gespeichert ist, erscheint die Warnung vor einem geänderten Schlüssel. Den neuen Fingerabdruck vor dem Ersetzen oder Hinzufügen unabhängig prüfen.
- Datenordner: Bearbeiten zwei Geräte gleichzeitig dieselbe Sitzung, gewinnt die zuletzt gespeicherte Fassung, oder der Sync-Client legt eine Konfliktkopie an. Designs werden bei externen Änderungen nicht neu geladen.
- Exec-Listing benötigt GNU-kompatible Werkzeuge und bietet keine SFTP-Schreibaktionen/Transfers.
- Secret Service oder Sitzungs-D-Bus können insbesondere unter WSL fehlen; gespeicherte Passwortoperationen melden dann einen Fehler.
- Administrator-Tabs unter Windows gibt es nur bei einer Installation für alle Benutzer (MSI in Program Files); sie werden beim Start nicht wiederhergestellt.
- Mit „Tab umbenennen“ vergebene Namen gelten nur für die offene Sitzung; Logdateinamen, zuletzt verwendete Verbindungen und wiederhergestellte Tabs behalten den automatischen Namen.
- Herausziehen von Dateien aus dem Dateibrowser startet unter manchen Wayland-Desktops nicht; die App meldet das dann.
- Windows: „Follow Terminal Folder“ funktioniert in PowerShell- und WSL-Tabs, noch nicht in Command-Prompt-Tabs. „Pfad ins Terminal einfügen“ nutzt bei SSH zu einem Windows-OpenSSH-Server oder einer csh/tcsh-Login-Shell POSIX-Quoting.
- Windows-/WSL-Entwicklung: PowerShell-UNC-Verzeichnislisting ist nicht bestätigt.
- AppImage vor 1.0.0 ohne GStreamer-Plugins: siehe „Linux: Darstellungsprobleme / schwarzes Fenster“.
- Die Linux-Seriell-Berechtigungshilfe benötigt noch einen Gerätetest in der paketierten Anwendung. STATUS.md nennt außerdem die SSH-Schließen-Rückfrage auf Fensterebene als manuell zu prüfen.

## Ausblick

Geplante Arbeiten stehen als GitHub-Issues in den [Meilensteinen](https://github.com/werklade/werkterm/milestones) (offen: 2.0.0). Den Stand zeigt der GitHub-Issue-Status (Backlog, Todo, In progress, In review, Done); Fehler und Funktionen unterscheidet der Issue-Typ. Fertige, noch nicht veröffentlichte Änderungen stehen unter „Unreleased“ in der [CHANGELOG.md](CHANGELOG.md). Funktionswünsche: [neues Issue](https://github.com/werklade/werkterm/issues/new/choose).

Geplant: RDP/VNC für 2.0.0 ([Issue #47](https://github.com/werklade/werkterm/issues/47)).

Zurückgestellt: Tabs ablösen, Popup-Konsole, Mosh.

Nicht geplant: Master-Passwort (stattdessen System-Schlüsselbund), mitgeliefertes X11/Cygwin, Netzwerk-/Port-Scanner, Paketmitschnitt und vorerst Wake on LAN.

## Lizenz

GPL-3.0-or-later; siehe [LICENSE](LICENSE).

Drittanbieter-Grafiken: Tabler Icons (MIT; [Lizenz](src/assets/icons/LICENSE-tabler-icons.txt)); Debian Open Use Logo, Copyright Software in the Public Interest, Inc., unter LGPL-3.0-or-later oder CC BY-SA 3.0. Debian ist eine eingetragene Marke von SPI. Werkterm steht in keiner Verbindung zum Debian-Projekt; das Logo kennzeichnet ausschließlich Debian-Hosts. Siehe [Grafiknachweise](src/assets/icons/README.md).

Drittanbieter-Schrift: Symbols Nerd Font Mono 3.5.1 aus [Nerd Fonts](https://github.com/ryanoasis/nerd-fonts), unverändert als Ersatzschrift für Terminalsymbole mitgeliefert (MIT; [Lizenz](src/assets/fonts/nerd-fonts/LICENSE-nerd-fonts.txt)). Die enthaltenen Symbolsätze behalten ihre eigenen Lizenzen (MIT, Apache-2.0, CC BY 4.0, SIL OFL 1.1, Unlicense); alle Lizenztexte stehen in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), die auch in jedem Paket neben der Anwendung liegt. Font Awesome und Codicons werden unter CC BY 4.0 genutzt. Logos von Betriebssystemen und anderen Marken in der Schrift gehören ihren Inhabern und erscheinen nur, wenn ein Programm sie ausgibt.

Die Lizenztexte der in Werkterm einkompilierten Rust-Crates und npm-Pakete stehen in [THIRD-PARTY-LIBRARIES.md](THIRD-PARTY-LIBRARIES.md), die ebenfalls in jedem Paket liegt; `npm run third-party` erzeugt sie nach Änderungen an den Abhängigkeiten mit [cargo-about](https://github.com/EmbarkStudios/cargo-about) neu.

Wichtige Bibliotheken sind Tauri, russh, russh-sftp, xterm.js, CodeMirror (einschließlich `@codemirror/merge`), portable-pty, keyring und serialport. Für diese Komponenten gelten ihre jeweiligen Lizenzen.

## Herkunft

Das Projekt wurde mit Unterstützung von Claude Code entwickelt. Für Teilaufgaben wurden außerdem OpenAI Codex CLI, Google Antigravity und lokales Ollama verwendet.
