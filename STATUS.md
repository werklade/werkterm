# STATUS – Werkterm

Stand: 2026-12-11

Einzelheiten stehen in der Git-Historie und im CHANGELOG.

## Erledigt
- 1.8.0 (2026-12-06, stable, Run 47683700281): Release-Commit 8ad3670, Tag v1.8.0. Enthält #67 (Stufen 1–3: Server-Zertifikate lesen, Erneuerung vorbereiten, auf dem Server installieren), #83, #68, #69, #70, #71, #72, #73, #74, #78, #79, #80, #81. Direkt im Kanal stable veröffentlicht (APT stable, updates/latest.json 1.8.0, AppStream stable aus dem Tag-Stand); von außen geprüft (latest.json 1.8.0, SHA256SUMS identisch). GitHub-Release v1.8.0 als Latest. Sicherung der vorigen latest.json (1.7.0) in `%LOCALAPPDATA%\werkterm-publish\backups`. Issues #67, #68, #69, #79, #83 und Meilenstein 1.8.0 geschlossen; #82, #84, #85 nach 1.9.0. Hell-Design der Zertifikatsübersicht in der Dev-App geprüft.
- 1.7.0 (2026-12-04, stable, Run 47408204788): Release-Commit dad335e, Tag v1.7.0. Enthält #57 Stufe 1 und 2, #59, #60, #61, #62, #63, #64, #65, #66. Direkt im Kanal stable veröffentlicht (APT stable, updates/latest.json 1.7.0, AppStream stable aus dem Tag-Stand); von außen geprüft (latest.json, SHA256SUMS identisch, MSI gegen Prüfsumme). GitHub-Release v1.7.0 als Latest. Stabile Versionen gehen ab jetzt direkt nach stable (docs/release.md).
- Release 1.6.0 (2026-12-03): Zertifikatswerkzeug (#13, #58), vom Nutzer mit Testbuild 1.5.3 geprüft. Tag v1.6.0
  (35a3941), CI-Lauf 47164308262, pkg.werklade.de `test` und `stable`, APT beide, AppStream stable; von außen geprüft
  (latest.json beider Kanäle 1.6.0, SHA256SUMS identisch, MSI gegen Prüfsumme). GitHub-Release v1.6.0 (Latest).
  Sicherung der vorigen latest.json (1.5.0) in `%LOCALAPPDATA%\werkterm-publish\backups`. #13 und #58 geschlossen.
- Aufräumen nach 1.5.0 (2026-12-03): Server-Downloads 1.3.0 und 1.4.2 entfernt und gesperrt (Nutzer), von außen 404;
  Server hält 1.4.0 und 1.5.0. GitHub-Pre-release test-1.4.2 samt Tag und Branch gelöscht.
- Release 1.5.0 (2026-12-03): Tag v1.5.0 (125f193), CI-Lauf 47080755840, pkg.werklade.de `test` und `stable`, APT beide;
  von außen geprüft (latest.json identisch, Pakete gegen SHA256SUMS, InRelease signiert, .deb im APT-Index, DEP-11 mit
  Release 1.5.0 neu hochgeladen). GitHub-Release v1.5.0 (Latest) per gh. Sicherung der vorigen latest.json (1.4.0) in
  `%LOCALAPPDATA%\werkterm-publish\backups\werkterm-updates-1.4.0.json`. Pakete in `../werkterm-release-1.5.0`.
  Milestone 1.5.0 geschlossen, Issues #10, #32, #35, #51, #56 verweisen auf v1.5.0.
- #10 AppStream-Screenshots und DEP-11 auf pkg.werklade.de (stable und test), am 2026-12-03 im Ubuntu-App-Zentrum
  bestätigt. App-Zentrum ignoriert `cached`-Icons, daher zusätzlich `stock`- und `remote`-Icons (ce1dc82);
  Startseite ist Hauptbild. Die Metainfo im .deb enthält die Screenshots ab dem nächsten Release.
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
  Server-Sicherung vor dem Release. Bestätigte Issues geschlossen; GitHub-Release v1.3.0 (Latest) angelegt, Anhänge per sha256sum geprüft.
- Release-Notizen im Update-Dialog formatiert (eigener kleiner Markdown-Parser, ohne HTML, ohne Links); Issue-Vorlagen
  für Fehler und Funktionswünsche auf GitHub.

## In Arbeit
- Zertifikate (Meilenstein 1.9.0), fertig auf Branches, Live-Test gegen Server am 2026-12-14 offen, nicht gemergt: #85 `feature/85-rollback-output` (Rückbau-Ausgabe, wenn sich der Server während der Installation ändert), #84 `feature/84-httpd-reload` (Neuladen auch bei Unit/PID-Datei `httpd`, PidFile aus `-S`), #82 `feature/82-symlink-alias` (Servermodus für Zertifikate hinter `<domain>-current`-Aliasen, Alias-Prüfungen im Scan zählen gegen das Lesebudget). Kein Testbuild bis nach diesen Live-Tests.
- 1.8.1 (Testbuild, Meilenstein 1.8.1): #89 erledigt (101a94a, Hinweis zum Hauptordner bleibt zu, in der Übersichtsansicht pro Gerät gespeichert; Live-Test offen); #93 erledigt (Merge nach 7128c0d, „Änderungen verwerfen“ und „Standarddesign verwenden“ im Design-Editor; Live-Test offen); #94 erledigt (Merge nach a92edd6, „Sitzungsleiste anzeigen“ als Schalter, klappt die Seitenleiste auf; Live-Test offen). #91 Schutz-Fix gemergt (ad80128: Tux-Szene endet auch bei geänderter Spalten-/Zeilenzahl und Größe von .xterm-screen), Ursache noch unbestätigt, Rückfrage an den Tester. #99 erledigt (Merge nach b6bb94f, feste Ziffernbreite in der Monitorzeile, Größen ab gerundet 1000 in nächster Einheit; Live-Test offen). #100 erledigt (Merge nach cbf3032, ssh-dss per russh-Feature dsa nur mit HostKeyAlgorithms/PubkeyAcceptedAlgorithms=+ssh-dss, als schwach markiert; live gegen DSA-only-sshd in WSL geprüft). #90 erledigt (Merge e4ce4c1: Retro-Szenen zeichnen nur Bewegtes neu, Hintergrund auf eigener Ebene, im Test ~6 % statt 100 % Fläche pro Bild; Einstellung Leistung Normal/Sparsam pro Gerät, Sparsam = 15 Bilder/s und höchstens 2 Tuxe; fester Bildtakt (vorher an 60 Hz nur ~20 Bilder/s); Szenen bei eingeschalteten Zeitstempeln nicht mehr nach links verschoben; live auf Windows geprüft, Lastmessung beim Tester offen).
- 1.8.2 (nächster Testbuild, Meilenstein 1.9.0): #92 erledigt (Merge f186ab7: Symbols Nerd Font Mono 3.5.1 unverändert als letzte Ersatzschrift in Terminal und Editor, per unicode-range nur Symbolbereiche, Laden beim Öffnen eines Terminals; THIRD-PARTY-NOTICES.md mit allen Lizenztexten per bundle.resources in allen Paketen, im NSIS-Installer geprüft, deb/AppImage im nächsten Testbuild prüfen; live auf Windows geprüft, Rückmeldung des Testers mit `lsd` offen).
- Nächster Testbuild (Meilenstein 1.9.0): #96 erledigt (Merge eb7ea98: Zeitformat der Zeitstempel je Zeile mit Vorlagen und eigenem Muster samt Vorschau, Namen in der App-Sprache, 12 h mit AM/PM, Text in Anführungszeichen bleibt; Spaltenbreite nach dem längsten möglichen Text, breite Zeichen doppelt; live auf Windows geprüft). #98 erledigt (Merge 818b412: Tux-Wanderer mit Tempo 0,5× bis 2× für alle Szenen, Fallgeschwindigkeit und Grablust für klassischen Wanderer und Lemminge, Hinweis zu den Höchstzahlen der Retro-Szenen; Standardwerte unverändert, Abgang nach Eingabe nie verlangsamt; live auf Windows geprüft). #104 erledigt (Merge 069ffb8: Downloads im AppImage-Lizenzschritt mit bis zu 3 Versuchen bei Netzfehlern, abgebrochenem Inhalt, 429 und 5xx; 404 und Prüfsummenfehler sofort; zeigt sich im nächsten Release-Lauf).
- 1.8.3 (Testbuild, Meilenstein 1.9.0): #87 erledigt (Merge c17d38f: Schnellverbindungsfeld mit eigener Breite per Griff zwischen Feld und Tab-Leiste, 160 px bis 60 % des Fensters, pro Gerät gespeichert; Doppelklick, Pos1 oder Kontextmenü „Breite zurücksetzen“ koppeln es wieder an die Seitenleiste; live auf Windows geprüft). #103 gemergt, noch in keinem Testbuild. #88 erledigt (Merge a2692c5: Tab-Farbe per Rechtsklick, 8 Palettenfarben mit Abstufung für Dunkel/Hell oder eigene Farbe, Balken unten plus 22 % Tönung nur bei Textkontrast ≥ 4,5:1; bei gespeicherten Sitzungen als `tabColor` in der Sitzung, in Rust geprüft, eigener Befehl ohne Zugriff auf Zugangsdaten; live auf Windows geprüft). #97 erledigt (Merge a3031b7: lokale Shell-Tabs heißen `benutzer@rechner`, Shell im Tooltip, abschaltbar; optional (Standard aus) heißen Tabs gespeicherter SSH-/Telnet-Sitzungen `user@host`, der Servername kommt per `uname -n` über die bestehende Verbindung, Adresse und Sitzungsname im Tooltip; live auf Windows geprüft).
- #103 in Arbeit (Branch codex/103): THIRD-PARTY-APPIMAGE.md nur im AppImage, erzeugt von `scripts/appimage-libraries.mjs` aus dem AppDir (zweiter AppImage-Lauf im Release-Workflow); Quellarchiv der (L)GPL-Pakete am eigenen Dauer-Release appimage-sources-<hash> (nie löschen, vor publish-pkg anlegen) plus schriftliches Angebot; Fallback auf Launchpad für ältere Quellversionen; aasink/cacasink ausgeschlossen. Feste Bestandteile (type2-runtime fedfad5, libfuse 3.15.0, squashfuse 0.5.2) in `scripts/appimage-components.json`; meldet der Build eine andere Runtime, die Datei prüfen. Noch offen: erster Workflow-Lauf und Größe des Quellarchivs.
- #102 in Arbeit (Branch codex/102): THIRD-PARTY-LIBRARIES.md mit den Lizenztexten aller Rust-Crates (cargo-about 0.9.3) und npm-Pakete des Bundles, per bundle.resources in allen Paketen; `npm run check-third-party` prüft im Release-Check Aktualität und erlaubte Lizenzen. Nach Abhängigkeitsänderungen `npm run third-party` ausführen.
- Testbuild 1.7.4 (Branch `test/1.7.4` = `main` bis 2999af8 mit `docs/80-manual-1.8`, `feature/74-in-app-manual`, `feature/78-prompt-highlight`, plus Versionscommit; Run 47640496700) am 2026-12-06 im Testkanal, APT `test`, AppStream test und als Pre-release `test-1.7.4`; von außen geprüft (latest.json test 1.7.4, stable weiter 1.7.0, SHA256SUMS identisch). Neu gegenüber 1.7.3: Handbuch in der App (#74), Prompt-Hervorhebung und Zeitspalte (#78), Handbuch 1.8.0 (#80). Vom Nutzer getestet (Handbuch, Prompt-Farben, Zeitspalte bei Zoom/Split, Vollbildprogramme, `reset`, Linux-Notebook); danach Trennlinie der Zeitspalte ergänzt (4a2a52b). Alle drei Branches auf `main` zusammengeführt (2026-12-06), erscheinen mit 1.8.0. Löst 1.7.3 ab (Download gelöscht und gesperrt, Branch und Pre-release entfernt).
- Testbuild 1.7.3 (Branch `test/1.7.3` = `main` bis 7bb7dc5 mit `fix/81-store-watch-loop` bis 96a1b6b, plus Versionscommit; Run 47632637923) am 2026-12-06 im Testkanal, APT `test`, AppStream test und als Pre-release `test-1.7.3`; von außen geprüft (latest.json test 1.7.3, stable weiter 1.7.0, SHA256SUMS identisch). Enthält gegenüber 1.7.2 #67 Stufe 2 (Erneuerung vorbereiten) und #81 (Schleife der Zertifikatsübersicht unter Linux). #81 vom Nutzer auf dem Linux-Notebook bestätigt (2026-12-06), `fix/81-store-watch-loop` auf `main`. Löst 1.7.2 ab.
- #67 Stufe 3 (auf dem Server installieren, Ziel 1.8.0), Branch `feature/67-stage3`: Backend WP1+WP2 fertig (fdb5271) – `server_certs_install_plan` (Vorschau: neue Zertifikat-/Kettendatei, Direktiven-Änderungen oder Symlink-Umhängen, Backup-Ordner, Prüfungen) und `server_certs_install` (Planvergleich, Backup nach `/var/backups/werkterm/<ts>` 0700 root mit Manifest, atomare Änderungen, serverseitiger Abgleich Zertifikat/Schlüssel per Public-Key-Hash vor jeder Live-Änderung, `apache2ctl configtest`, Rückbau, der keine noch referenzierten Dateien löscht). `SSLCACertificateFile` (Client-CA) wird nie geändert, die Kette dann ins Zertifikat gebündelt (Warnungen `CLIENT_CA_KEPT`, `OLD_PERIOD_STILL_REFERENCED`). Umsetzung Codex, vier Review-Runden Codex und code-reviewer eingearbeitet; 654 Rust-Tests (Windows), 677 (Linux). WP3 fertig (de11782): `server_certs_reload` (configtest, `systemctl reload` nur bei laufendem systemd und aktiver Unit, sonst SIGUSR1 an den geprüften Apache-Master; startet Apache nie; prüft 5 s, dass derselbe Master läuft), `server_certs_verify_served` (TLS nur zum Host der gespeicherten Sitzung, Vergleich per SHA-256), geschütztes `revert.sh` im Backup-Ordner (verweigert seit der Installation geänderte Configs ohne FORCE=1). Reviews Codex und code-reviewer eingearbeitet; 656 Rust-Tests (Windows), 682 (Linux). WP4 fertig (6e096c6): Oberfläche „Auf Server installieren“ (Vorschau mit Diffs, Links, Prüfungen und Bündel-Option; Installation genau des gezeigten Plans; Neuladen nach Bestätigung; Rückweg zum Kopieren; Prüfung des ausgelieferten Zertifikats nur auf Klick), neuer Command `cert_renewal_install_material`; Reviews eingearbeitet, 663 Rust- und 2028 Vitest-Tests. WP5 Live-Test in der WSL-Testumgebung bestanden (2026-12-06): Vorschau, Planänderung erkannt (`INSTALL_CHANGED`), configtest-Fehler mit bytegenauem Rückbau, delta+epsilon (flach, NOPASSWD, Kettendatei), lambda (verschachtelt, Passwort-sudo, Client-CA behalten, Kette gebündelt), Neuladen per systemctl, ausgeliefertes Zertifikat geprüft, `revert.sh` zweimal. Befunde behoben (10cf598): Vermerk „Installiert am … auf …“ an der Karte, Zeilenumbrüche in Ausgaben, Sperre nach Fehler bis zum Neuladen der Vorschau (kein wiederverwendeter Backup-Ordner), erzwungenes Bündeln sichtbar, Erklärung samt Diagnose bei fehlendem Apache-Dump, erneuter Import in der Serverzeile, Verwerfen nur ohne Import; Nachtest bestanden, Testumgebung zurückgesetzt. Symlink-Aliase im Servermodus: #82 (Ziel 1.8.0). #83 (Server-Erneuerungen nur noch im Serverabschnitt: Zeile des vhosts oder Gruppe „Weitere Erneuerungen“; lokale Liste, Zähler und Suche ohne sie; Erneuerungen gelöschter Server bleiben lokal) umgesetzt (a7f2dd8), Reviews code-reviewer (3 Runden) und Codex, in der App getestet. WP6 fertig: Handbuch DE/EN (Auf dem Server installieren, Rücksetzen, Fehlerbehebung) und CHANGELOG, gegen den Code geprüft. Grenze: Neuladen erwartet den Dienst `apache2` (Debian/Ubuntu). Auf `main` zusammengeführt (2026-12-06, a866231), erscheint mit 1.8.0.
- #67 Stufe 2 (Erneuerung vorbereiten, Ziel 1.8.0), Branch `feature/67-stage2` (WP1–WP8): Schlüssel und CSR bei Ablage auf dem Server per openssl aus festen Vorlagen (Schlüssel wird nie gelesen, CSR lokal geprüft, Rückbau mit 60-s-Budget), sonst lokal; Schlüsselvorschlag behält den Typ (EC-Kurve, RSA ≥ 3072); `www.` der Hauptdomain nur als Bestelloption. Scan zeigt Schlüsseltyp, Organisation, vorbereitete Zeiträume. Übersicht: vorbereitete Erneuerungen, Import (PEM, PKCS7, CA-ZIP), Verwerfen = lokal archivieren plus `rm`/`rmdir`-Befehle (Werkterm löscht nichts auf dem Server; keine Befehle für Dateien, die Apache nutzt, oder bei unvollständigem Scan: Include/Define/Macro, vhost ohne eigenes `SSLCertificateFile`/`SSLCertificateKeyFile`). Umsetzung Codex und Claude-Subagents, Reviews Codex und code-reviewer je Paket eingearbeitet. Live-Test in der WSL-Testumgebung (NOPASSWD und Passwort-sudo, verschachtelte und flache Ablage, Import) bestanden. Grenzen: Symlink-Aliase wie `-current` nur lokaler Modus (Idee: Symlinks auflösen); Symlinks/Variablen auf vorbereitete Dateien erkennt der Verwerfen-Schutz nicht (Hinweis im Dialog). Verwerfen samt Serverbefehlen live geprüft, Handbuchabschnitt DE/EN ergänzt, Testumgebung zurückgesetzt. Auf `main` zusammengeführt (2026-12-06, 1e1a034), erscheint mit 1.8.0. Stufe 3 (hochladen, aktivieren) folgt.
- #79 (Zertifikatsablage aus der Apache-Konfiguration erkennen, Ziel 1.8.0), Branch `feature/79-detect-store`: Knopf „Ablage erkennen“ in „Server verwalten“, Befehle `server_certs_detect_store`/`server_certs_cancel_detect` (eigener Abbruch, stört keinen laufenden Scan). Liest nur Konfiguration und listet CSR-Kandidaten, keine Zertifikate/Schlüssel; Mehrheitsregel über die TLS-vhosts. Umsetzung Codex, Reviews Codex und code-reviewer eingearbeitet; gegen eine realistische verschachtelte Ablage (`ssl.crt`/`ssl.key`/`ssl.csr`) geprüft. 542 Rust-Tests (Windows), 1763 Vitest-Tests, clippy, Build grün. Auf `main` zusammengeführt (2026-12-05), erscheint mit 1.8.0. Offen: Live-Test in der App.
- #81 (Zertifikatsübersicht lädt sich unter Linux in einer Schleife neu, Bug, Ziel 1.8.0), Branch `fix/81-store-watch-loop`: notify 9 meldete mit der Standardmaske auch IN_OPEN, das eigene Lesen der Übersicht weckte den Beobachter. Jetzt Maske CORE + CLOSE_WRITE, Lesezugriffe gefiltert; Nachladen im Hintergrund ohne Ladezeile, nur bei aktiver Übersicht. Umsetzung Codex, Reviews Codex und code-reviewer eingearbeitet; Linux-Regressionstest in WSL grün, 543 Rust-Tests (Windows), 1764 Vitest-Tests, clippy, Build grün. Offen: Prüfung auf dem Linux-Testnotebook, Zusammenführen nach `main`. Mit Testbuild 1.7.3 auf dem Linux-Notebook bestätigt (kein Neuladen mehr, 2026-12-06); auf `main` zusammengeführt (2026-12-06), erscheint mit 1.8.0.
- Testbuild 1.7.2 (Branch `test/1.7.2` = `main` bis 750e345 plus Versionscommit, Run 47559709888) am 2026-12-05 im Testkanal, APT `test` und als Pre-release `test-1.7.2`; von außen geprüft (latest.json test 1.7.2, stable weiter 1.7.0, APT test 1.7.2). Enthält alles aus 1.7.1 (#67, #68, #69, #70, #71, #72, #73) plus #79 (Ablage erkennen); für einen Live-Test. 1.7.1 ersetzt (Download zurückgenommen laut Nutzer 2026-12-06, Branch gelöscht). Offen: Tests in der App, dann 1.8.0 direkt nach stable (vorher Handbuch #80). Abgelöst durch 1.7.3: Download gelöscht und gesperrt, Branch und Pre-release `test-1.7.2` entfernt (2026-12-06).
- #70 (sudo-Modus des SSH-Browsers schreibt das Passwort ohne sudo-Prompt, Bug, Ziel 1.8.0), auf `main` zusammengeführt (2026-12-05, Branch `fix/70-sudo-prompt`, nutzt die Prompt-Aushandlung aus #67), erscheint mit 1.8.0: Passwort nur nach dem Prompt-Marker, höchstens einmal; ohne Passwort `sudo -n` mit READY-Marker (kein Prompt, kein Fehlversuch bei pam_faillock); neuer Fehlercode `SUDO_WRONG_PASSWORD`. Ohne Passwort zusätzlich Rückfall auf direktes `sudo -n sftp-server` (sudoers-Regeln nur für sftp-server mit NOPASSWD); Aushandlung mit Restbudget, damit ein Hänger nach dem Passwort als falsches Passwort gilt. Umsetzung Codex, Review code-reviewer eingearbeitet (Codex-Review am Nutzungslimit gescheitert); 517 Rust-Tests, clippy, `npm run build` grün. Bekannt: Regeln, die nur `sftp-server` MIT Passwort erlauben, gehen nicht mehr (Wrapper `sh -c` nötig für den READY-Marker); bei passwd_tries>1 kann das Schließen am zweiten Prompt je nach PAM-Stack als weiterer Fehlversuch zählen. Ungeprüft: Live-Test gegen echten Server (NOPASSWD, Passwort, falsches Passwort).
- #67 (Zertifikate eines Servers über eine gespeicherte SSH-Sitzung, Ziel 1.8.0), Branch `feature/67-server-certs`: Stufe 1 Backend fertig (Parser für `apache2ctl -S` und VirtualHost-Blöcke, Scan über SSH/SFTP mit Grenzen, sudo per Prompt-Aushandlung – Passwort nur nach dem sudo-Prompt, höchstens einmal, im Keyring an die Sitzung gebunden, Fehlversuche gemerkt –, Befehle `server_certs_*` mit Allowlist und Aufräumen). Umsetzung Codex, zwei Review-Runden Codex und code-reviewer eingearbeitet; 505 Rust-Tests (Windows) grün. Oberfläche (Paket 5) fertig (e4c356f): „Server verwalten“, Abschnitte „Server: <Name>“ in der Übersicht (nur TLS-vhosts), Server in der Ablaufliste; Umsetzung Codex, Review code-reviewer eingearbeitet, 1597 Vitest-Tests und Build grün. Live-Test gegen die WSL-Testumgebung bestanden (NOPASSWD und sudo mit Passwort). Abgleich mit einer realistischen Ablage: Ketten über `SSLCACertificateFile` und verschachtelte Ablage `ssl.crt`/`ssl.key`/`ssl.csr` je Domain und Zeitraum ergänzt (077a8b7 und Folgecommit), Review Codex und code-reviewer eingearbeitet. Live-Test der verschachtelten Ablage bestanden; auf `main` zusammengeführt (2026-12-05), erscheint mit 1.8.0. Bekannt: Passwort ist an die Sitzungs-ID gebunden, nicht an Host/Benutzer der Sitzung; `command -p sudo` findet sudo nur im Standard-PATH (nicht unter FreeBSD).
- #73 (Handbuch und Schnellstart, Ziel 1.8.0): Branch `docs/73-manual` (Worktree `../werkterm-73`), 14 Seiten je Sprache unter `docs/manual/de|en`, gegen den Code geprüft (code-reviewer); Server-Zertifikate nach Stand `feature/67-server-certs`. Metainfo `<url type="help">` zeigt auf `main` und liefert bis zum Merge 404 (`appstreamcli validate --no-net` ok). Handbuch vor jeder x.y.0 anpassen (docs/release.md, Abschnitt „Handbuch“). Anzeige in der App: #74, Branch `feature/74-in-app-manual` (Hilfe > Kurzanleitung/Handbuch als Tab, eigener Markdown-Renderer ohne HTML, AppStream-Hilfe-URL entfernt); Reviews Codex und code-reviewer eingearbeitet, mit 1.7.4 getestet, auf `main` (2026-12-06).
- #72 (Zertifikatsprofile aus Zertifikaten/CSRs, automatische Zuordnung, Ziel 1.8.0): auf `main` zusammengeführt (2026-12-05, Branch `feature/72-cert-profiles`), erscheint mit 1.8.0. Design Variante A (Feld "Profil" in der Karte), Freigabe Nutzer 2026-12-05. Abgleich über O/L/ST/C (NFC, Trim, Leerraum zusammengefasst, Groß-/Kleinschreibung egal, alle vier gleich; Subject ohne diese Felder passt nie; Vorrang Projekt > Standard > Name). Manuelle Zuordnung in `certProfileAssignments` (pro Gerät wie der Hauptordner), folgt Umbenennen/Löschen/Verschieben, beim Archivieren und Wiederherstellen verworfen. Backend Codex (WSL-Klon), Frontend ui-designer, Reviews Codex und code-reviewer. Ungeprüft: Bedienung im laufenden Programm.
- #71 (Startseite zeigt, welche Tabs „Vorherige Sitzungen wiederherstellen“ öffnet, Ziel 1.8.0): auf `main` zusammengeführt (2026-12-05, Branch `feature/71-restore-preview`), erscheint mit 1.8.0. Variante A (sichtbare Kurzzeile, `aria-describedby`, volle Liste im Tooltip) vom Nutzer gewählt. Umsetzung Codex, Review code-reviewer (Codex-Review am Nutzungslimit gescheitert). Ungeprüft: Ansicht im laufenden Programm in Dunkel und Hell.
- #68 (Schlüsseldateien beim Sitzungsimport ersetzen, Ziel 1.8.0): auf `main` zusammengeführt (2026-12-04, Branch `feature/68-import-keyfiles`), erscheint mit 1.8.0. Fehlende Schlüssel werden nur markiert, nicht blockiert (Nutzerentscheidung). Ersatz pro Originalpfad (alle) oder pro Sitzung (Vorrang), Status vorhanden/fehlt über `sessions_key_files_exist`; UNC-/Gerätepfade werden nicht geprüft (kein SMB-Zugriff durch Importdateien). Umsetzung Codex, Reviews Codex und code-reviewer. Ungeprüft: Bedienung im laufenden Programm mit echter MobaXterm-/WindTerm-Datei.
- #69 (Update-Prüfung beim Start standardmäßig an, Freigabe Nutzer 2026-12-04): auf `main`
  zusammengeführt (2026-12-04, 6e13da9). Neuinstallationen und settings.json ohne den Schlüssel prüfen beim Start; ein
  gespeichertes `false` bleibt aus (bestehende Installationen behalten ihren Wert). Offen: im nächsten Build
  mit frischem Datenordner prüfen; erscheint mit 1.8.0.
- Auf `main` zusammengeführt (2026-12-04, bdc1630): `feature/63-tool-tabs` (#57 Stufe 2, #60, #61, #62, #63), `feature/65-single-instance` (#65), `fix/64-moba-telnet` (#64) und `docs/66-appstream-certificates` (#66). Konflikte nur in CHANGELOG/STATUS, einzeln gelöst; fmt, clippy, 479 Rust- und 1559 Vitest-Tests, Build grün. Vom Nutzer mit den Testbuilds bis 1.6.10 geprüft; Issues geschlossen. Erschienen mit 1.7.0.
- #57 Stufe 1 (NPM-Zertifikate ansehen, Ziel 1.7.0): nach `main` zusammengeführt (2026-12-03), erscheint mit 1.7.0. Backend `src-tauri/src/npm/` (SSH-Kanal über die Tunnel-Verbindung, HTTPS mit System-Roots über rustls-native-certs ohne Sperrprüfung oder bestätigtem Fingerabdruck, HTTP nur nach Warnung; Passwort im Keyring, Token im Speicher; 2FA; Grenzen 8 MiB/2000 Zertifikate), Frontend Verbindungsdialog und Abschnitte "NPM: <Name>" in der Übersicht. Umsetzung Codex, Reviews Codex (2 Runden) und code-reviewer eingearbeitet; 432 Rust- (Windows) und 1433 Vitest-Tests grün. Vom Nutzer mit Testbuild 1.6.2 gegen das echte NPM geprüft. Stufe 2 (Rechte anzeigen, hochladen, Let's Encrypt per HTTP, erneuern, löschen, Proxy-Host zuweisen) geplant, siehe #57.
- Testbuild 1.6.2 (Branch test/1.6.2 = feature/57-npm bis 3fdc7a5 plus Versionscommit, Run 47201222062) am 2026-12-03 im Testkanal, APT `test` und AppStream test; von außen geprüft (latest.json test 1.6.2, stable weiter 1.6.0, SHA256SUMS identisch, MSI gegen Prüfsumme). Pre-release `test-1.6.2` angelegt, #57 auf In review. Löst 1.6.1 ab: Pre-release test-1.6.1 samt Tag und Branch gelöscht; Server-Download 1.6.1 entfernen und sperren (Nutzer). NPM-Test bestanden.
- #60 (Anträge und Projekte archivieren, wiederherstellen, endgültig löschen, Ziel 1.7.0): Branch feature/60-cert-remove (bis 128b96a), noch nicht in `main`. Testbuild 1.6.3 (Branch test/1.6.3, Run 47219546543) am 2026-12-04 im Testkanal, APT `test` und AppStream test; von außen geprüft (latest.json test 1.6.3, SHA256SUMS identisch, MSI gegen Prüfsumme). Pre-release `test-1.6.3` angelegt, #60 auf In review. Wartet auf den Praxistest des Nutzers; danach nach `main` zusammenführen. Löst 1.6.2 ab.
- Testbuild 1.6.10 (Branch test/1.6.10 = test/1.6.9 mit fix/64-moba-telnet 292a837 und docs/66-appstream-certificates 396b8b1; Run 47400717193) am 2026-12-04 im Testkanal, APT `test` und AppStream test; von außen geprüft (latest.json test 1.6.10, SHA256SUMS identisch, MSI gegen Prüfsumme, DEP-11 test enthält „Zertifikatsverwaltung“). Pre-release `test-1.6.10`. Tester bestätigt 1.6.9: nur eine Instanz unter Windows und Ubuntu (#65). Neu: MobaXterm-Browser-Sitzungen mit eigener Meldung übersprungen, RDP bleibt bis #47 allgemein (#64); AppStream-Beschreibung nennt die Zertifikatsverwaltung (#66). Erster Versions-Commit enthielt versehentlich Konfliktmarker in CHANGELOG/STATUS (nur Doku), per Folge-Commit 93e1244 bereinigt, abgebrochene Läufe 47399765753 und 47399871509. Löst 1.6.9 ab.
- Testbuild 1.6.9 (Branch test/1.6.9 = test/1.6.8 mit feature/65-single-instance 7db1fc2 und fix/64-moba-telnet f75924c; Run 47392088569) am 2026-12-04 im Testkanal, APT `test` und AppStream test; von außen geprüft (latest.json test 1.6.9, SHA256SUMS identisch, MSI gegen Prüfsumme). Pre-release `test-1.6.9`. Tester bestätigt 1.6.8 unter Ubuntu. Neu: nur eine Werkterm-Instanz, zweiter Start holt das Fenster nach vorn (#65, tauri-plugin-single-instance 2.5.5; bekannte Grenzen im Issue). MobaXterm-Import übernimmt Telnet-Sitzungen und SSH mit eigenem Symbol, Typ aus dem Typcode, seriell mit eigener Meldung übersprungen (#64). Ungeprüft: doppelter Start und Import im laufenden Programm. Löst 1.6.8 ab.
- Testbuild 1.6.8 (Branch test/1.6.8 = test/1.6.7 mit feature/63-tool-tabs bis d2c03fc; Run 47381627470) am 2026-12-04 im Testkanal, APT `test` und AppStream test; von außen geprüft (latest.json test 1.6.8, SHA256SUMS identisch, MSI gegen Prüfsumme). Pre-release `test-1.6.8`. Tester bestätigt für 1.6.7: Werkzeugfenster laden unter Ubuntu und übernehmen die Felder. Codex-Zweitreview der Pakete 6/7 und 3f57aa1 nachgeholt; Befunde behoben (#63): veraltetes Andocken an die Fenstergeneration gebunden, zu großer Entwurf bricht den Wechsel mit Meldung ab, Abbruch beim Öffnen als Fenster lässt den Tab-Zustand (Schlüssel, Zertifikat, NPM) stehen, Linux-Profilordner der Werkzeugfenster pro laufender Instanz gesperrt, beim Start werden nur nicht gesperrte entfernt. Zwei code-reviewer-Runden, zweite ohne P1/P2. Ungeprüft: zwei Instanzen unter Linux zur Laufzeit. Einzelinstanz folgt als #65. Löst 1.6.7 ab.
- Testbuild 1.6.7 (Branch test/1.6.7 = test/1.6.6 mit feature/63-tool-tabs bis 3f57aa1; Run 47350556797) am 2026-12-04 im Testkanal, APT `test` und AppStream test; von außen geprüft (latest.json test 1.6.7, SHA256SUMS identisch, MSI gegen Prüfsumme). Pre-release `test-1.6.7`. Behebt den Testbefund zu 1.6.6 unter Ubuntu: Werkzeugfenster zeigten nur „The URL can’t be shown“ (#63). Ursache: Inkognito-Webviews bekommen unter WebKitGTK einen eigenen Web-Kontext, in dem Tauri das App-Protokoll nicht registriert. Unter Linux bekommt jedes Werkzeugfenster jetzt ein eigenes Datenverzeichnis im App-Cache (`tool-webviews/<label>`), Windows bleibt inkognito. Unter Windows bestätigt der Tester, dass Felder den Wechsel überstehen. Ungeprüft: Laden des Fensters unter Linux zur Laufzeit (nur WSL-Build und clippy). Codex-Zweitreview der Pakete 6/7 und von 3f57aa1 steht aus, vor dem Merge nach `main` nachholen. Löst 1.6.6 ab.
- Testbuild 1.6.6 (Branch test/1.6.6 = test/1.6.5-Versionsstand mit feature/63-tool-tabs bis 5fa1c2f; Run 47345315610) am 2026-12-04 im Testkanal, APT `test` und AppStream test; von außen geprüft (latest.json test 1.6.6, SHA256SUMS identisch, MSI gegen Prüfsumme). Pre-release `test-1.6.6`. Behebt den Testbefund zu 1.6.5: ausgefüllte Felder gingen beim Wechsel Tab/Fenster verloren (#63). Werkzeuge übergeben ihre Felder jetzt als geprüften Entwurf (max. 64 KiB, Allowlist pro Werkzeug); Passwörter, Passphrasen, 2FA-Codes, erzeugte Schlüssel und Unterdialoge bewusst nicht; öffentliche Tunnel fragen erneut. Fehlerpfade (Zustellung scheitert, Schließen abgebrochen, verspäteter Entwurf, bereits offenes Fenster) verlieren nichts. Pakete 6 und 7 von Codex bzw. desktop-app-engineer, vier Runden code-reviewer eingearbeitet; Codex-Zweitreview der Pakete 6/7 steht noch aus (Codex-Limit), vor dem Merge nach `main` nachholen. Ungeprüft: echter Wechsel im laufenden Programm unter Windows und Linux. Löst 1.6.5 ab.
- Testbuild 1.6.5 (Branch test/1.6.5 = feature/63-tool-tabs bis 35a51d6 plus Versionscommit; Run 47331577220) am 2026-12-04 im Testkanal, APT `test` und AppStream test; von außen geprüft (latest.json test 1.6.5, SHA256SUMS identisch, MSI gegen Prüfsumme). Pre-release `test-1.6.5`. Enthält alles aus 1.6.4 plus #63 (Werkzeuge als Tab oder eigenes Fenster statt Dialog; Einstellung „Werkzeuge öffnen als“, Umschalter pro Werkzeug, Fenstergeometrie gespeichert; Werkzeugfenster mit eigenen Capabilities, Befehls-Allowlist, eigenem IPC-Kanal, an das Fenster gebundenen SSH-/NPM-Abfragen und Schreibsperre beim Schließen) und den Let's-Encrypt-Fix für NPM ab 2.13 (#57). Vier Review-Runden Codex und code-reviewer eingearbeitet. Ungeprüft: echtes Fensterverhalten (Andocken, Fokus, Zweitmonitor, Wayland) unter Windows und Linux. Zurückgestellt: Warteschlange pro Werkzeug begrenzen, NPM-Rohmeldung als Fehlercode, stilles Zurückrollen beim Schließen. Wartet auf den Praxistest; danach feature/63-tool-tabs (enthält #57, #60, #61, #62) nach `main`. Löst 1.6.4 ab.
- Testbuild 1.6.4 (Branch test/1.6.4 = feature/57-npm-write bis 04043f8 mit feature/60-cert-remove und #62, zusammengeführt mit feature/61-tunnel-port, plus Versionscommit; Run 47316638321) am 2026-12-04 im Testkanal, APT `test` und AppStream test; von außen geprüft (latest.json test 1.6.4, SHA256SUMS identisch, MSI gegen Prüfsumme). Pre-release `test-1.6.4`. Enthält #57 Stufe 2 (NPM: Rechte anzeigen, hochladen/ersetzen, Let's Encrypt per HTTP, erneuern, löschen, Proxy-Host zuweisen; Schreib-API vorher mit Testobjekten gegen NPM 2.17.1 geprüft, Let's Encrypt nicht live geprüft), #60 OneDrive-Löschfix (schreibgeschützte Ordner per Handle löschen), #61 (Meldung und Hinweis für Ports unter 1024 unter Linux, breitere Tunnel-Tabelle) und #62 (Hinweis-Knopf). Reviews Codex und code-reviewer eingearbeitet. Akzeptierte Grenze: Wettläufe eigener Prozesse, die Ordner gegen Links tauschen. Wartet auf den Praxistest; danach feature/57-npm-write (enthält #60, #62) und feature/61-tunnel-port nach `main`. Löst 1.6.3 ab.
- #59 (Tunnel-Dialog verständlicher, Ziel 1.7.0): nach `main` zusammengeführt (2026-12-03), erscheint mit 1.7.0. Gruppen "Auf diesem Rechner"/"Auf dem SSH-Server" und "Ziel – vom … aus gesehen" mit Hinweisen, Vorschauzeile aus ganzen Satzvorlagen (de/en), Spalte "Lauscht auf", IPv6 in Klammern. Umsetzung Codex, Reviews Codex und code-reviewer eingearbeitet (Kontrast --fg-secondary, Vorschau als Beschreibung statt aria-live, Zonen-ID, Hinweise per aria-describedby); 1390 Vitest-Tests grün. Vom Nutzer mit Testbuild 1.6.1 geprüft.
- Testbuild 1.6.1 (Branch test/1.6.1 = feature/59-tunnel-dialog bis 1717165 plus Versionscommit, Run 47179545253) am 2026-12-03 im Testkanal, APT `test` und AppStream test; von außen geprüft (latest.json test 1.6.1, stable weiter 1.6.0, SHA256SUMS identisch, MSI gegen Prüfsumme). Pre-release `test-1.6.1` angelegt. Server: Downloads 1.5.0, 1.6.0, 1.6.1. Sichtprüfung #59 bestanden.
- #13 (Zertifikatswerkzeug, Ziel Stable 1.6.0): auf Branch `feature/13-certs` (bis 26de043, 2026-12-03). Backend in reinem
  Rust (rcgen/ring, x509-parser, p12-keystore, rustls): Ansehen von Dateien (lokal, SSH, WSL), Schlüssel und CSR
  erzeugen, Serverkette abrufen; Grenzen gegen feindliche Dateien (KDF-, PKCS#12- und Größenbudget). Umsetzung
  Codex, mehrere Review-Runden Codex und code-reviewer eingearbeitet; Clippy, Rust- und Vitest-Tests grün. Offen:
  Praxistest in der App, 0600 unter Linux und ACL-Erhalt unter Windows.
- #58 (Projektordner, Sortieren/Gruppieren/Filter, Profile ordnen, Ablaufliste): auf `feature/13-certs`
  (3260887, 115a926, 2026-12-03). Umsetzung desktop-app-engineer/ui-designer, Reviews Codex und code-reviewer
  eingearbeitet; Clippy Windows und Linux, 416 Rust- und 1372 Vitest-Tests grün. Bekannt: unter Linux merkt der
  Watcher erst beim nächsten Abgleich, wenn ein Antragsordner durch Unterordner mit Antragsdateien zum Projekt wird.
- Testbuild 1.5.3 (Branch test/1.5.3 = feature/13-certs bis 115a926 plus Versionscommit, Run 47150635124) am
  2026-12-03 im Testkanal und in APT `test`, von außen geprüft; Pre-release `test-1.5.3` angelegt, #58 auf In review.
  Löst 1.5.2 ab: Pre-release, Tag und Branch von 1.5.2 gelöscht; `downloads/1.5.1` und `downloads/1.5.2`
  entfernt und 1.5.1, 1.5.2 gesperrt (Nutzer, 2026-12-03; Server: Downloads 1.4.0, 1.5.0, 1.5.3).
- #13 Umbau nach Rückmeldung zu 1.5.1 (95a2863, 2026-12-03): Antrag erzeugt Schlüssel und CSR zusammen (Einzeldomain,
  SAN, Wildcard; RSA 3072 Standard) in `<Hauptordner>/<domain>-<Datum>/`, Organisationsprofile, Übersicht mit
  Ordnerüberwachung (notify), Export PEM/Kette/DER/P7B/PFX. Windows-ACL nur Nutzer/SYSTEM/Administratoren.
  Umsetzung Codex und desktop-app-engineer/ui-designer (Codex-Limit), Reviews Codex und code-reviewer eingearbeitet;
  Clippy Windows und Linux, 403 Rust- und 1294 Vitest-Tests grün.
- Testbuild 1.5.2 (Branch test/1.5.2 = feature/13-certs bis 95a2863 plus Versionscommit, Run 47117736142) am
  2026-12-03 im Testkanal und in APT `test`, von außen geprüft; Pre-release `test-1.5.2` angelegt. Löst 1.5.1 ab:
  Pre-release, Tag und Branch von 1.5.1 gelöscht; `downloads/1.5.1` entfernen und sperren (Nutzer).
- Testbuild 1.5.1 (Branch test/1.5.1 = feature/13-certs bis a968851 plus Versionscommit, Run 47097546226)
  am 2026-12-03 im Testkanal und in APT `test`, von außen geprüft (latest.json, SHA256SUMS, MSI); Pre-release
  `test-1.5.1` angelegt, #13 auf In review. Enthält #13.
- #57 (Zertifikate aus Nginx Proxy Manager abfragen): Idee, Backlog.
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
  Server nicht belegt. Am 2026-12-03 geschlossen: seit 1.4.0 nicht erneut aufgetreten.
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
  SSH-Optionsmeldung und Unterstriche ok; Gerät ohne Bash (#8) noch ohne Ergebnis. Abgelöst durch 1.3.2;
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
  Offen: Beobachtungswoche bis 2026-11-22.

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
- Testbuild 1.8.7 veröffentlicht (2027-01-01, Kanal test, APT test, Pre-release test-1.8.7, Branch test/1.8.7 = main mit #108, #109, dem Nachtrag zu #90 plus den noch nicht gemergten #82, #84, #85; Run 53166096597; neuer dauerhafter Release appimage-sources-5d5d7a645bfd). 1.8.6 auf GitHub entfernt (Pre-release, Tag, Branch); Server-Download und Sperrliste erledigt der Nutzer. Server-Test von #82, #84, #85 steht weiter aus. Lokal unter CachyOS laufen `cargo clippy`/`cargo test` nicht (WebKitGTK fehlt), geprüft in der CI.
- #90 erledigt (Merge ded1978): Tux-Wanderer „Sparsam“ zeichnet 5 statt 15 Bilder/s bei gleichem Lauftempo (Teilschritte bis 0,1 s); das Feld „Anzahl“ zeigt dort höchstens 2, der gespeicherte Wert bleibt. In virtuellen Maschinen unter Linux (virtual_machine.rs: DMI-Namen oder CPU-Flag `hypervisor`, auch WSL) startet er nicht von selbst; Schalter `tuxInVm` pro Gerät, „Jetzt testen“ geht weiterhin. Messung in WSL ohne Grafikkarte: Die Last wächst mit der Bildrate, Teil-Neuzeichnen bringt nichts. Vom Nutzer unter Windows freigegeben; in einer echten VM nicht geprüft. Noch in keinem Testbuild, Nachtest durch den Melder offen.
- #109 erledigt (Merge 5d890d4): Beim Einschalten der Zeitspalte in einer laufenden Sitzung stehen sofort Zeiten da. Ankunftszeiten werden bei eingeschalteter Prompt-Hervorhebung auch mitgeschrieben, solange die Spalte aus ist; ohne Hervorhebung bekommt die Cursorzeile die aktuelle Zeit (terminalLineMarks.controller.ts). An die Shell wird nichts gesendet. Klicktest des Nutzers unter Windows bestanden, unter Linux nicht geprüft. Noch in keinem Testbuild.
- #108 erledigt (Merge d402a6a): Der Passwortdialog nennt Datei und Grund, wenn die in der Sitzung gewählte Schlüsseldatei nicht verwendet wurde (leer, fehlt, nicht lesbar, Format, nicht entsperrt, nicht freigegeben, abgelehnt); `KeyFileNotice` in ssh/mod.rs, auch für Sprungserver und Tunnel. Kein Hinweis bei „Standard“ und wenn der Agent oder die Datei schon als erster Faktor galt. Reviews durch Opus und Codex eingearbeitet, Tests unter Windows und Linux (WSL) grün. Klicktest des Nutzers unter Windows bestanden; der Fall „Datei fehlt“ ist nur automatisch getestet. Noch in keinem Testbuild.
- Testbuild 1.8.6 veröffentlicht (2026-12-25, Kanal test, APT test, Pre-release test-1.8.6, Branch test/1.8.6 = main mit #93, #94, #107, #110 plus den noch nicht gemergten #82, #84, #85 und dem Fix #111; Run 51854561764; Lizenzdateien in deb, AppImage und MSI geprüft; neuer dauerhafter Release appimage-sources-6839367b6dee). Der erste Lauf 51853594658 scheiterte an Clippy 1.101 (Code hinter Testmodulen, #111); Rust lokal unter Windows und WSL seitdem ebenfalls 1.101.0. #111 ist seit Merge 45fc5fe in main. 1.8.5 auf GitHub und Server entfernt und gesperrt.
- #94 erledigt (Merge 42055fd): Menü „Ansicht“ listet die vier Bereiche der einen Seitenleiste und markiert den offenen (sidebarSections.ts, `openSection`); „Seitenleiste anzeigen“ blendet die ganze Leiste ein oder aus. „Gespeicherte Sitzungen öffnen“ im Menü „Sitzungen“ ist ein Befehl ohne Haken und setzt den Cursor ins Suchfeld. Start mit dem Bereich „Sitzungen“. Klicktest des Nutzers unter Windows bestanden.
- #93 erledigt (Merge 9da7c52): Dem Hauptfenster fehlte `dialog:allow-message`, deshalb wurden alle Rückfragen abgelehnt (Design löschen, Standarddesign verwenden, Icon-Set löschen, Schrift entfernen). Neu: „Auf Original zurücksetzen“ und ein Pfeil je geänderter Farbe; das Original ist das mitgelieferte Design mit den meisten gleichen Farben (designOrigin). Klicktest des Nutzers unter Windows bestanden, unter Linux noch nicht geprüft.
- #107 erledigt (Merge 77b3c6f): Im Kompaktmodus steht rechts in der Statusleiste „Kompaktmodus beenden“ (LeaveCompactButton.tsx); vorher führte nur F10 oder Alt zum ausgeblendeten Menü zurück, ohne Hinweis. F10 aus dem Terminal unter Linux (WSL, X11) geprüft, Klicktest des Nutzers unter Windows bestanden.
- #110 erledigt (Merge bbf726a): Geänderter Hostschlüssel zeigt eine Warnung mit gespeicherten und neuem Fingerabdruck und Auswahl Abbrechen (Vorgabe) / Ersetzen / Zusätzlich aufnehmen. Eigene known_hosts-Prüfung in ssh/known_hosts.rs: exakter Treffer gewinnt, @revoked bricht immer ab (auch mit Mustern), richtige Zeilennummern, unlesbare Datei ist ein Fehler; Ersetzen sichert known_hosts.old, Hinzufügen hängt nur an. Live-Test des Nutzers unter Windows gegen WSL bestanden. Bekannte Grenzen: Muster wie *.example.com gelten nur für @revoked und Ausschlüsse; Ersetzen schreibt die Datei neu (unter Windows gelten danach die Ordnerrechte).
- Testbuild 1.8.5 veröffentlicht (2026-12-16, Kanal test, APT test, Pre-release test-1.8.5, Branch test/1.8.5 = main mit #105, #106 plus den noch nicht gemergten #82, #84, #85; Run 49866468737; Lizenzdateien in deb, AppImage und MSI geprüft; neuer dauerhafter Release appimage-sources-d26b68834473). 1.8.4 auf GitHub entfernt, Server-Downloads von 1.8.4 entfernt der Nutzer. Server-Test von #82, #84, #85 im Büro steht noch aus.
- #105 erledigt (Merge 5f9d898): Tux-Szenen reichen bis an den rechten Terminalrand; ganze Zellen des Scrollbar-Streifens werden leere Szenenspalten, Untergrund, Böden und volle Gerüst-Träger laufen über den Rest. #106 erledigt (Merge da8bf8a): Hauptfenster merkt Position, Größe und Maximiert-Zustand (window-main.json, gemeinsame Logik mit Werkzeugfenstern, Fenster startet unsichtbar und wird nach dem Wiederherstellen gezeigt; Windows meldet Maximieren verspätet, deshalb zählt ein Fenster über der ganzen Arbeitsfläche als maximiert). Beide live getestet am 2026-12-16 (Windows, zwei Bildschirme); noch in keinem Testbuild.
- Testbuild 1.8.4 veröffentlicht (2026-12-15, Kanal test, APT test, Pre-release test-1.8.4, Branch test/1.8.4 = main mit #96, #98, #104 plus den noch nicht gemergten #82, #84, #85; Run 49622158432, Linux-Job im ersten Versuch durch; Lizenzdateien in deb, AppImage und MSI geprüft; neuer dauerhafter Release appimage-sources-5e0d215e8fe7). Server-Test von #82, #84, #85 im Büro am 2026-12-16, danach Merge der drei Feature-Branches. 1.8.3 vom Server und GitHub entfernen (Server-Befehle führt der Nutzer aus).
- Testbuild 1.8.3 veröffentlicht (2026-12-13, Kanal test, APT test, Pre-release test-1.8.3, Branch test/1.8.3, Run 49134065153; enthält 1.8.2 sowie #87, #88, #97 und #103; Lizenzdateien in deb, AppImage und MSI geprüft, THIRD-PARTY-APPIMAGE.md verweist auf den neuen dauerhaften Release appimage-sources-ebfeed429df6). Der Linux-Job brach im ersten Versuch beim Launchpad-Download des icu-Quellpakets ab und lief beim Neustart durch (seit #104 mit Wiederholung). Rückmeldungen der Tester abwarten (#90 Last unter Linux, #91, #92 mit `lsd`); Live-Tests #93, #94, #99 offen. #89 bestätigt und geschlossen. Testbuild 1.8.2 kann aufgeräumt werden.
- 1.9.0: #82 (Symlink-Aliase im Servermodus), #84 (Neuladen bei `httpd`), #85 (Rückbau-Ausgabe bei geändertem Server). #95 ohne Milestone (Grundsatzfrage Designsprache).
- Danach 2.0.0: #47 (RDP/VNC); #46 ohne Milestone im Backlog.
- Release-Ablauf: `docs/release.md`.
