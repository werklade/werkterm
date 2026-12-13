# Terminal

[Handbuch](README.md) · English: [Terminal](../en/terminal.md)

Tabs, Split-Ansichten, MultiExec, Einfügen, Protokollierung und die Monitoring-Leiste. Die Seite gilt für Werkterm 1.8.

![Terminal mit Tabs und Seitenleiste](../../appstream/werkterm-terminal-1.png)

## Tabs verwalten

- **+** in der Tab-Leiste öffnet ein lokales Terminal (**Strg+Umschalt+T**). Das Menü daneben (**Shell auswählen**) bietet weitere Shells.
- Unter Windows erscheinen PowerShell 7, Windows PowerShell 5.1, **Eingabeaufforderung** und jede WSL-Distribution (**WSL: <Name>**). Einträge mit **(Administrator)** starten mit erhöhten Rechten; sie gibt es nur bei einer MSI-Installation für alle Benutzer, siehe [docs/elevate.md](../../elevate.md).
- Tabs lokaler Shells heißen `benutzer@rechner` wie SSH-Tabs, damit klar ist, auf welchem Rechner die Shell läuft; die Shell (z. B. PowerShell) steht im Tooltip. WSL-Tabs und Werkzeug-Tabs behalten ihren Namen, ein eigener Tab-Name geht vor. Abschalten: **Einstellungen > Terminal > Benutzer und Rechner im Tab lokaler Shells zeigen**. Unter **Einstellungen > Terminal > Benutzer und Host statt Sitzungsname im Tab gespeicherter Sitzungen zeigen** können gespeicherte SSH-Tabs optional `benutzer@host` (ohne Benutzernamen nur den Host) und Telnet-Tabs den Host anzeigen. Bei SSH wird der vom Server gemeldete Hostname (`uname -n`) angezeigt. Bis der Hostname bekannt ist oder wenn der Server keinen brauchbaren Hostnamen liefert, wird die Verbindungsadresse angezeigt.
- Bei vielen Tabs helfen die Pfeile **Tabs nach links/rechts scrollen**, das Mausrad und **Offene Tabs anzeigen**.
- Rechtsklick auf einen Tab: **Tab umbenennen**, **Ursprünglichen Namen verwenden**, Protokoll starten/stoppen, Protokollordner öffnen, Tab schließen. Der Name gilt nur für die offene Sitzung.
- **Strg+Umschalt+W** schließt den aktiven Tab.

Der Start-Tab bietet **Lokales Terminal starten**, **Vorherige Sitzungen wiederherstellen**, die Suche **Sitzung oder Server suchen…** und die Liste **Zuletzt verwendet**.

Unter **Vorherige Sitzungen wiederherstellen** nennt eine Zeile die Tabs, die der Knopf wieder öffnet, z. B. „Öffnet 4 Tabs: web1, db-backup, PowerShell +1“. Der Tooltip des Knopfes listet alle Tabs. Gelöschte gespeicherte Sitzungen, WSL-Tabs ohne WSL und ungültige Schnellverbindungen lässt die Wiederherstellung aus und die Zeile führt sie nicht auf. Bleibt nichts übrig, ist der Knopf deaktiviert.

## Schnellverbindung

**Terminal > Schnellverbindung…** nimmt `[-o Option=Wert …] [user@]host[:port]` entgegen. IPv6-Adressen stehen in eckigen Klammern. Beispiel: `deploy@server.example.com:2222`. Danach fragt Werkterm **Verbindung speichern?**.

Das Feld **Schnellverbindung** über der Seitenleiste ist so breit wie die Seitenleiste. Mehr Platz für Tabs: den Griff zwischen Feld und Tab-Leiste ziehen (mindestens 160 px) oder mit dem Fokus auf dem Griff die Pfeiltasten drücken. Die Breite bleibt auf diesem Gerät gespeichert. Doppelklick auf den Griff, **Pos1** oder **Breite zurücksetzen** im Kontextmenü des Griffs koppeln das Feld wieder an die Seitenleiste.

## Terminal teilen

1. Menü **Teilen** öffnen.
2. **Ein Terminal**, **Zwei nebeneinander**, **Zwei untereinander** oder **Vier Terminals** wählen.
3. In jedem Bereich über **Terminal wählen** einen offenen Tab zuweisen. **Bereich <n> leeren** gibt den Bereich frei.
4. Die Trennlinien lassen sich ziehen.

Während MultiExec aktiv ist, bleibt das Layout gesperrt.

## MultiExec verwenden

MultiExec sendet Eingaben an mehrere Terminals gleichzeitig.

1. **Werkzeuge > MultiExec** wählen oder **Strg+Umschalt+M** drücken. Die Leiste **MultiExec aktiv** erscheint.
2. Je Terminal das Kästchen **Eingaben empfangen** setzen. **Alle auswählen** und **Keine auswählen** setzen alle auf einmal.
3. Im aktiven Terminal tippen.
4. **Beenden** schaltet MultiExec aus.

Die Fußleiste zeigt **MultiExec: x von n Terminals**. Vorsicht bei Befehlen mit Wirkung auf Server: Jede Eingabe geht an alle markierten Terminals.

## Text einfügen

Einfügen: **Bearbeiten > Einfügen** oder Kontextmenü. Enthält der Text mehrere Zeilen, mehr als 1024 Zeichen oder Steuerzeichen, erscheint der Dialog **Einfügen bestätigen**:

