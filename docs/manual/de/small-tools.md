# Kleine Werkzeuge

[Handbuch](README.md) · English: [Small tools](../en/small-tools.md)

Kurzbeschreibung der kleineren Werkzeuge: SSH-Schlüssel erzeugen, offene Ports, ASCII-Tabelle, Root-Terminal, Prozesse, Hardware, Tux-Wanderer und die Hilfe für serielle Rechte. Die Seite gilt für Werkterm 1.8.

Die Werkzeuge ASCII-Tabelle, SSH-Schlüssel, Zertifikate, offene Ports und SSH-Tunnel öffnen als Tab oder in einem eigenen Fenster (**Einstellungen > Allgemein > Werkzeuge öffnen als**). Jedes Werkzeug bietet zusätzlich **In eigenem Fenster öffnen** bzw. **Als Tab öffnen**.

## SSH-Schlüssel erzeugen

Erzeugt ein Schlüsselpaar und speichert es als Datei. **Werkzeuge > SSH-Schlüssel erzeugen**.

1. **Typ** wählen: ed25519 oder RSA. Bei RSA **Schlüssellänge** wählen (Vorgabe 3072 Bit).
2. Optional **Kommentar** eintragen.
3. Eine **Passphrase (optional)** setzen und unter **Passphrase wiederholen** bestätigen.
4. **Erzeugen** klicken. **Öffentlicher Schlüssel** erscheint im Feld.
5. **Privaten Schlüssel speichern…** und **Öffentlichen Schlüssel speichern…** wählen und Ziele festlegen.

Warnungen:

- Existiert die Zieldatei, fragt Werkterm **Schlüsseldatei überschreiben?**. Der bisherige Inhalt geht beim Überschreiben verloren; vorhandene Schlüssel vorher sichern.
- Unter Windows schränkt Werkterm die Dateirechte der Schlüsseldatei nicht ein. Eine Passphrase ist dort empfohlen; ohne Passphrase fragt Werkterm vor dem Speichern nach.
- Den öffentlichen Schlüssel trägt man auf dem Server in `~/.ssh/authorized_keys` ein. Den privaten Schlüssel nie weitergeben.

## Offene lokale Ports

Listet lauschende Ports dieses Rechners mit **Protokoll**, **Adresse**, **Port**, **PID** und **Prozess**. **Werkzeuge > Offene lokale Ports**; **Ports filtern…** schränkt die Liste ein.

Für Prozessnamen anderer Benutzer sind Root-Rechte nötig. Werkterm liest nur lokale Betriebssystemdaten und scannt kein Netzwerk.

## ASCII-Tabelle

**Werkzeuge > ASCII-Tabelle** zeigt die Zeichen 0 bis 127 mit **Dez**, **Hex**, **Okt**, **Zeichen** und **Bezeichnung**.

- Suchfeld: Zeichen, Dezimalzahl, `0x`-Hexwert oder Name.
- **128–255 (ISO-8859-1)** blendet den erweiterten Bereich ein.
- Ein Klick auf einen Wert kopiert ihn.

## Root-Terminal (Linux)

Warnung: Alle Eingaben im Tab wirken mit Root-Rechten.

**Werkzeuge > Root-Terminal** öffnet einen Tab (**Root**), der `sudo -i` auf dem lokalen Rechner startet. sudo fragt im Tab nach dem Passwort. Nur unter Linux.

## Laufende Prozesse (Linux)

**Werkzeuge > Laufende Prozesse** öffnet einen Tab (**Prozesse**), der `htop` startet, falls installiert, sonst `top`. Danach bleibt die Shell offen. Nur unter Linux.

## Hardware anzeigen

**Werkzeuge > Hardware anzeigen** öffnet einen Tab (**Hardware**) mit einer schreibgeschützten Hardware-Übersicht aus einem mitgelieferten Skript (Linux: Shell-Skript, Windows: PowerShell). Danach bleibt die Shell offen.

## Tux-Wanderer

Eine Leerlauf-Animation: Nach einer Zeit ohne Eingabe laufen Pinguine über das Fenster.

- **Werkzeuge > Tux-Wanderer starten** startet die Animation sofort.
- Unter **Einstellungen > Terminal > Tux-Wanderer**: **Tux-Wanderer aktivieren**, **Inaktivität (Minuten)** (1 bis 120), **Anzahl Tuxe** (1 bis 8), **Tempo**, **Fallgeschwindigkeit**, **Grablust**, **Leistung** und **Jetzt testen**.
- **Anzahl Tuxe**: Die Retro-Szenen der Designs zeigen höchstens 6 (Lemminge), 5 (Hüpfer) bzw. 3 (Gerüst) Tuxe.
- **Tempo** (**Langsam**, **Normal**, **Schnell**, **Sehr schnell**) beschleunigt oder verlangsamt alle Szenen: Laufen, Fallen, Graben und Klettern.
- **Fallgeschwindigkeit** (**Langsam**, **Normal**, **Schnell**) und **Grablust** (**Aus**, **Wenig**, **Normal**, **Viel**) wirken im klassischen Wanderer und bei den Lemmingen. Mit **Aus** gräbt kein Tux Löcher in den Text.
- **Leistung**: **Normal** zeichnet 30 Bilder pro Sekunde. **Sparsam** zeichnet 5 Bilder pro Sekunde und zeigt höchstens 2 Tuxe; das entlastet Rechner ohne Grafikkarte. Die Tuxe laufen gleich schnell, aber ruckeliger. Mit **Normal** gilt wieder die vorher eingestellte Anzahl.
- **Virtuelle Maschinen (Linux)**: Erkennt Werkterm eine virtuelle Maschine, startet der Tux-Wanderer dort nicht von selbst, weil oft der Prozessor die Grafik berechnet. **Jetzt testen** und **Werkzeuge > Tux-Wanderer starten** gehen weiterhin. **In dieser virtuellen Maschine trotzdem von selbst starten** erlaubt den Start nach der Inaktivität; der Schalter erscheint nur in virtuellen Maschinen und gilt für dieses Gerät.

## Serielle Rechte unter Linux

Fehlt für ein serielles Gerät die Berechtigung, zeigt Werkterm **Keine Berechtigung für <Gerät>**. Die Hilfe ermittelt die Gerätegruppe (z. B. `dialout` oder `uucp`).

Warnung: Der Befehl ändert Benutzergruppen des Systems und braucht Root-Rechte. Befehl vor der Ausführung lesen. Kann Werkterm die Gruppe nicht ermitteln, ist `dialout` nur eine Vermutung und vor der Ausführung zu prüfen.

1. Werkzeug für die Rechte wählen (empfohlen markiert) und den **Vollständigen Befehl** prüfen.
2. **Im lokalen Terminal ausführen** wählen; die Passworteingabe erfolgt im lokalen Terminal. Alternativ **Befehl kopieren** und selbst ausführen.
3. Ab- und wieder anmelden. Die Gruppe wirkt erst danach; sofort wirkt sie in einer Shell, die mit dem Gruppenbefehl gestartet wird (der Dialog nennt ihn).
4. **Erneut verbinden**.

Fehlen die nötigen Werkzeuge, zeigt der Dialog sie und den Installationshinweis für root.

## Bekannte Einschränkungen

- Die Berechtigungshilfe ist in der paketierten Anwendung noch nicht an echten Geräten getestet, siehe [README.de.md, Bekannte Einschränkungen](../../../README.de.md#bekannte-einschränkungen).

Weiter: [Einstellungen](settings.md)
