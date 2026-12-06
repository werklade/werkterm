# SSH-Browser

[Handbuch](README.md) · English: [SSH browser](../en/ssh-browser.md)

Der SSH-Browser zeigt das Dateisystem der aktiven Sitzung neben dem Terminal. Er überträgt Dateien, legt Ordner an, ändert Rechte und öffnet Dateien im Editor. Die Seite gilt für Werkterm 1.8.

## Voraussetzungen

- Aktive SSH-Sitzung. Für Telnet- und serielle Sitzungen gibt es den Browser nicht (**Für Telnet/Seriell nicht verfügbar**).
- SFTP auf dem Server für alle Schreibaktionen und Übertragungen. Ohne SFTP fällt Werkterm auf ein schreibgeschütztes Listing mit `ls` zurück; das braucht GNU coreutils (nicht BusyBox oder BSD).
- Für den sudo-Modus: sudo-Rechte und ein `sftp-server`-Programm auf dem Server.

## Browser öffnen

1. In der Seitenleiste das Weltkugel-Symbol **SSH-Browser** wählen. Ein Klick auf das aktive Symbol klappt die Leiste ein.
2. Die Überschrift nennt die Quelle: **SSH: <Sitzung>**, **WSL: <Distribution>** oder **Lokal**.
3. Im Feld **Pfad (leer: Home)** lässt sich ein Pfad eintippen.

![Terminal mit SFTP-Browser](../../screenshots/terminal-sftp.png)

Die Breite der Seitenleiste ändert man durch Ziehen am Rand. Ein Doppelklick auf den Rand (oder Pos1 bei fokussiertem Rand) stellt die Standardbreite wieder her. Die Leiste lässt sich unter **Ansicht > Seitenleiste** nach links oder rechts legen.

## Dem Terminalordner folgen

Mit **Terminalordner folgen** wechselt der Browser mit, wenn der Ordner im Terminal wechselt. Werkterm wertet dafür OSC-7-Sequenzen aus.

| Schalter | Wirkung |
| --- | --- |
| **Terminalordner folgen** | Browser folgt dem Terminal |
| **Shell-Integration** | Aktiviert OSC 7 in neuen lokalen und WSL-Sitzungen |
| **PROMPT_COMMAND in SSH-Sitzungen** | Aktiviert OSC 7 einmalig in neuen SSH-Sitzungen. Nur Bash; auf dem Server wird keine Datei geändert |

Unter Windows funktioniert das Folgen in PowerShell- und WSL-Tabs, nicht in Eingabeaufforderung-Tabs.

## Dateien und Ordner verwalten

Die Werkzeugleiste des Browsers:

| Schaltfläche | Wirkung |
| --- | --- |
| **Ordner hoch** | Eine Ebene nach oben |
| **Aktualisieren** | Liste neu laden |
| **Hochladen** | Dateien oder Ordner hochladen |
| **Herunterladen** | Auswahl herunterladen |
| **Neuer Ordner**, **Neue Datei** | Anlegen |
| **Löschen**, **Umbenennen**, **Im Editor öffnen** | Wie im Kontextmenü |
| **sudo-Modus** (Schlüssel-Symbol) | Browser mit sudo-Rechten, siehe unten |

Die Liste zeigt **Name**, **Größe** und **Geändert** und lässt sich durch Klick auf die Spaltenköpfe sortieren. Mit Umschalt und Strg markiert man mehrere Einträge.

Rechtsklick auf einen Eintrag:

| Eintrag | Wirkung |
| --- | --- |
| **Im Editor öffnen** | Öffnet die Datei im [Editor](editor.md) |
| **Herunterladen**, **Hochladen** | Übertragung |
| **Zum Herausziehen bereitstellen** | Lädt vorab herunter; danach lässt sich die Datei in den Dateimanager ziehen |
| **Umbenennen** | Neuer Name |
| **Löschen** | Mit Rückfrage, Ordner rekursiv |
| **Rechte…** | Rechtedialog |
| **Pfad kopieren** | Pfad in die Zwischenablage |
| **Pfad ins Terminal einfügen** | Auch per mittlerer Maustaste |
| **Eigenschaften** | Pfad, Typ, Größe, Änderungsdatum, Besitzer, Gruppe, Rechte |
| **Zum Vergleich merken** | Siehe [Dateien vergleichen](compare.md) |
| **Als Zertifikat öffnen** | Zeigt die Datei im Zertifikatswerkzeug |

