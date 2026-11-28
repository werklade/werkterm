# Lokale Shells als Administrator (Windows)

Issues #19 und #40. Im Neuer-Tab-Menü steht unter Windows nach jeder PowerShell-Edition und nach
der Eingabeaufforderung ein Eintrag „… (Administrator)“. Werkterm selbst läuft nie mit
Administratorrechten; erhöht läuft nur ein kleiner Helfer pro Tab.

## Ablauf

1. Werkterm erzeugt aus dem System-CSPRNG (`BCryptGenRandom`) einen Pipe-Namen
   `\\.\pipe\werkterm-elevate-<128 Bit hex>` und ein Einmal-Token (256 Bit).
2. Werkterm startet `werkterm-elevate.exe` (liegt neben `werkterm.exe`) per `ShellExecuteExW` mit
   Verb `runas`, `SEE_MASK_NOCLOSEPROCESS`, `SW_HIDE`: normale UAC-Abfrage. Auf der Kommandozeile
   stehen nur Pipe-Name, Werkterm-PID, Token, Größe, Startordner und Shell mit Argumenten – nie
   Zugangsdaten.
3. Der Helfer legt die Pipe an, wartet auf genau einen Client, prüft ihn und startet die Shell in
   einer eigenen ConPTY (`CreatePseudoConsole`). Ein- und Ausgabe, Größe und Exit-Code laufen
   über die Pipe (Format: `src-tauri/elevate/src/protocol.rs`, Typ + Länge + Daten, höchstens
   64 KiB pro Rahmen).
4. Der Tab verhält sich wie jeder lokale Tab und trägt ein Schild-Symbol.

Code: `src-tauri/elevate/` (Crate `werkterm-elevate`: Bibliothek mit Protokoll, Kommandozeile und
Pipe-Code, Binary mit dem Helfer; nur `windows-sys`, kein Tauri), Werkterm-Seite in
`src-tauri/src/pty/elevated.rs`, Profile in `src-tauri/src/shells.rs`.

## Sicherheit der Pipe

- **Der Helfer ist Server, Werkterm Client.** Die erhöhte Seite besitzt das Pipe-Objekt. Wäre
  Werkterm (mittlere Integrität) Server, könnte ein anderer, nicht erhöhter Prozess desselben
  Benutzers den Namen vorher belegen; der erhöhte Helfer würde sich dann als Client mit einem
  fremden Server verbinden (Eingaben/Ausgaben umgeleitet, Identität des erhöhten Clients für
  den Server sichtbar). So herum gilt:
  - `FILE_FLAG_FIRST_PIPE_INSTANCE`, höchstens eine Instanz, `PIPE_REJECT_REMOTE_CLIENTS`: hat
    jemand den Namen vorher angelegt, bricht der Helfer ab (Exit-Code 4).
  - Werkterm prüft mit `GetNamedPipeServerProcessId`, dass der Server genau der gestartete Helfer
    ist, **bevor** das Token gesendet wird. Werkterm hält dabei das Prozess-Handle des Helfers
    offen, die PID kann nicht wiederverwendet werden. Ein Fremd-Server erhält nichts.
  - Der Helfer prüft mit `GetNamedPipeClientProcessId` die übergebene Werkterm-PID (deren Handle
    er ebenfalls offen hält) und danach das Token in konstanter Zeit. Jede Abweichung: trennen,
    beenden, keine Shell.
  - DACL: `D:P(A;;0x12019b;;;<Benutzer-SID>)S:(ML;;NW;;;ME)` – nur der Benutzer, kein Everyone,
    keine Authenticated Users, keine Administratoren; ohne `FILE_CREATE_PIPE_INSTANCE`,
    `WRITE_DAC`, `WRITE_OWNER`. Werkterm öffnet mit `SECURITY_IDENTIFICATION` und nur
    Lese-/Schreibrechten.
- **Kein dauerhafter Broker.** Ein Helfer pro Tab. Er endet mit der Shell, wenn Werkterm die Pipe
  schließt (Tab zu) oder wenn der Werkterm-Prozess endet. Die Shell und alle ihre Kindprozesse
  liegen in einem Job-Objekt mit `KILL_ON_JOB_CLOSE`; stirbt der Helfer, sterben sie mit.
  Der Helfer liest die Pipe immer weiter (ein eigener Thread schreibt in die Konsole), damit ein
  geschlossener Tab auch bei hängender Shell erkannt wird. Nimmt die Shell mehr als 16 MiB
  Eingabe nicht ab, endet die Sitzung, statt Eingaben teilweise zu verwerfen.
- **Nur Programme in geschützten Ordnern.** Admin-Einträge gibt es nur für Shells unter
  `%SystemRoot%` und den Program-Files-Ordnern (Pfad mit aufgelösten Links). Eine `pwsh.exe` im
  Benutzerprofil (z. B. Store-Alias unter `%LOCALAPPDATA%`) bekommt keinen Admin-Eintrag: jeder
  Prozess des Benutzers könnte sie austauschen und so später erhöht ausführen. Der Helfer startet
  zudem nur absolute Pfade.
- **Anderes Administratorkonto** (UAC mit fremden Anmeldedaten, z. B. für Standardbenutzer): der
  Helfer läuft dann unter dem anderen Konto, die DACL lässt Werkterm nicht zu; Werkterm meldet
  `PTY_ELEVATE_OTHER_ACCOUNT`. Nicht unterstützt.
- **Grenze:** UAC ist keine Sicherheitsgrenze gegenüber Schadcode, der bereits als derselbe
  Benutzer läuft. Ein solcher Prozess kann Werkterm selbst manipulieren (Speicher, Eingaben).
  Die Pipe-Prüfungen verhindern, dass er sich *ohne* Werkterm-Übernahme über die Pipe in die
  Admin-Shell einklinkt.

