# Lokale Shells als Administrator (Windows)

Issues #19 und #40. Im Neuer-Tab-Menü steht unter Windows nach jeder PowerShell-Edition und nach
der Eingabeaufforderung ein Eintrag „… (Administrator)“ – aber nur bei einer Installation für
alle Benutzer (MSI, unter Program Files). Werkterm selbst läuft nie mit Administratorrechten;
erhöht läuft nur ein kleiner Helfer pro Tab.

## Ablauf

1. Werkterm erzeugt aus dem System-CSPRNG (`BCryptGenRandom`) einen Pipe-Namen
   `\\.\pipe\werkterm-elevate-<128 Bit hex>` und ein Einmal-Token (256 Bit).
2. Werkterm prüft unmittelbar vor dem Start erneut, dass `werkterm-elevate.exe` neben
   `werkterm.exe` an einem geschützten Ort liegt (siehe „Vertrauenswürdige Programme“), und
   startet ihn per `ShellExecuteExW` mit Verb `runas`, `SEE_MASK_NOCLOSEPROCESS`, `SW_HIDE`:
   normale UAC-Abfrage.
3. Auf der Kommandozeile stehen nur Pipe-Name, Werkterm-PID, Token, Größe, eine **Shell-ID**
   (`cmd`, `powershell`, `pwsh:<Ordner>`, `pwsh-x86:<Ordner>`, `pwsh-msix:<Paketordner>`) und
   `--osc7 0|1`. Kein
   Programmpfad, keine Argumente, kein Startordner, nie Zugangsdaten. Alles andere lehnt der
   Helfer ab (Exit-Code 2).
4. Der erhöhte Helfer ermittelt den Pfad der Shell selbst, prüft ihn, baut die Argumente selbst
   (dieselben wie für normale Tabs), legt die Pipe an, prüft den Client und startet die Shell in
   einer eigenen ConPTY (`CreatePseudoConsole`). Startordner ist `GetSystemDirectoryW()`
   (System32). Die Shell bekommt einen eigenen Umgebungsblock: die Umgebung des Helfers ohne
   `COR_*`, `CORECLR_*`, `DOTNET_*`, `COMPLUS_*` und `PSModulePath`, dazu `TERM`, `COLORTERM`
   und `NoDefaultCurrentDirectoryInExePath=1`.
5. Ein- und Ausgabe, Größe und Exit-Code laufen über die Pipe (Format:
   `src-tauri/elevate/src/protocol.rs`, Typ + Länge + Daten, höchstens 64 KiB pro Rahmen). Der
   Tab verhält sich wie jeder lokale Tab und trägt ein Schild-Symbol.

Code: `src-tauri/elevate/` (Crate `werkterm-elevate`: Bibliothek mit Protokoll, Kommandozeile,
Shell-IDs, Vertrauensprüfung und Pipe-Code, Binary mit dem Helfer; nur `windows-sys`, kein Tauri),
Werkterm-Seite in `src-tauri/src/pty/elevated.rs`, Profile in `src-tauri/src/shells.rs`.

## Bedrohungsmodell

Angreifer: ein nicht erhöhter Prozess desselben Benutzers (oder mit niedriger Integrität). Er darf
weder Code mit Administratorrechten zum Laufen bringen noch Eingaben in die Admin-Shell schleusen
oder ihre Ausgabe lesen. Nicht abgedeckt: Schadcode, der Werkterm selbst übernimmt (Speicher,
Fenster-Eingaben) – UAC ist dagegen keine Sicherheitsgrenze.