- Er zeigt Zahl der Zielterminals, Zeilen und Zeichen. Der Text lässt sich bearbeiten.
- **Letzten Zeilenumbruch entfernen** und **Als eine Zeile** verändern den Text vor dem Senden.
- **Auswahl merken?**: **Nicht merken**, **Für diesen Tab merken**, **Für diese Sitzung merken** oder **Dauerhaft merken**.
- Bei Steuerzeichen (z. B. ESC) fragt Werkterm immer, auch bei gemerkter Auswahl.

Wann der Dialog erscheint, steuert **Einstellungen > Terminal > Einfügen bestätigen** (**Bei mehreren Zeilen**, **Immer**, **Nie**).

## Tab einfärben

Rechtsklick auf einen Terminal-Tab, **Tab-Farbe**: eine von 8 Farben (Rot, Gelb, Grün, Türkis, Blau, Violett, Pink, Grau), **Eigene Farbe…** oder **Farbe zurücksetzen**. Der Tab bekommt unten einen Farbbalken und eine leicht getönte Fläche; die Verbindung läuft weiter. Die orange Linie oben markiert weiter den aktiven Tab. Werkterm tönt nur so stark, dass der Tab-Text lesbar bleibt (mindestens 4,5:1), sonst bleibt es beim Balken.

- Tab einer gespeicherten Sitzung: Die Farbe wird in der Sitzung gespeichert, gilt für alle offenen Tabs dieser Sitzung und beim nächsten Öffnen. Im Sitzungsdialog steht sie unter **Erweitert > Tab-Farbe**; Export und Import übernehmen sie.
- Lokaler Tab, WSL oder Schnellverbindung: Die Farbe gilt, solange der Tab offen ist.

## Kontextmenü

Rechtsklick im Terminal: **Kopieren**, **Einfügen**, **Alles auswählen**, **Alles kopieren**, **Terminalinhalt speichern…** (als TXT, HTML oder RTF), **Terminal leeren**, **Schriftgröße zurücksetzen**, **Break-Signal senden** (nur serielle Sitzungen) und Protokolloptionen. Die Einstellung **Rechtsklick** kann stattdessen direkt einfügen.

## Schriftgröße ändern

**Strg+Umschalt+Plus**, **Strg+Umschalt+Minus** und **Strg+Umschalt+0** (Standard), oder **Strg** + Mausrad, oder Zwei-Finger-Zoom auf dem Touchpad. Die Menüeinträge stehen unter **Ansicht**.

Symbole aus Nerd Fonts (z. B. von `lsd`, `eza --icons` oder Starship) zeigt Werkterm mit jeder Terminalschrift an: Die Schrift „Symbols Nerd Font Mono“ ist eingebaut und springt nur für Zeichen ein, die der eingestellten Schrift fehlen. Eine eigene Nerd Font muss dafür nicht installiert sein.

## Sitzung protokollieren

- Ein Terminal: Tab-Kontextmenü oder **Terminal > Protokoll starten** / **Protokoll stoppen**.
- Eine Sitzung immer: im Sitzungsdialog unter **Erweitert** **Sitzung immer protokollieren**.
- Alle Sitzungen: **Einstellungen > Protokoll > Alle Sitzungen protokollieren**.
- **Terminal > Protokollordner öffnen** zeigt die Dateien.

Das Protokoll enthält, was das Terminal anzeigt, auch das Echo von Eingaben. Verdeckte Passworteingaben erscheinen nicht. Geheimnisse trotzdem nicht in Befehle oder Ausgaben schreiben. **Farb- und Steuercodes entfernen** (Einstellungen) macht Protokolle lesbarer.

## Sitzung beendet

Endet eine Sitzung, bleibt der Tab mit **Sitzung beendet** stehen:

| Taste | Wirkung |
| --- | --- |
| Return | Tab schließen |
| R | Im selben Tab neu verbinden (**Sitzung neu starten**) |
| S | Ausgabe in Datei speichern (**Terminalausgabe in Datei speichern**) |

Vor dem Trennen aktiver SSH-Verbindungen fragt Werkterm, wenn **Vor dem Trennen aktiver SSH-Verbindungen fragen** an ist. Beim Beenden listet die Rückfrage Verbindungen und laufende Tunnel auf.

## Monitoring-Leiste verwenden

**Ansicht > Monitoring-Leiste** blendet eine Statusleiste ein. Sie zeigt für SSH-Verbindungen zu Linux-Servern und für lokale Terminals (Linux, Windows, WSL):

- CPU-Last mit Verlauf der letzten 60 Messwerte, Last (1/5/15 min)
- RAM und Swap, Netzwerkdurchsatz
- Laufzeit, angemeldete Benutzer, Dateisysteme

Tooltips nennen Host, System und CPU-Kerne. Lokale Windows-Tabs zeigen keinen Swap (–). Für SSH-Ziele ohne Linux steht **Monitoring nicht verfügbar (kein Linux)**.

## Verifikation

- Tab öffnet sich und zeigt den Prompt: Terminal arbeitet.
- Protokoll läuft: Der Tab trägt einen Punkt (●); sein Tooltip nennt „Protokoll: <Pfad>“.

## Bekannte Einschränkungen

- Umbenannte Tabs behalten für Protokolldateinamen und **Zuletzt verwendet** den automatischen Namen.
- Administrator-Tabs werden beim Start nicht wiederhergestellt.
- Weitere Einschränkungen: [README.de.md, Bekannte Einschränkungen](../../../README.de.md#bekannte-einschränkungen).

Weiter: [SSH-Browser](ssh-browser.md)