## Fehlermeldungen im Tab

| Code | Fall |
|---|---|
| `PTY_ELEVATE_CANCELLED` | UAC-Abfrage abgelehnt |
| `PTY_ELEVATE_HELPER_MISSING` | `werkterm-elevate.exe` fehlt neben `werkterm.exe` |
| `PTY_ELEVATE_OTHER_ACCOUNT` | Helfer läuft unter anderem Konto (Pipe-Zugriff verweigert) |
| `PTY_ELEVATE_REJECTED` | Gegenstelle nicht der erwartete Prozess, Pipe-Name belegt, Token falsch |
| `PTY_ELEVATE_HELPER_EXIT` | Helfer vorzeitig beendet (`{code}` = Exit-Code, siehe `protocol::exit_code`) |
| `PTY_ELEVATE_TIMEOUT` | Keine Pipe/Antwort binnen 30 s nach der UAC-Abfrage |
| `PTY_ELEVATE_SHELL_FAILED` | Shell ließ sich nicht starten (Windows-Fehlertext im Detail) |
| `PTY_ELEVATE_UNSAFE_PATH` | Shell liegt nicht in einem geschützten Ordner |
| `PTY_ELEVATE_LOST` | Helfer während der Sitzung verschwunden (Hinweis im Tab, danach „Sitzung beendet“) |

Admin-Tabs werden beim Start nicht wiederhergestellt (sonst UAC-Abfragen ohne Klick).

Folge des Job-Objekts: Programme, die aus der Admin-Shell gestartet werden (auch
`start notepad`), enden mit dem Tab. Bei normalen lokalen Tabs bleiben sie bestehen.

## Bauen

Plattform: Windows 10/11 x64, Rust (Edition 2024) und Node wie im übrigen Projekt.

- `npm run tauri dev` und `npm run tauri build` (Wrapper `scripts/tauri.mjs`) bauen den Helfer
  vorher mit `cargo build -p werkterm-elevate` (bei `build` mit `--release`) im gemeinsamen
  Workspace-Zielordner. Für `dev` liegt er damit schon in `src-tauri/target/debug/` neben
  `werkterm.exe`.
- Bei `build` kopiert der Wrapper ihn nach
  `src-tauri/binaries/werkterm-elevate-<target-triple>.exe` (git-ignoriert) und setzt
  `bundle.externalBin` per `--config`. NSIS und MSI installieren ihn als
  `werkterm-elevate.exe` neben `werkterm.exe`. In den statischen Konfigurationsdateien steht
  `externalBin` absichtlich nicht: sonst bräche jeder `cargo build`/`cargo test` ohne
  vorgebauten Helfer ab (tauri-build prüft die Datei), und das Linux-Bundle bliebe unberührt.
- Direkt `npx tauri build` statt `npm run tauri build` bündelt den Helfer nicht; die
  Admin-Einträge melden dann `PTY_ELEVATE_HELPER_MISSING`.
- Änderungen am Helfer während `npm run tauri dev`: `cargo build -p werkterm-elevate
  --manifest-path src-tauri/Cargo.toml` erneut ausführen.
- Linux: nichts davon. Das Crate ist Workspace-Mitglied, Werkterm hängt aber nur unter Windows
  davon ab; das Binary meldet auf anderen Systemen nur „Windows only“.

## Tests

- `cargo test --manifest-path src-tauri/Cargo.toml -p werkterm-elevate`: Protokoll (Kodierung,
  Teilrahmen, zu große Rahmen, falsche Seite), Kommandozeile (Rundlauf, Quoting gegen
  `CommandLineToArgvW`), DACL-Text und unter Windows Integrationstests mit dem echten
  Helfer-Binary **ohne** Erhöhung: Shell läuft, Eingabe kommt an, Exit-Code kommt an, Tab zu
  beendet Helfer und Shell, falsches Token, falscher Client, belegter Pipe-Name, zweiter Client,
  DACL der laufenden Pipe, Werkterm stirbt vor dem Verbinden, ungültige Kommandozeile, Shell
  fehlt.
- `cargo test --manifest-path src-tauri/Cargo.toml` (Werkterm): `pty::elevated` fährt den
  kompletten Werkterm-Pfad (write/resize/kill, Exit-Code, Hinweis bei totem Helfer) mit dem
  Helfer als normalem Kindprozess. Der Test braucht den gebauten Helfer
  (`cargo build -p werkterm-elevate`) und wird sonst übersprungen.
- Der Release-Helfer hat keinen Testschalter: Erhöhung ändert nur das Token, unter dem er
  läuft, nicht den Codepfad.

## Von Hand mit UAC prüfen

1. „Eingabeaufforderung (Administrator)“ öffnen, UAC bestätigen: `whoami /groups | find "S-1-16-12288"`
   zeigt die hohe Integrität; Schild im Tab; Umlaute (`echo äöü`) in der System-Codepage.
2. PowerShell 5.1 und 7 (Administrator): `[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators')` ergibt `True`; Ordner folgen (OSC 7) wie im normalen Tab.
3. UAC ablehnen: Meldung „Administratorrechte … abgelehnt“ im Tab, kein Absturz.
4. Tab schließen: im Task-Manager kein `werkterm-elevate.exe`, keine Shell mehr.
5. Werkterm im Task-Manager beenden: Helfer und Shell verschwinden.
6. Fenstergröße ändern: `mode con` zeigt die neue Größe.
7. Standardbenutzer mit fremden Admin-Anmeldedaten: Meldung „Anderes Administratorkonto nicht
   unterstützt“.
8. Installiertes NSIS- und MSI-Paket: `werkterm-elevate.exe` liegt neben `werkterm.exe`.
