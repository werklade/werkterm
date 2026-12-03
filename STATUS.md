# STATUS – Werkterm

Stand: 2026-12-02

Einzelheiten stehen in der Git-Historie und im CHANGELOG.

## Erledigt
- Terminals: lokal (PowerShell bzw. `$SHELL`, WSL-Tab), SSH, Telnet, seriell; Split-Ansicht (1/2/4), MultiExec,
  Sitzungs-Logging, Terminal-Kontextmenü, Einfügen mit Rückfrage (Auswahl merkbar: Tab, Profil, dauerhaft),
  Terminal-Zoom (Strg+Mausrad, Zwei-Finger-Geste).
- SSH (russh, russh-sftp): eine Verbindung mit Shell- und SFTP-Kanal, Exec-Fallback ohne SFTP, Hostkey-Prüfung gegen
  known_hosts, Agent/Schlüssel/Passwort, Passwörter nur im OS-Schlüsselbund, Sprungserver (bis 5 Hops), Tunnel-Manager
  (-L/-R/SOCKS5), Monitoring-Leiste.
- SFTP-Browser: folgt OSC 7, Download/Upload mit Warteschlange, Neu/Löschen, chmod (rekursiv), sudo-Modus.
- Editor (CodeMirror 6): Farbcode-Hinterlegung, Zeilenenden-Umschalter, BOM-/Kodierungserhalt, Konfliktschutz,
  Dateien und Ordner vergleichen.
- Sitzungen: Ordnerbaum, Mehrfachauswahl, Import aus MobaXterm und WindTerm, Export/Import als werkterm-sessions v1.
- Makros: Aufnahme, Editor, Abspielen, Tastenkürzel.
- Designs und Icon-Sets (Werklade Dunkel/Hell, Editor, Export/Import, bereinigter SVG-Import); Quelle: Repo
  `werklade/design`.
- Datenordner wählbar (auch Cloud-Ordner): Sitzungen, Tunnel, Makros, Einstellungen, Designs, Icon-Sets;
  Passwörter und Cache bleiben lokal.
- Sprachpakete Deutsch und Englisch (Etappen A–D): eigenes Lookup `src/i18n/`, Backend-Meldungen als `ui_error`-Codes.
- Update-Prüfung (Hilfe > Nach Updates suchen, optional beim Start) und Selbst-Update über tauri-plugin-updater gegen
  pkg.werklade.de; NSIS, MSI und AppImage Ende zu Ende getestet.
- Verteilung: APT-Repo, `install/werklade-apt-setup.sh`, AppStream-Metainfo im .deb, AppImage mit GStreamer-Plugins
  (kein `GST_PLUGIN_PATH_1_0` mehr nötig), Release-Ablauf per CI.
- Releases: 0.1.0–0.1.8 als Pre-releases im archivierten Repo; 1.0.0 am 2026-11-15 als erstes öffentliches Release.
  Das Repo `werklade/werkterm` ist seit 2026-11-15 öffentlich (bereinigte Historie); Rulesets schützen `main` und die
  Tags `v*`.