| Angriff | Abwehr |
|---|---|
| Helfer-Datei austauschen | Admin-Einträge nur, wenn der Helfer unter Program Files liegt und Besitzer/DACL von Datei und Ordnerkette nur Administratoren das Ändern erlauben; Prüfung beim Menüaufbau **und** direkt vor dem Start |
| Helfer selbst mit `runas` und eigenem Programm aufrufen („UAC-Waschen“) | Helfer startet nur Shells aus der Allowlist, Pfad selbst ermittelt; Kommandozeile kennt keinen Programmpfad |
| Shell-Datei austauschen oder Umgebungsvariablen umbiegen (`HKCU\Environment`: `ProgramFiles`, `SystemRoot`) | Ordner über `SHGetKnownFolderPath`/`GetSystemDirectoryW`, nie aus Umgebungsvariablen; exakte Orte statt Präfix; Besitzer/DACL-Prüfung |
| Beschreibbare Unterordner von `C:\Windows` (`Tasks`, `Temp`, `spool\drivers\color`) | Keine Präfixprüfung mehr; nur die exakten Orte der Allowlist, jedes Element der Kette geprüft |
| `ping.bat`/`git.exe` im Startordner einschleusen | Startordner System32, `NoDefaultCurrentDirectoryInExePath=1` |
| DLL über `HKCU\Environment` in die erhöhte Shell laden (`COR_PROFILER_PATH`, `CORECLR_*`, `DOTNET_STARTUP_HOOKS`) | Diese Variablen und `PSModulePath` fehlen im Umgebungsblock der Shell |
| Pipe-Namen vorher belegen | Helfer ist Server, `FILE_FLAG_FIRST_PIPE_INSTANCE`, max. eine Instanz; Werkterm prüft `GetNamedPipeServerProcessId` vor dem Token |
| Sich als Erster mit der Pipe verbinden | Helfer prüft `GetNamedPipeClientProcessId` gegen die Werkterm-PID (Handle offen, keine PID-Wiederverwendung) und das Token in konstanter Zeit |
| Pipe öffnen, um den Tab zu blockieren | DACL nur für den Benutzer, Label `S:(ML;;NWNR;;;ME)`: Prozesse niedriger Integrität können weder schreiben noch lesen |

### Warum der Helfer Server ist

Die erhöhte Seite besitzt das Pipe-Objekt. Wäre Werkterm (mittlere Integrität) Server, könnte ein
anderer, nicht erhöhter Prozess desselben Benutzers den Namen vorher belegen; der erhöhte Helfer
würde sich dann als Client mit einem fremden Server verbinden (Eingaben/Ausgaben umgeleitet,
Identität des erhöhten Clients für den Server sichtbar). So herum erhält ein fremder Server nie
das Token, und ein vorher belegter Name bricht den Helfer ab (Exit-Code 4).

DACL der Pipe: `D:P(A;;0x12019b;;;<Benutzer-SID>)S:(ML;;NWNR;;;ME)` – nur der Benutzer, kein
Everyone, keine Authenticated Users, keine Administratoren; ohne `FILE_CREATE_PIPE_INSTANCE`,
`WRITE_DAC`, `WRITE_OWNER`. Werkterm öffnet mit `SECURITY_IDENTIFICATION` und nur
Lese-/Schreibrechten.

## Vertrauenswürdige Programme

`src-tauri/elevate/src/trust.rs`. Ein Programm darf erhöht laufen, wenn

