# Sitzungen

[Handbuch](README.md) · English: [Sessions](../en/sessions.md)

Sitzungen speichern Verbindungsdaten für SSH, Telnet und serielle Geräte, ordnen sie in Ordnern und lassen sich aus MobaXterm oder WindTerm importieren. Die Seite gilt für Werkterm 1.8.

## Sitzung anlegen

1. **Sitzungen > Neue Sitzung…** wählen, oder in der Seitenleiste unter **Sitzungen** auf **Neue Sitzung** klicken.
2. **Art** wählen: **SSH**, **Telnet** oder **Seriell**.
3. **Name** und optional **Ordner** eintragen, z. B. `Arbeit/Server`. Fehlende Ordner entstehen automatisch.
4. Die Felder der Art ausfüllen (siehe unten) und speichern.

Eine Sitzung öffnet sich per Doppelklick, per Enter oder über **Verbinden** im Kontextmenü.

### SSH

| Feld | Bedeutung |
| --- | --- |
| **Host**, **Port** | Ziel, z. B. `server.example.com`, Port 22 |
| **Benutzer** | Leer lassen: Werkterm fragt beim Verbinden |
| **Anmeldung** | **Standard (Agent/~/.ssh)**, **Schlüsseldatei** (auch `.ppk`), **Passwort (im Schlüsselbund)**, **Beim Verbinden fragen** |

Lässt sich bei **Schlüsseldatei** die gewählte Datei nicht verwenden (zum Beispiel leer, nicht gefunden oder vom Server abgelehnt), nennt der Passwortdialog Datei und Grund. Die Anmeldung mit Passwort bleibt möglich.

Bei **Passwort (im Schlüsselbund)** bleibt das Feld **Passwort** leer, wenn das gespeicherte Passwort bleiben soll.

Unter **Erweitert**:

| Feld | Bedeutung |
| --- | --- |
| **Sprungserver** | Andere gespeicherte SSH-Sitzung als Zwischenstation, wie `ssh -J`; Ketten bis 5 Stationen |
| **Intervall (Sekunden)** | Keepalive, 0 bis 3600; 0 schaltet ihn aus |
| **Unbeantwortete Keepalives** | 1 bis 100 |
| **Erweiterte SSH-Optionen** | Eine Option je Zeile als `Option=Wert`; unterstützt: `KexAlgorithms`, `HostKeyAlgorithms`, `PubkeyAcceptedAlgorithms`, `Ciphers`, `MACs`, `ConnectTimeout`, `ServerAliveInterval`, `ServerAliveCountMax`. Sehr alte Server, die nur DSA anbieten: `HostKeyAlgorithms=+ssh-dss`, für einen eigenen DSA-Schlüssel zusätzlich `PubkeyAcceptedAlgorithms=+ssh-dss`. Werkterm warnt dann vor schwachen Algorithmen |

`ServerAliveInterval` und `ServerAliveCountMax` in den SSH-Optionen gehen den Keepalive-Feldern vor. Werkterm warnt, wenn die Optionen schwache Algorithmen aktivieren; das nur für alte Server nutzen. Die Optionen gelten nicht für den Sprungserver.

### Telnet

**Host**, **Port** und **Benutzer**. Telnet ist unverschlüsselt: Passwörter gehen im Klartext über das Netz. Für Telnet gibt es keinen SSH-Browser.

### Seriell

| Feld | Bedeutung |
| --- | --- |
| Gerät | z. B. `/dev/ttyUSB0` oder `COM3`; **Aktualisieren** liest die Liste neu |
| **Baudrate** | Liste oder **Andere…** mit **Eigene Baudrate** |
| **Datenbits**, **Parität**, **Stoppbits** | Parität: **Keine**, **Ungerade**, **Gerade** |
| **Flusskontrolle** | **Keine**, **Software (XON/XOFF)**, **Hardware (RTS/CTS)** |
| **Enter sendet**, **Lokales Echo** | Eingabeverhalten |