- 1.1.0 (2026-11-16, stable): schwarzes Fenster mit nouveau behoben (#2, #21, vom Tester mit 1.0.3 bestätigt, .deb und
  AppImage), Einstellungen mit vertikalen Tabs (#16), formatierte Release-Notizen (#17), klare Meldung ohne grafische
  Sitzung (#22), OSC-7-Echo (#8).
- 1.3.0 (2026-11-21, stable, Run 44910780684): Sitzungsliste ordnen (#1), Designs/Icon-Sets neu laden (#3), Teilkopie
  zurückbauen (#4), Einfüge-Auswahl je Sitzung (#5), Oberflächengröße (#6), Ordner übertragen (#11), Enter im
  Einfüge-Dialog (#20), SSH-Optionen (#23), Hinweise nach Zeitüberschreitung (#24), Retro-Designs (#25), APT-Testkanal
  (#15/#26), Pinch unter Linux (#27), Drop auf HiDPI (#28), Transferleiste (#29), Beschriftungen bei 150 % (#30),
  „Sitzung“ im Einfüge-Dialog (#31), Umbenennen (#33), Mehrfachauswahl (#34). Testbuilds 1.2.1–1.2.8 vorab;
  Server-Sicherung vor dem Release (`werklade-pkg-2026-11-21-1.3.0.tar.gpg`). Bestätigte Issues geschlossen; GitHub-Release v1.3.0 (Latest) angelegt, Anhänge per sha256sum geprüft.
- Release-Notizen im Update-Dialog formatiert (eigener kleiner Markdown-Parser, ohne HTML, ohne Links); Issue-Vorlagen
  für Fehler und Funktionswünsche auf GitHub.

## In Arbeit
- #10 (AppStream-Screenshots und DEP-11): werkterm-Teil auf `main` (efa24c9, Screenshots und Metainfo 461908d),
  Server-Teil in werklade/packages gepusht (94695b3, 4da751d). Am 2026-12-03 auf dem VPS eingespielt (Nutzer: Hook,
  Publish-Skript, `DebIndices` in beiden Distributionen, nginx-Location `/<produkt>/media/`) und Daten für `test`
  und `stable` hochgeladen; von außen geprüft (Bilder identisch, InRelease signiert, alle DEP-11-Prüfsummen ok).
  Offen: Anzeige in GNOME Software/Discover prüfen; die Metainfo im .deb enthält die Screenshots ab dem nächsten
  Release.
- #32 (Drag & Drop im Dateibrowser): Schritt 1 Verschieben (08ceda1) und Schritt 2 Herausziehen (90d05c8) auf
  `main`, Umsetzung Codex, Reviews Codex und code-reviewer eingearbeitet; Windows- und Linux-Clippy, Rust- und
  Vitest-Tests grün. Herausziehen unter Linux mit eigener GTK-Umsetzung (drag-rs kodiert URIs nicht). Mit Testbuild
  1.4.2 vom Nutzer geprüft (2026-12-02), geschlossen.
- Testbuild 1.4.2 (Branch test/1.4.2 = main bis de2eb0e plus Versionscommit, Run 46944076361)
  am 2026-12-02 im Testkanal und in APT `test`, von außen geprüft; Pre-release `test-1.4.2` angelegt. Enthält #32.
  Testbuild 1.4.1 abgelöst: Pre-release, Tag und Branch gelöscht, Link in #51 auf test-1.4.2 umgestellt;
  `downloads/1.4.1` entfernt und 1.4.1 gesperrt (Nutzer).
- #51 (Symlinks auf Ordner im WSL-Dateibrowser): auf `main` (9184e96, 2026-12-02), Umsetzung Codex, Review Codex.
  Unter Windows gegen echte WSL-Links gemessen (absolut, relativ, Kette, nach /mnt/c, defekt, Datei-Link). Mit
  Testbuild 1.4.1 vom Nutzer geprüft (2026-12-02), geschlossen.
- Testbuild 1.4.1 (Branch test/1.4.1 = main bis 74b1eee plus Versionscommit, Run 46932841405) am 2026-12-02 im
  Testkanal und in APT `test`, von außen geprüft (latest.json, SHA256SUMS, MSI und AppImage); Pre-release
  `test-1.4.1` angelegt. Enthält #51 und #56.
- #56 (englischer Menüpfad im Release-Text): auf `main` (8a7f592), geschlossen; sichtbar ab dem nächsten Release-Text.
- Vorbereitung als Issue-Kommentar (2026-12-02): #32, #10 (1.5.0), #47, #13 (2.0.0). #46 ohne Milestone im Backlog.
- #49 (Version und wirksamer Update-Kanal im Fenstertitel): auf `main` (2026-11-30), Vitest, Build und Clippy grün,
  Reviews durch Codex und code-reviewer. In Testbuild 1.3.8 enthalten. Offen: Titel in der App (Windows und Linux) im
  nächsten Testbuild ansehen.
- #48 (Tab-Leiste: schrumpfende Tabs, Pfeile, Mausrad, Tab-Liste; Variante B vom Nutzer abgenommen): auf `main`
  (2026-11-30). Reviews durch Codex und code-reviewer eingearbeitet; Komponente auf einer Testseite in Edge und
  WebKitGTK 2.52 gemessen, Vitest und Build grün. Offen: Handprüfung in der App im nächsten Testbuild (Fokus zurück
  ins Terminal, Touchpad, Oberflächengröße). Mindestbreite 120 statt 96 px, weil der Titel sonst unlesbar war.
- #41, #39, #12: vom Nutzer im Testbuild 1.3.4 bestätigt, Issues am 2026-11-28 geschlossen; kommen mit 1.4.0.
- #42 (Rückfrage vor dem Speichern einer Server-Datei): auf `main` (2026-11-28), Vitest und Rust-Tests grün, Review
  durch Codex und code-reviewer eingearbeitet (Enter auf „Abbrechen“ speichert nicht; sudo-Zeile kommt vom Backend je
  Dokument). Offen: Sichtprüfung in Dunkel/Hell und Fokus unter WebKitGTK im nächsten Testbuild.
- #45 (Dateibrowser: Pfad kopieren, Pfad ins Terminal einfügen auch per Mittelklick, Eigenschaften): auf `main`
  (2026-11-29), Vitest grün, Reviews durch Codex und code-reviewer eingearbeitet. Offen: Mittelklick unter Linux
  (WebKitGTK) von Hand prüfen; Linkziel fehlt (Backend liefert es nicht). #46 (Mit Standardprogramm öffnen) angelegt.
- #44 (PowerShell 7 als MSIX mit Adminrechten): auf `main` (2026-11-29). Shell-ID `pwsh-msix:<Paketordner>`, Helfer
  bildet den Pfad unter WindowsApps selbst und prüft streng; Menü-Vorprüfung überspringt nur den für normale Prozesse
  unlesbaren Ordner WindowsApps; Trust-Label-SIDs S-1-19-512/1024-4096/8192 als Schreiber zulässig. Review eingearbeitet
  (Version aus dem Ordnernamen statt aus dem Alias-Ziel). Nutzer bestätigt mit 1.3.9 (MSI,
  2026-11-30): UAC kommt, Tab ist erhöht (Abfrage per Gruppe `Administratoren` = True), Start in System32 (auch im Dateibrowser).
  LTS-Paketfamilie `Microsoft.PowerShell-LTS`: #52 (auf `main`). Alias wird nur genutzt, wenn kein anderes
  pwsh.exe gefunden wird. MSI von PowerShell 7 gibt es nur noch bis 7.6; dieser Weg ist nicht von Hand geprüft.
- #19/#40 (PowerShell/cmd als Administrator): auf `main` (2026-11-28). Eigener Helfer `werkterm-elevate.exe` (Crate
  `src-tauri/elevate`, Sidecar in NSIS/MSI), Named Pipe nur für den Benutzer, PID- und Token-Prüfung, Allowlist der
  Shells mit Besitzer-/DACL-Prüfung bis zur Laufwerkswurzel, Start in System32, .NET-Ladevariablen gefiltert. Admin-
  Einträge nur bei MSI-Installation (Helfer unter Program Files). Zwei Sicherheitsreviews (code-reviewer) plus Codex
  eingearbeitet. Tests Windows und Linux grün. Offen: UAC-, MSI- und pwsh-Ablauf von Hand nach `docs/elevate.md`
  (Abschnitt „Von Hand mit UAC prüfen“); Code-Signatur von Helfer und Werkterm (ohne sie zeigt UAC „Unbekannter
  Herausgeber“, Schutz gegen Einklinken in werkterm.exe nur mit Signatur).
- #35 ("SSH-Vorgang fehlgeschlagen: Failure: Failure" kurz nach dem Verbinden, Neu laden hilft): auf `main` (2026-11-30).
  Erste Auflistung wird bei SFTP-„Failure“ einmal nach 300 ms wiederholt, Meldung nennt Schritt und Pfad. Gegen echten
  sshd in WSL mit absichtlich gestörter SFTP-Antwort belegt (alt: Fehler, neu: gelingt). Ursache auf dem betroffenen
  Server nicht belegt; schließen, wenn der Fehler in den nächsten Testbuilds ausbleibt.
- #7 (Unterstriche): Ursache bestätigt (Mint 22.3, 1.3.0: bei Zeilenhöhe 1 unsichtbar, bei 1.2 sichtbar), xterm.js
  #4067 – der DOM-Renderer schneidet jede Zeile ab, DejaVu Sans Mono zeichnet `_` unter die Zelle. Fix auf `main`
  (Zeilen dürfen nach unten überstehen, `src/App.css`); vom Tester mit 1.3.1 bestätigt, geschlossen.
- #36 (OSC-7-Einzeiler nur nach Bash-Abfrage) und #37 (richtige Option in der Meldung): vom Tester mit 1.3.1
  bestätigt, geschlossen; ausgeliefert mit dem nächsten Release. #8 am 2026-11-30 vom Nutzer bestätigt und geschlossen.
- #38 (AppImage: lokale Shells erben `LD_LIBRARY_PATH` usw. des AppImage-Starters, `findmnt`/`eza` scheitern unter
  CachyOS): Fix auf `main` in `src-tauri/src/child_env.rs` – Kindprozesse bekommen die Umgebung ohne AppImage-Einträge,
  eigene Einträge bleiben in ihrer Reihenfolge; auch für entpackte AppImages. Unit-Tests plus Test mit echtem
  Kindprozess; in WSL gegen die echte AppRun-Umgebung eines laufenden AppImages geprüft. In Testbuild 1.3.2, wartet auf
  Bestätigung auf CachyOS.
- Testbuild 1.3.1 (2026-11-23, #7, #36, #8, #37): Tester 2026-11-24: Gerät ohne Bash, Bash-Gegenprobe,
  SSH-Optionsmeldung und Unterstriche ok; AlmaLinux/Appliance (#8) noch ohne Ergebnis. Abgelöst durch 1.3.2;
  Branch test/1.3.1 gelöscht, Server-Ordner `downloads/1.3.1` entfernt und gesperrt (2026-11-24).
- Testbuild 1.3.2: abgelöst durch 1.3.3; Branch test/1.3.2 gelöscht (2026-11-24), Server-Ordner `downloads/1.3.2`
  entfernen und sperren steht noch aus (Nutzer, Betriebshandbuch Abschnitt 4).
- Release 1.4.0 (2026-12-02): Tag `v1.4.0` auf b981db2 (Release-Commit), Run 46887086993, alle Jobs grün. Erst im Testkanal,
  nach Freigabe des Nutzers im Kanal `stable` und APT `stable` veröffentlicht; von außen geprüft (updates/ und
  updates-test/latest.json byte-gleich, Pakete samt .sig, .deb-Prüfsumme im APT-Index stable). Sicherung der vorigen
  latest.json (1.3.0) in `%LOCALAPPDATA%\werkterm-publish\backups\werkterm-updates-1.3.0.json`. Pakete in
  `../werkterm-release-1.4.0`. Issues #19, #44, #49, #50, #52, #53 geschlossen (Milestone 1.4.0 vollständig); #35 nach
  1.5.0 verschoben (Fix ausgeliefert, Ursache unbestätigt). GitHub-Release `v1.4.0` auf Wunsch des Nutzers per gh angelegt
  (Latest, Text `github/RELEASE-TEXT-github.md`, Anhänge geprüft). Aufräumen nach der Regel (aktueller und voriger Stable,
  neuester Testbuild bleiben): Server-Ordner `downloads/1.2.0` entfernt und 1.2.0 gesperrt (Nutzer); Pre-release und Tag
  `test-1.3.12` auf GitHub gelöscht (auf Wunsch des Nutzers, war 8a08593), Branch `test/1.3.12` danach ebenfalls gelöscht
  (GitHub und lokal, 2026-12-02); `downloads/1.3.12` entfernt und 1.3.12 gesperrt (Nutzer), weil 1.4.0 im Testkanal steht. Kommentare in #35, #48, #49, #50, #52, #53, #54, #55 verweisen auf v1.4.0. Release-Text nennt den
  deutschen Menüpfad: #56. Tag-Regel „Protect version tags“ wurde beim Push per Admin-Ausnahme umgangen.
- Testbuild 1.3.12 (Branch test/1.3.12 = main bis c9e00d3 plus Versionscommit 8a08593, Run 46872066023, 2026-12-02, alle
  Jobs grün). Im Testkanal und APT `test` veröffentlicht, von außen geprüft (updates-test/latest.json und SHA256SUMS
  byte-gleich, Pakete samt .sig und .deb-Prüfsumme gegen das Artefakt). GitHub-Pre-release `test-1.3.12` angelegt,
  Anhänge geprüft. Enthält zusätzlich #55 (Tabs umbenennen, nur für die offene Sitzung). Pakete in
  `../werkterm-release-1.3.12`. Nutzer bestätigt (2026-12-02): 1.3.12 geprüft,
  alles in Ordnung. Offen: Rückmeldung des Testers zu #55, Server-Ordner `downloads/1.3.11` entfernt und 1.3.11
  gesperrt (Nutzer, 2026-12-02). Hinweise in #35, #48, #49, #50, #52, #53 und #54 verweisen auf test-1.3.12.
- Testbuild 1.3.11 (abgelöst durch 1.3.12; Pre-release, Tag und Branch am 2026-12-02 auf GitHub gelöscht, war 6d7e9b5;
  Branch test/1.3.11 = main bis e9cd312 plus Versionscommit 6d7e9b5, Run 46738416935, 2026-12-01, alle
  Jobs grün). Im Testkanal und APT `test` veröffentlicht, von außen geprüft (updates-test/latest.json und SHA256SUMS
  byte-gleich, Pakete samt .sig und .deb-Prüfsumme gegen das Artefakt). GitHub-Pre-release `test-1.3.11` angelegt,
  Anhänge geprüft. Enthält zusätzlich #54 (Scrollen mit Auswahl). Pakete in `../werkterm-release-1.3.11`. Nutzer
  bestätigt (2026-12-01): 1.3.11 geprüft, alles in Ordnung. Offen: Rückmeldung des Testers zu #54 und #48. Server-Ordner
  `downloads/1.3.10` entfernt und 1.3.10 gesperrt (Nutzer, 2026-12-01). #48 und #54 vom Tester bestätigt und
  geschlossen (2026-12-02).
- Issues (2026-12-01): Type (Bug/Feature) und Priority ersetzen die Labels `bug`, `enhancement` und `prio:*`; Vorlagen
  setzen `type:`. Alte Zuordnung in `../werkterm-issue-labels-backup-2026-12-01.json`.
- #54 (Scrollen mit Auswahl springt zurück, Tester, 1.3.10 AppImage CachyOS): Fix in 1.3.11. Im Labor mit
  WebKitGTK nachgestellt (verlorenes mouseup lässt den xterm-Zeitgeber laufen), mit Fix frei unter X11 und Wayland. Ob
  das beim Tester die Ursache ist, ist offen (Rückfrage in #54). Von Hand prüfen: in ein inaktives Fenster drücken und
  direkt ziehen (Windows, Linux).
- Testbuild 1.3.10 (abgelöst durch 1.3.11; Pre-release, Tag und Branch am 2026-12-01 auf GitHub gelöscht, war 70d9b52;
  Branch test/1.3.10 = main bis 4e182ce plus Versionscommit 70d9b52, Run 46513173753, 2026-11-30, alle
  Jobs grün). Im Testkanal und APT `test` veröffentlicht, von außen geprüft (updates-test/latest.json und SHA256SUMS
  byte-gleich, Pakete samt .sig und .deb-Prüfsumme gegen das Artefakt). GitHub-Pre-release `test-1.3.10` angelegt,
  Anhänge geprüft. Enthält zusätzlich #52 (PowerShell-LTS-MSIX für Admin-Tabs; nicht mit installiertem LTS-Paket geprüft)
  und #53 (doppelter Doppelpunkt bei Windows-Laufwerken). Pakete in `../werkterm-release-1.3.10`. Kandidat für 1.4.0.
  Nutzer bestätigt (2026-11-30): 1.3.10 geprüft, alles in Ordnung. Server-Ordner `downloads/1.3.9` entfernt und
  1.3.9 gesperrt (Nutzer, 2026-11-30). #8, #38, #42 und #45 vom Nutzer bestätigt und
  geschlossen (Milestone 1.4.0). 1.4.0 wartet auf die Rückmeldung zu #48; offen auch #35.
- Testbuild 1.3.9 (abgelöst durch 1.3.10; Pre-release, Tag und Branch am 2026-11-30 auf GitHub gelöscht, war 9741f85;
  Branch test/1.3.9 = main bis 23287fb plus Versionscommit 9741f85, Run 46501226233, 2026-11-30, alle
  Jobs grün). Im Testkanal und APT `test` veröffentlicht, von außen geprüft (updates-test/latest.json und SHA256SUMS
  byte-gleich, Pakete samt .sig und .deb-Prüfsumme gegen das Artefakt). GitHub-Pre-release `test-1.3.9` angelegt, Anhänge
  geprüft. Enthält zusätzlich #50 (WSL-Dateibrowser auf Windows-Laufwerken; Auflistung live in zwei Distributionen
  geprüft). Pakete in `../werkterm-release-1.3.9`. Nutzer bestätigt (2026-11-30): Verzeichnisse und Dateien lesend ok.
  Handprüfung #50 im WSL-Tab (Ubuntu) unter `/mnt/c` bestanden (Nutzer, 2026-11-30): Editor speichert die richtige
  Datei, LF erhalten; Ordnervergleich rekursiv und Inhaltsvergleich in beiden Richtungen. Offen: Rückmeldung zu #35 und #48. Server-Ordner
  `downloads/1.3.8` entfernt und 1.3.8 gesperrt (Nutzer, 2026-11-30). Nicht geprüft: WSL1, virtiofs, Docker-Desktop-Integration.
  Nebenbefund Symlinks: #51.
- Testbuild 1.3.8 (abgelöst durch 1.3.9; Pre-release, Tag und Branch am 2026-11-30 auf GitHub gelöscht, war afb08b7;
  Branch test/1.3.8 = main bis 4e914c5 plus Versionscommit afb08b7, Run 46475302611, 2026-11-30, alle
  Jobs grün). Im Testkanal und APT `test` veröffentlicht, von außen geprüft (updates-test/latest.json und SHA256SUMS
  byte-gleich, Pakete samt .sig und .deb-Prüfsumme gegen das Artefakt). GitHub-Pre-release `test-1.3.8` angelegt, Anhänge
  geprüft. Enthält zusätzlich #49 und #35. Pakete in `../werkterm-release-1.3.8`. Nutzer bestätigt (2026-11-30):
  Version und Kanal stehen im Fenstertitel (Windows MSI; Linux .deb und AppImage, Cinnamon X11), Kanalwechsel in den
  Einstellungen wirkt sofort; in der Wayland-Sitzung Titel, Kanal- und Sprachwechsel ok. Server-Ordner
  `downloads/1.3.7` entfernt und 1.3.7 gesperrt. Offen: Rückmeldung zu #35 und #48.
- Testbuild 1.3.7 (abgelöst durch 1.3.8; Pre-release, Tag und Branch am 2026-11-30 auf GitHub gelöscht, war d08a27e;
  Branch test/1.3.7 = main bis cd85142 plus Versionscommit, Run 46461535154, 2026-11-30, alle Jobs
  grün). Im Testkanal und APT `test` veröffentlicht, von außen geprüft (updates-test/latest.json und SHA256SUMS
  byte-gleich, AppImage/EXE/MSI samt .sig und .deb-Prüfsumme gegen das Artefakt). GitHub-Pre-release `test-1.3.7`
  angelegt, Anhänge geprüft. Enthält zusätzlich #48. Pakete in `../werkterm-release-1.3.7`. Erste Tests des Nutzers in
  der App gut (2026-11-30); Server-Ordner 1.3.6 entfernt, 1.3.5 und 1.3.6 gesperrt. Offen: Rückmeldung zu #48.
- Testbuild 1.3.6 (abgelöst durch 1.3.7; Pre-release, Tag und Branch am 2026-11-30 auf GitHub gelöscht, war abd629f; Branch test/1.3.6 = main bis 8f5668e plus Versionscommit, Run 46301182416, 2026-11-29, alle Jobs
  grün). Im Testkanal und APT `test` veröffentlicht, von außen geprüft (updates-test/latest.json 1.3.6, SHA256SUMS
  byte-gleich mit dem Artefakt). Enthält #44 (PowerShell 7 aus MSIX als Administrator) und #45 (Pfad kopieren/einfügen,
  Eigenschaften). Pakete und Pre-release-Text in `../werkterm-release-1.3.6`. Offen: Handprüfung MSIX-pwsh-Admin-Tab,
  Mittelklick unter Linux; Server-Ordner `downloads/1.3.5` entfernen (Nutzer).
- Testbuild 1.3.5 (abgelöst durch 1.3.6, keine GitHub-Pre-release, Branch test/1.3.5 gelöscht 2026-11-29; war Branch test/1.3.5 = main bis 98079f1 plus Versionscommit, Run 46201606675, 2026-11-29, alle Jobs
  grün; zwei vorherige Läufe scheiterten nur an Tests: Testbinär-Pfad neuerer cargo-Versionen und SID-Alias `LA` des
  CI-Administrators, beides auf `main` behoben). Im Testkanal und APT `test` veröffentlicht, von außen geprüft
  (updates-test/latest.json 1.3.5, AppImage/NSIS/MSI samt .sig gegen SHA256SUMS). Enthält #42 und #19/#40 (Admin-Tabs
  nur bei MSI-Installation). Offen: Handprüfung nach `docs/elevate.md`; Server-Ordner `downloads/1.3.4` entfernen
  (steht schon in `withdrawn`); Branch test/1.3.4 gelöscht.
- Testbuild 1.3.4 (Branch test/1.3.4 = main bis 148bcdc plus Versionscommit, Run 45501951831, 2026-11-24, alle Jobs
  grün): enthält #41 (Schriftauswahl, Schrift-Import) und alles aus 1.3.3. Am 2026-11-24 im Testkanal und in APT `test`
  veröffentlicht, von außen geprüft (updates-test/latest.json und SHA256SUMS byte-gleich, AppImage/EXE/MSI samt .sig
  gegen die Prüfsummen des Artefakts). Wartet auf Rückmeldung.
- Testbuild 1.3.3: abgelöst durch 1.3.4; Branch test/1.3.3 gelöscht (2026-11-24), Server-Ordner `downloads/1.3.3`
  entfernen und sperren steht noch aus (Nutzer, Betriebshandbuch Abschnitt 4).
- Lokale Shells und Monitoring (Meilenstein 1.4.0, 2026-11-24, Branch feature/local-shells-monitor → main): Shell-Auswahl
  unter Windows (pwsh 7, PowerShell 5.1, cmd, WSL-Distributionen; #19/#39/#40 ohne Admin-Teil) und Monitoring-Leiste
  für lokale und WSL-Tabs (#12). Auf dem Entwicklungsrechner jedes Profil echt gestartet; Windows-Messwerte gegen
  `Win32_ComputerSystem.TotalPhysicalMemory` (Bytes) und `TotalVisibleMemorySize` (KiB ×1024) abgeglichen; WSL-Schleife
  endet nach Beenden von `wsl.exe`. Codex- und code-reviewer-Review eingearbeitet. Nicht von Hand in der App geprüft.
  Offen: Admin-Helfer (#19/#40, eigener Schritt), Ziehen im Dateibrowser (#32), Linux-Monitoring lokal von Hand prüfen.
- Umzug des Paket-Servers pkg.werklade.de auf den endgültigen Server: am 2026-11-15 umgeschaltet und abgenommen
  (Downloads, APT, Update-Daten, Veröffentlichen). Veröffentlichen läuft wieder, auch im Testkanal (#16, #8).
  Offen: Beobachtungswoche bis 2026-11-22, danach den alten Server abbauen (Betriebshandbuch im privaten Repo
  `werklade/packages`).

## Offen
Den Stand eines Issues zeigt der GitHub-Status (Backlog, In progress, In review, Done), nicht mehr die Labels
`in progress` und `testing` (gelöscht 2026-11-30).
Geplantes und gemeldete Fehler stehen als GitHub-Issues (aktueller Stand und Meilensteine dort).
- #9 (Systemsprachwechsel im laufenden Programm) am 2026-11-30 als „Not planned“ geschlossen: Windows und GNOME verlangen
  eine Neuanmeldung, unter Mint ebenso beobachtet; Werkterm startet danach neu und liest die Sprache dabei ein.
Hier nur, was nicht öffentlich geführt wird:
- Setup-Skript `install/werklade-apt-setup.sh` als root auf frischem System testen.
- Von Hand prüfen: Datenordner (Ersteinrichtung, Wechsel, nicht erreichbar, zwei Geräte mit Cloud-Ordner, UNC unter
  Windows); Rückfrage beim Schließen des Fensters; Seriell-Berechtigungshilfe (Linux) mit echtem Gerät.
- Zurückgestellt: Tab ablösen, Popup-Konsole, Mosh/RDP/VNC. Nicht geplant: Master-Passwort, X11/Cygwin, Port-Scanner,
  Paketmitschnitt, Wake on LAN.

## Bekannte Fehler / Einschränkungen
- Hostkey: Hat known_hosts für einen Host nur Schlüssel eines anderen Typs, wird das als „geändert“ abgelehnt
  (strenger als OpenSSH). Abhilfe: alten Eintrag mit `ssh-keygen -R` entfernen.
- Der SSH-Einzeiler für OSC 7 funktioniert nur mit Bash auf dem Server (wird nur nach erfolgreicher Bash-Abfrage
  gesendet, #36); sein Echo ist einmal sichtbar.
- Windows-Monitoring: Bei mehr als 64 logischen Prozessoren zählt `GetSystemTimes` nur die Prozessorgruppe des
  Sampler-Threads. Store-Installationen von PowerShell 7 zeigen keine Versionsnummer (App-Alias ohne Versionsressource).
- Windows: Schließen eines lokalen Tabs meldet intern „os error 0“ beim Beenden der PTY (schon vor 1.4.0, wird im
  Frontend verworfen, ohne sichtbare Folge).
- UNC-Pfade (`\\server\share`) im PowerShell-Tab: OSC 7 wird gesendet, lokales Listing nicht getestet.
- Der WSL-Tab startet die Standard-Distribution, nicht eine wählbare.
- Vite-Warnung: Bundle > 500 kB (xterm); unkritisch.
- Windows: NSIS und MSI nicht auf einem Rechner mischen; das MSI übernimmt den NSIS-Installationsordner und
  überschreibt dessen `werkterm.exe`, beide Einträge stehen dann in „Installierte Apps“.
- Windows: Nach einem Update mit neuem App-Icon zeigt die Taskleiste evtl. das alte Icon (Icon-Cache). Abhilfe:
  `ie4uinit.exe -show`, sonst Explorer neu starten oder ab- und anmelden. Gehört in jeden Release-Text mit
  Icon-Änderung.

## Nächster Schritt
- Release 1.2.0 (#14 Update-Kanal) am 2026-11-20 veröffentlicht: CI-Lauf 44736285252, pkg.werklade.de test und
  stable, APT; ausgelieferte Dateien von außen gegen das CI-Artefakt geprüft. Vorher Server-Sicherung (Handbuch
  Abschnitt 1) lokal verschlüsselt abgelegt, nicht auf dem VPS. GitHub-Release v1.2.0 (Latest) angelegt. Offen:
  echter Update-Test 1.1.0 -> 1.2.0 und Rückwechsel Test -> Stable (Downgrade) unter NSIS/MSI/AppImage; #14 ist
  geschlossen.
- Testbuild 1.2.1 (Branch test/1.2.1 = main bis 67d4eb9 plus Versionscommit, Run 44747338745) am 2026-11-20 im
  Testkanal, von außen geprüft. Enthält #20 (Enter im Einfüge-Dialog), #23 (eigene SSH-Optionen `-o`), #24
  (Hinweise nach Zeitüberschreitung), alle geschlossen. Test-Branch nicht mergen, nach den Tests löschen.
- Testbuild 1.2.2 (Branch test/1.2.2 = main bis 56d0cbd plus Versionscommit, Run 44789860229) am 2026-11-20 im
  Testkanal und erstmals in APT `test`, von außen geprüft (latest.json, AppImage, NSIS, MSI, .deb-Prüfsumme).
  Enthält zusätzlich #25 und #26. Ersetzt 1.2.1 als Testbuild; Branch test/1.2.1 und Download 1.2.1 können weg.
- Testbuild 1.2.3 (Branch test/1.2.3 = main bis 366f35e plus Versionscommit, Run 44805811326, Versuch 2 nach
  hängendem Ubuntu-Spiegel) am 2026-11-20 im Testkanal und in APT `test`, von außen geprüft. Enthält das
  eigenständige Retro-Verhalten (#25). Ersetzt 1.2.2.
- Server-Downloads aufgeräumt (2026-11-20, neue Regel: aktuelle stabile, vorherige stabile, neuester Test):
  bleiben 1.1.0, 1.2.0, 1.2.3; 0.1.8–1.0.3, 1.2.1, 1.2.2 entfernt und in `withdrawn` gesperrt; Test-Branches
  1.2.1 und 1.2.2 gelöscht.
- #26 APT-Test-Kanal: Server am 2026-11-20 ausgerollt (APT-Distribution `test`, Forced Command `deb-test`,
  Sicherungen `*.bak-2026-11-20-1718` auf dem VPS); 1.2.1-.deb liegt in `test`, APT wählt bei `Suites: stable test`
  1.2.1 (in WSL mit isolierter APT-Konfiguration geprüft, nichts installiert). App-Hinweis mit Befehlen und
  `publish-pkg` (Kanal test lädt das .deb per `deb-test`) committet, kommt mit dem nächsten Testbuild.
- #25 (drei Retro-Designs): nach Rückmeldung zu 1.2.2 eigenständiges Verhalten je Design statt der normalen
  Tux-Simulation (Vorschau `tmp/retro-behaviour-preview.html` abgenommen), committet, Tests grün, kommt mit 1.2.3.
  Offen: Sichtprüfung in der laufenden App (Windows und Linux); Kopien eines Retro-Designs bekommen keinen Retro-Tux;
  Tux-Anzahl aus den Einstellungen wirkt in Retro-Designs nicht.
  v3 (Vorschau `tmp/retro-behaviour-preview-v3.html` abgenommen) im Testbuild 1.2.4 (Branch test/1.2.4 = main bis
  5b93c33 plus Versionscommit, Run 44827585454, 2026-11-20, Testkanal und APT `test`, von außen geprüft): Ebenen über
  2 Zeilen (Gerüst, Hüpfer-Bricks, Lemminge-Erdreich mit Stahl), drei Grabarten, Kletterer, eigener Abgang je
  Design bei Aktivität (< 1 s). Zeichnen und Abgangsphase ohne automatische Tests.
- Im Meilenstein 1.1.0 ist nur noch #22 offen (ausgeliefert, wartet auf Bestätigung).
- #22 (Meldung ohne grafische Sitzung): in WSL geprüft, geschlossen.
- #8 OSC-7-Echo: geschlossen (2026-11-30, Nutzer bestätigt), ausgeliefert mit 1.4.0.
- nouveau unter Wayland ungetestet.
- Testkanal: Versionen 1.0.1–1.0.3 sind vergeben; ihre Branches sind nach dem Release 1.1.0 gelöscht. Regel: Nach
  einem Stable-Release fallen ältere Test-Builds weg, von Tests bleibt nur der neueste; Stable-Releases bleiben immer.
- Als Nächstes in der Entwicklung: #7 (Unterstriche unsichtbar), #20 (Einfüge-Dialog), #4 und #3 (Datenordner).
- Release-Ablauf: `docs/release.md`.