Dateien lassen sich auch aus dem Dateimanager in den Browser ziehen (Upload) oder auf einen Ordner im Browser ziehen (Verschieben, mit Rückfrage).

## Dateien übertragen

Übertragungen laufen in einer Warteschlange mit Fortschritt und Abbruch. Existiert das Ziel, fragt Werkterm: **Überschreiben**, **Überspringen** oder **Alle überschreiben**.

Grenzen bei Ordnern: höchstens 10.000 Einträge und 32 Ebenen; symbolische Links werden übersprungen. Jede Datei ist eine eigene Übertragung, viele kleine Dateien dauern entsprechend länger. Unter Windows überspringt der Download Namen, die Windows nicht speichern kann.

## Rechte ändern

Warnung: Rekursive Rechteänderungen lassen sich nicht automatisch zurücknehmen. Bisherige Rechte vorher notieren; der Dialog zeigt sie unter **Aktuelle Rechte:**. Symlinks werden übersprungen.

![Rechtedialog mit sudo-Modus](../../screenshots/permissions-sudo.png)

1. Rechtsklick auf Datei oder Ordner, **Rechte…**.
2. Im Raster **Besitzer**, **Gruppe** und **Andere** die Rechte **Lesen**, **Schreiben**, **Ausführen** setzen, oder das Feld **Oktal** (3 bis 4 Ziffern) nutzen.
3. Für Ordner optional **Erweitert** öffnen: **Rekursiv anwenden**, dann **Alle Einträge gleich** oder **Ordner und Dateien getrennt** mit je einem Oktalwert.
4. **Anwenden**. Bei rekursiven Änderungen fragt Werkterm vorher nach und zeigt danach, wie viele Einträge geändert wurden oder fehlschlugen.

## sudo-Modus verwenden

1. Auf das Schlüssel-Symbol **sudo-Modus** klicken.
2. sudo-Passwort eingeben. Es geht nur an sudo und wird nicht gespeichert.
3. Der Browser arbeitet danach mit root-Rechten (**sudo-Modus aktiviert**). Erneut klicken deaktiviert ihn.

Der Modus gilt nur für SSH-Sitzungen. Der Editor schreibt in diesem Modus geöffnete Dateien als root.

## Verifikation

- Nach **Hochladen** erscheint die Datei in der Liste und die Statusleiste meldet **Upload abgeschlossen**.
- Nach **Rechte ändern** zeigt **Eigenschaften** die neuen Rechte.

## Fehlerbehebung

| Meldung | Ursache und Abhilfe |
| --- | --- |
| **Nur mit SFTP verfügbar** | Der Server bietet kein SFTP; nur Anzeigen ist möglich. |
| **sftp-server nicht gefunden** | sudo-Modus braucht ein `sftp-server`-Programm auf dem Server. |
| **sudo nicht erlaubt** / **sudo verlangt ein Passwort** | Benutzer hat keine sudo-Rechte bzw. Passwort fehlt. |
| **Falsches sudo-Passwort; nicht erneut gesendet** | sudo hat das Passwort abgelehnt. Werkterm sendet es höchstens einmal und erst, wenn sudo danach fragt. Passwort prüfen. |
| Server liefert keine Liste | Server ohne SFTP und ohne GNU `ls`: Fehlermeldung statt Liste. |

## Bekannte Einschränkungen

- Herausziehen aus dem Browser startet unter manchen Wayland-Desktops nicht; Werkterm meldet das. In der experimentellen Wayland-Sitzung von Cinnamon kommen aus dem Dateimanager gezogene Dateien nicht an; dann **Hochladen** verwenden.
- Weitere Einschränkungen: [README.de.md, Bekannte Einschränkungen](../../../README.de.md#bekannte-einschränkungen).

Weiter: [Editor](editor.md)