Fehlt unter Linux die Berechtigung für das Gerät, hilft [Serielle Rechte](small-tools.md#serielle-rechte-unter-linux).

### Für alle Arten

Unter **Erweitert**: **Sitzung immer protokollieren** und, sobald für die Sitzung eine Einfüge-Auswahl gemerkt ist, **Gemerkte Einfüge-Auswahl zurücksetzen**.

## Sitzungen ordnen

Die Seitenleiste **Sitzungen** zeigt Ordner und Sitzungen. Das Suchfeld **Sitzungen suchen…** filtert; mit Umschalt und Strg lassen sich mehrere Einträge markieren.

Das Kontextmenü bietet je nach Auswahl: **Verbinden**, **Bearbeiten**, **Verschieben nach…**, **Neuer Ordner…**, **Ordner umbenennen** (auch **F2**), **Leeren Ordner entfernen**, **Ordner exportieren…**, **Ordner mit allen Sitzungen löschen**, **Sitzung löschen**.

- Verschieben: auf einen Ordner ziehen oder **Verschieben nach…**. Im Pfad trennt `/` die Ebenen; fehlende Ordner entstehen. Ein verschobener Ordner wird mit einem gleichnamigen Zielordner ohne Rückfrage zusammengeführt. Beim Umbenennen auf einen vorhandenen Namen fragt Werkterm vorher (**Zusammenführen**).
- Nach dem Verschieben von Sitzungen und dem Umbenennen oder Verschieben von Ordnern zeigt die Fußleiste etwa 10 Sekunden lang **Rückgängig**. Löschen, neue Ordner und Änderungen an Sitzungen lassen sich so nicht zurücknehmen.
- Beim Löschen entfernt Werkterm gespeicherte Passwörter dieser Sitzungen aus dem Schlüsselbund. Eine Sitzung, die als Sprungserver oder in einem SSH-Tunnel dient, lässt sich nicht löschen.
- **Gespeicherte Sitzungen öffnen** im Menü **Sitzungen** zeigt den Bereich **Sitzungen** der Seitenleiste und setzt den Cursor ins Suchfeld.

## Sitzungen exportieren

1. **Sitzungen > Sitzungen exportieren…** wählen, oder in der Seitenleiste **Exportieren** (alle oder nur die ausgewählten).
2. Ein Ordner lässt sich über **Ordner exportieren…** im Kontextmenü sichern.
3. Zieldatei wählen. Vorgabe: `werkterm-sitzungen-<Datum>.json`.

Der Export enthält keine Passwörter. Beim Import auf einem anderen Rechner fragen Sitzungen daher nach dem Passwort.

## Sitzungen importieren

Importieren: **Sitzungen > Import aus Werkterm-Datei…**, **Import aus MobaXterm…** oder **Import aus WindTerm…**, oder in der Seitenleiste **Importieren**.

![Importdialog mit Vorschau](../../screenshots/sessions-import.png)

1. Quelldatei wählen:
   - Werkterm: eine zuvor exportierte JSON-Datei.
   - Import aus MobaXterm: `MobaXterm.ini` oder `*.mxtsessions`. Übernommen werden SSH- und Telnet-Sitzungen.
   - Import aus WindTerm: `user.sessions` oder `profiles.config`. Übernommen werden nur SSH-Sitzungen.
2. **Vorschau laden**. Die Tabelle zeigt **Name**, **Ordner**, **Ziel** und **Schlüssel**. Duplikate sind markiert (**Duplikat**, **bereits vorhanden**).
3. Mit **Alle** oder **Keine** und den Kästchen auswählen.
4. **Importieren**.

Hinweise:

- Verschlüsselte Passwörter aus MobaXterm und WindTerm werden nicht wiederhergestellt. Betroffene Sitzungen fragen beim Verbinden nach dem Passwort.
- Ab 1.8.0 (MobaXterm, WindTerm): Verweisen die Sitzungen auf Schlüsseldateien, listet der Dialog unter **Schlüsseldateien** jede Datei und zeigt, ob sie auf diesem Computer **Vorhanden** ist oder **Fehlt**; fehlende sind hervorgehoben.
  - Eine **Ersatzdatei** für alle Sitzungen mit demselben Pfad trägt man in der Liste ein oder wählt sie mit **Durchsuchen…**. **Zurücksetzen** entfernt den Ersatz.
  - Für eine einzelne Sitzung in der Tabelle **Ändern…** wählen. Die Wahl je Sitzung geht der Wahl je Pfad vor.
  - Sitzungen ohne Änderung behalten den ursprünglichen Pfad.
  - Netzwerk- und Geräte-Pfade (z. B. `\\server\share`) prüft Werkterm nicht, damit eine Importdatei keine Verbindung zu anderen Rechnern auslöst.
- WindTerm **OneKey**-Zugangsdaten werden nicht übernommen. Benutzer und Anmeldung ordnet man im Dialog unter **OneKey-Zuordnung** zu.
- Zeigt `profiles.config` auf einen Windows-Pfad, die Datei `user.sessions` aus dem WindTerm-Profil kopieren und direkt auswählen.
- Terminalfarben aus MobaXterm: **Einstellungen > Terminal > Farben aus MobaXterm importieren…** (siehe [Einstellungen](settings.md)).

## Sicherheit

- Passwörter liegen nur im Schlüsselbund des Systems (Windows-Anmeldeinformationsverwaltung bzw. Secret Service), nie in `sessions.json`.
- Werkterm prüft den Host-Schlüssel gegen `known_hosts`. Ein unbekannter Schlüssel erscheint mit Fingerabdruck zur Bestätigung (**Vertrauen und verbinden**). Bei einer Änderung den neuen Fingerabdruck über einen unabhängigen Kanal prüfen. **Alten Schlüssel ersetzen** entfernt alle bisherigen Schlüssel für diese Adresse und diesen Port und legt vorher die Sicherung `known_hosts.old` neben `known_hosts` an. Ist `known_hosts` ein symbolischer Link, liegt die Sicherung neben der Zieldatei und trägt deren Namen mit der Endung `.old`. **Zusätzlich aufnehmen** behält die bisherigen Schlüssel. Widerrufene Schlüssel werden abgelehnt.
- Ohne verfügbaren Schlüsselbund fragt Werkterm das Passwort beim Verbinden ab.

## Fehlerbehebung

| Meldung | Ursache und Abhilfe |
| --- | --- |
| Kein Schlüsselbund verfügbar | Secret Service oder D-Bus fehlt, häufig unter WSL. Anmeldung **Beim Verbinden fragen** wählen. |
| Schlüsselbund ist gesperrt | Schlüsselbund entsperren oder **Beim Verbinden fragen** wählen. |
| Hostschlüssel hat sich geändert | Im Zweifel abbrechen. Nach einer Neuinstallation den bestätigten Schlüssel ersetzen. Bei verschiedenen Servern unter derselben Adresse den bestätigten neuen Schlüssel zusätzlich aufnehmen. |

Weiter: [Terminal](terminal.md)