1. es genau an einem dieser Orte liegt (Ordner vom System erfragt):
   - `<System32>\cmd.exe`
   - `<System32>\WindowsPowerShell\v1.0\powershell.exe`
   - `<Program Files>\PowerShell\<Ordner>\pwsh.exe` bzw. `<Program Files (x86)>\…`
     (`<Ordner>`: Buchstaben, Ziffern, `.`, `-`, `_`, nicht mit `.` beginnend, höchstens 32 Zeichen)
   - `<Program Files>\WindowsApps\<Paketordner>\pwsh.exe` (MSIX-Paket aus winget oder Store,
     Issue #44); `<Paketordner>` exakt
     `Microsoft.PowerShell[Preview|-LTS]_<n>.<n>.<n>.<n>_<x64|arm64>__8wekyb3d8bbwe`
   - für den Helfer: irgendwo unter `<Program Files>` bzw. `<Program Files (x86)>`;
2. der Pfad nach Auflösen von Links und Junctions derselbe bleibt;
3. die Datei und jeder Ordner bis einschließlich der Laufwerkswurzel TrustedInstaller, SYSTEM
   oder Administratoren gehört und keinen Zulassungseintrag mit Schreibrechten für jemand
   anderen als TrustedInstaller, SYSTEM, Administratoren, CREATOR OWNER oder die
   Trust-Labels geschützter Windows-Prozesse (`S-1-19-512/1024-4096/8192`; MSIX-Paketordner
   gewähren `S-1-19-512-4096` Schreibrechte, kein normaler Prozess trägt dieses Label) hat. Schreibrechte
   sind für die Datei `FILE_WRITE_DATA`, `FILE_APPEND_DATA`, `FILE_DELETE_CHILD`, `DELETE`,
   `WRITE_DAC`, `WRITE_OWNER`, `GENERIC_WRITE`, `GENERIC_ALL`, `MAXIMUM_ALLOWED`; für Ordner
   zusätzlich `FILE_WRITE_ATTRIBUTES`; für die Laufwerkswurzel nur `FILE_DELETE_CHILD`,
   `WRITE_DAC`, `WRITE_OWNER`, `GENERIC_WRITE`, `GENERIC_ALL`, `MAXIMUM_ALLOWED` (Dateien und
   Ordner anlegen dürfen Authenticated Users auf `C:\` standardmäßig; ein vorhandener Ordner
   lässt sich damit nicht ersetzen). Nur vererbbare Einträge (inherit-only) zählen für das Objekt selbst nicht;
   unbekannte Eintragstypen und eine fehlende DACL führen zur Ablehnung. Geprüft wird von oben
   nach unten (Laufwerkswurzel zuerst, Datei zuletzt) und danach der aufgelöste Pfad erneut: Ist
   ein Ordner geprüft, kann darunter ohne Administratorrechte nichts mehr ausgetauscht werden.

Werkterm wendet dieselbe Prüfung beim Menüaufbau und direkt vor der UAC-Abfrage als Vorprüfung
an, der erhöhte Helfer streng vor dem Start. Unterschied: Ordner oberhalb des Programmordners,
deren Sicherheitsbeschreibung der nicht erhöhte Werkterm nicht lesen darf, überspringt nur die
Vorprüfung. Das betrifft `C:\Program Files\WindowsApps` (lesbar nur für Administratoren und
paketierte Apps). Der Helfer prüft ihn erhöht vollständig und bricht ab, wenn er ihn nicht lesen
kann.

### PowerShell 7 als MSIX-Paket

Seit 7.7 gibt es PowerShell offiziell nur noch als MSIX (winget, Store) oder Zip. Werkterm findet
das Paket über den App-Ausführungsalias `%LOCALAPPDATA%\Microsoft\WindowsApps\pwsh.exe`: Es liest
dessen Reparse-Daten (Paketfamilie und Zielpfad), ohne ihn zu öffnen oder zu starten. Diese Daten
sind vom Benutzer änderbar und dienen nur dazu, den Paketordner für den Menüeintrag (mit Version)
zu benennen. Akzeptiert werden die Familien `Microsoft.PowerShell_8wekyb3d8bbwe`,
`Microsoft.PowerShellPreview_8wekyb3d8bbwe` und `Microsoft.PowerShell-LTS_8wekyb3d8bbwe`,
jeweils mit einem Ziel direkt unter `<Program Files>\WindowsApps`.
Das LTS-Paket (7.6, winget) hat eine eigene Paketfamilie. Die Unterstützung wurde nicht mit
einem installierten LTS-Paket getestet. Erhöht gestartet wird nie der Alias, sondern immer
`<Program Files>\WindowsApps\<Paketordner>\pwsh.exe`, das der Helfer selbst bildet und prüft.
PowerShell läuft so ohne Paketidentität; nach einem Update ändert sich der Ordnername mit der
Version, der Menüeintrag folgt beim nächsten Öffnen des Menüs.

### Nur bei Installation für alle Benutzer (MSI)

Das NSIS-Paket installiert für den aktuellen Benutzer (`installMode: currentUser`, nötig für den
Updater) nach `%LOCALAPPDATA%\Programs\Werkterm`. Dort könnte jeder Prozess des Benutzers
`werkterm-elevate.exe` austauschen; nach dem erwarteten UAC-Klick liefe dann fremder Code
erhöht. Deshalb zeigt Werkterm Admin-Einträge nur, wenn der Helfer die Prüfung oben besteht
(praktisch: MSI-Installation unter `C:\Program Files\Werkterm`). Sonst steht in Neuer-Tab-Menü und
Terminal-Menü der Hinweis „Administrator-Tabs nur bei Installation für alle Benutzer (MSI)“.

Entwicklung: Debug-Builds akzeptieren mit `WERKTERM_DEV_UNTRUSTED_HELPER=1` einen Helfer außerhalb
von Program Files (z. B. `npm run tauri dev` aus dem Quellordner). Release-Builds prüfen immer.

## Lebensdauer

- Kein dauerhafter Broker: ein Helfer pro Tab. Er endet mit der Shell, wenn Werkterm die Pipe
  schließt (Tab zu) oder wenn der Werkterm-Prozess endet. Shell und Kindprozesse liegen in einem
  Job-Objekt mit `KILL_ON_JOB_CLOSE`; stirbt der Helfer, sterben sie mit.
- Der Helfer liest die Pipe immer weiter (ein eigener Thread schreibt in die Konsole), damit ein
  geschlossener Tab auch bei hängender Shell erkannt wird. Nimmt die Shell mehr als 16 MiB
  Eingabe nicht ab, endet die Sitzung, statt Eingaben teilweise zu verwerfen.
- Folge des Job-Objekts: Programme, die aus der Admin-Shell gestartet werden (auch
  `start notepad`), enden mit dem Tab.
- Admin-Tabs werden beim Start nicht wiederhergestellt (sonst UAC-Abfragen ohne Klick).

## Bekannte Grenzen

- **Profilskripte und AutoRun laufen erhöht.** PowerShell lädt die Profile des Benutzers
  (`$PROFILE`, in `Dokumente`), cmd führt `AutoRun` aus `HKCU\Software\Microsoft\Command
  Processor` aus – beides vom Benutzer änderbar. Das ist dasselbe Verhalten wie bei „Als
  Administrator ausführen“ in Windows selbst; Werkterm setzt bewusst kein `-NoProfile`/`/D`, damit
  sich die Admin-Shell wie gewohnt verhält.
- **Anderes Administratorkonto** (UAC mit fremden Anmeldedaten, z. B. für Standardbenutzer): der
  Helfer läuft unter dem anderen Konto, die DACL lässt Werkterm nicht zu; Meldung
  `PTY_ELEVATE_OTHER_ACCOUNT`. Nicht unterstützt.
- **Geerbter Benutzer-`PATH`.** Die Shell erbt `PATH` aus dem Benutzerprofil (inkl.
  `HKCU\Environment`). Ein dort vorangestellter, vom Benutzer beschreibbarer Ordner kann
  Programme unterschieben, die man in der Admin-Shell per Namen aufruft (z. B. `git`). Werkterm
  lässt `PATH` bewusst unverändert, wie Windows selbst bei „Als Administrator ausführen“.
- **Keine Abwehr gegen Übernahme von `werkterm.exe`.** Die Prüfung des Helfers läuft im nicht
  erhöhten Werkterm. Schadcode desselben Benutzers, der sich in `werkterm.exe` einklinkt (oder
  Werkterm ersetzt, wo es beschreibbar ist), kann einen eigenen Helfer starten oder die Admin-Shell
  über die Oberfläche bedienen. Das schließt nur eine Authenticode-Signatur von Helfer und
  Werkterm: UAC zeigt dann den Herausgeber, und ein fremdes Programm fiele im Dialog auf. Die
  Signatur ist vorerst nicht Teil dieses Schritts; bis dahin zeigt UAC „Unbekannter
  Herausgeber“.

## Fehlermeldungen im Tab

| Code | Fall |
|---|---|
| `PTY_ELEVATE_CANCELLED` | UAC-Abfrage abgelehnt |
| `PTY_ELEVATE_HELPER_MISSING` | `werkterm-elevate.exe` fehlt neben `werkterm.exe` |
| `PTY_ELEVATE_HELPER_UNTRUSTED` | Helfer liegt an einem vom Benutzer änderbaren Ort (Prüfung direkt vor dem Start) |
| `PTY_ELEVATE_UNSAFE_PATH` | Shell nicht in der Allowlist oder Datei/Ordner änderbar |
| `PTY_ELEVATE_OTHER_ACCOUNT` | Helfer läuft unter anderem Konto (Pipe-Zugriff verweigert) |
| `PTY_ELEVATE_REJECTED` | Gegenstelle nicht der erwartete Prozess, Pipe-Name belegt, Token falsch |
| `PTY_ELEVATE_HELPER_EXIT` | Helfer vorzeitig beendet (`{code}` = Exit-Code, siehe `protocol::exit_code`) |
| `PTY_ELEVATE_TIMEOUT` | Keine Pipe/Antwort binnen 30 s nach der UAC-Abfrage |
| `PTY_ELEVATE_SHELL_FAILED` | Shell ließ sich nicht starten oder bestand die Prüfung im Helfer nicht (Windows-Fehlertext im Detail) |
| `PTY_ELEVATE_LOST` | Helfer während der Sitzung verschwunden (Hinweis im Tab, danach „Sitzung beendet“) |

## Bauen

Plattform: Windows 10/11 x64, Rust (Edition 2024) und Node wie im übrigen Projekt.

- `npm run tauri dev` und `npm run tauri build` (Wrapper `scripts/tauri.mjs`) bauen den Helfer
  vorher mit `cargo build -p werkterm-elevate` im gemeinsamen Workspace-Zielordner, im selben
  Profil wie `werkterm.exe` (`build`: release außer mit `--debug`; `dev`: debug, mit `--release`
  release). Für `dev` liegt er damit neben `werkterm.exe`.
- Bei `build` kopiert der Wrapper ihn nach
  `src-tauri/binaries/werkterm-elevate-<target-triple>.exe` (git-ignoriert) und setzt
  `bundle.externalBin` per `--config`. NSIS und MSI installieren ihn als `werkterm-elevate.exe`
  neben `werkterm.exe`. In den statischen Konfigurationsdateien steht `externalBin` absichtlich
  nicht: sonst bräche jeder `cargo build`/`cargo test` ohne vorgebauten Helfer ab, und das
  Linux-Bundle bliebe unberührt.
- Direkt `npx tauri build` statt `npm run tauri build` bündelt den Helfer nicht.
- Änderungen am Helfer während `npm run tauri dev`: `cargo build -p werkterm-elevate
  --manifest-path src-tauri/Cargo.toml` erneut ausführen.
- Linux: Werkterm nutzt aus dem Crate nur die plattformneutralen Teile (PowerShell-Argumente);
  das Binary meldet auf anderen Systemen nur „Windows only“.

## Tests

- `cargo test --manifest-path src-tauri/Cargo.toml -p werkterm-elevate`: Protokoll, Kommandozeile
  (Rundlauf, Ablehnung von Programmpfad/`--cwd`/`--`/Pfad als Shell-ID, Quoting gegen
  `CommandLineToArgvW`), Shell-IDs, Vertrauensregeln (Besitzer, Schreibrechte, inherit-only,
  unbekannte Einträge, Kette bis zum Known Folder) und unter Windows: echte Prüfung von
  System32-Shells, Ablehnung von Benutzerdateien und `C:\Windows\Tasks`/`Temp`, Known Folders;
  Integrationstests mit dem echten Helfer **ohne** Erhöhung (Shell läuft in System32 mit
  `NoDefaultCurrentDirectoryInExePath=1`, Eingabe, Exit-Code, Tab zu, falsches Token, falscher
  Client, belegter Pipe-Name, zweiter Client, DACL, Werkterm stirbt, ungültige Kommandozeile,
  fehlende Shell). MSIX: Paketordner-Parser (Durchlauf, falsche Publisher-ID, falsche
  Architektur, Zusatzzeichen), Reparse-Daten des Alias, Ordnerzuordnung und – nur wenn das
  PowerShell-MSIX auf dem Rechner installiert ist, sonst übersprungen – Alias → Paket →
  Vorprüfung, strenge Prüfung unerhöht abgelehnt.
- `cargo test --manifest-path src-tauri/Cargo.toml` (Werkterm): Profile ↔ Shell-ID,
  `pty::elevated` fährt den Werkterm-Pfad (write/resize/kill, Exit-Code, Hinweis bei totem
  Helfer) mit dem Helfer als normalem Kindprozess und prüft, dass ein Helfer im Quellbaum nicht
  vertraut wird. Braucht den gebauten Helfer (`cargo build -p werkterm-elevate`); mit
  `WERKTERM_REQUIRE_ELEVATE_HELPER=1` (CI) schlägt der Test ohne Helfer fehl statt zu
  überspringen.

## Von Hand mit UAC prüfen

Voraussetzung: MSI installiert (`C:\Program Files\Werkterm`).

1. NSIS-Installation (pro Benutzer): keine Admin-Einträge, Hinweis „Administrator-Tabs nur bei
   Installation für alle Benutzer (MSI)“ in Neuer-Tab- und Terminal-Menü.
2. MSI: `werkterm-elevate.exe` neben `werkterm.exe`; Admin-Einträge erscheinen.
3. „Eingabeaufforderung (Administrator)“, UAC bestätigen: `whoami /groups | find "S-1-16-12288"`
   zeigt die hohe Integrität; `cd` zeigt `C:\Windows\System32`;
   `echo %NoDefaultCurrentDirectoryInExePath%` zeigt `1`; Schild im Tab; Umlaute in der
   System-Codepage.
4. PowerShell 5.1, PowerShell 7 (MSIX aus winget) und, falls vorhanden, PowerShell 7 (MSI)
   als Administrator:
   `[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)`
   (nicht den Gruppennamen als Text: er ist übersetzt, auf deutschem Windows liefert `'Administrators'` immer `False`)
   ergibt `True`; Ordner folgen (OSC 7) wie im normalen Tab.
5. UAC ablehnen: Meldung „Administratorrechte … abgelehnt“ im Tab, kein Absturz.
6. Helfer direkt aufrufen: `Start-Process "C:\Program Files\Werkterm\werkterm-elevate.exe" -Verb RunAs -ArgumentList '-- C:\Windows\notepad.exe'`
   nach UAC: kein Notepad (Exit-Code 2).
7. Tab schließen: im Task-Manager kein `werkterm-elevate.exe`, keine Shell mehr. Werkterm im
   Task-Manager beenden: Helfer und Shell verschwinden.
8. Fenstergröße ändern: `mode con` zeigt die neue Größe.
9. Standardbenutzer mit fremden Admin-Anmeldedaten: Meldung „Anderes Administratorkonto nicht
   unterstützt“.
