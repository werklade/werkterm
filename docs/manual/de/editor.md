# Editor

[Handbuch](README.md) · English: [Editor](../en/editor.md)

Der Editor öffnet lokale und entfernte Textdateien mit Syntaxfarben, Suchen und Ersetzen, Farbcode-Hinterlegung und Steuerung der Zeilenenden. Die Seite gilt für Werkterm 1.8.

![Editor mit Syntaxfarben](../../appstream/werkterm-editor-1.png)

## Datei öffnen

- Remote: im [SSH-Browser](ssh-browser.md) auf die Datei doppelklicken oder **Im Editor öffnen** wählen. Werkterm lädt sie per SFTP in den App-Cache.
- Lokal: **Werkzeuge > Lokale Datei öffnen…**.

Der Editor lehnt Binärdateien, Dateien über 10 MiB und Dateien ab, die nicht als UTF-8 kodiert sind.

## Datei speichern

1. **Strg+S** drücken oder **Speichern** in der Werkzeugleiste wählen.
2. Bei Remote-Dateien erscheint **Datei auf dem Server überschreiben?**. Mit **Auf Server speichern** bestätigen. Das Kästchen **Für diese Datei nicht mehr fragen** unterdrückt die Rückfrage für diese Datei.
3. Werkterm lädt über denselben SFTP-Kanal hoch und erhält die Dateirechte.

Die Rückfrage lässt sich global abschalten: **Einstellungen > Editor > Vor dem Speichern auf dem Server fragen**.

Hinweis: Das Speichern überschreibt die Datei auf dem Server sofort. Dienste, die sie nutzen, brauchen eventuell einen Neustart oder müssen die Konfiguration neu laden. Wurde die Datei im sudo-Modus geöffnet, schreibt Werkterm sie als root.

### Änderung auf dem Server

Hat sich die Datei auf dem Server seit dem Öffnen geändert, erscheint **Datei wurde auf dem Server geändert** mit **Überschreiben** oder **Neu laden**. **Neu laden** verwirft lokale Änderungen nach Rückfrage.

Die Erkennung nutzt Dateigröße und sekundengenaue Änderungszeit. Gleich große Änderungen innerhalb einer Sekunde können unbemerkt bleiben.

Schlägt das Speichern fehl, bleibt der Inhalt im Editor erhalten; erneut speichern.

## Werkzeugleiste und Statusleiste

| Element | Funktion |
| --- | --- |
| **Speichern** | Strg+S |
| **Rückgängig**, **Wiederholen** | Strg+Z, Strg+Umschalt+Z |
| **Suchen / Ersetzen** | Strg+F, Strg+H |
| **Zeilenumbruch ein-/ausschalten** | Lange Zeilen umbrechen |
| CRLF, LF, CR | Zeilenenden, siehe unten |

Die Statusleiste zeigt Zeile und Spalte, die Zahl markierter Zeichen, **Gemischt** bei gemischten Zeilenenden, **Schreibgeschützt** und die erkannte Sprache.

Die Suche unterscheidet **Groß-/Kleinschreibung**, **Ganzes Wort** und **Regulärer Ausdruck**; **Zu Zeile springen** springt zu einer Zeilennummer. Syntaxfarben und Code-Faltung stehen für die erkannten Sprachen bereit.

## Zeilenenden wählen

Drei Schaltflächen setzen das Zeilenende: Windows-Logo = CRLF, Tux = LF, Apple-Logo = CR. Die aktive ist hervorgehoben. Werkterm erkennt das Zeilenende beim Laden an den Rohbytes und setzt die Datei beim Speichern mit dem gewählten Zeilenende zusammen.

Enthält die Datei gemischte Zeilenenden, zeigt der Editor **Gemischte Zeilenenden (LF n, CRLF n, CR n)**. Dann:

- Gewünschtes Zeilenende über die drei Schaltflächen wählen, oder
- **Vereinheitlichen** klicken; das übernimmt das häufigste Zeilenende der Datei.

Vorher lässt sich die Datei nicht speichern. Die Kodierung (UTF-8 mit oder ohne BOM) bleibt erhalten.

## Farbcodes erkennen

Farbcodes wie `#1769ff`, `#fff`, `#rrggbbaa` oder `rgb(…)` und `rgba(…)` erscheinen mit ihrer eigenen Farbe als Hintergrund. Die Schriftfarbe wählt Werkterm nach wahrgenommener Helligkeit (ITU-R BT.601): Schwarz auf hellen, Weiß auf dunklen Farben. Transparente Farben mischt Werkterm vorher auf den Editorhintergrund.

![Farbcodes im Editor](../../screenshots/editor-colors.png)

## Einstellungen

Unter **Einstellungen > Editor**: Schriftgröße, **Zeilenumbruch standardmäßig an**, **Tabbreite** (2, 4 oder 8) und die Rückfrage vor dem Speichern. Siehe [Einstellungen](settings.md).

## Fehlerbehebung

| Meldung | Ursache und Abhilfe |
| --- | --- |
| Die Datei ist nicht als UTF-8 kodiert. | Nur UTF-8 wird unterstützt. Datei vorher umwandeln. |
| Binärdateien lassen sich nicht im Editor öffnen. | Dafür ein anderes Werkzeug verwenden. |
| Die Datei ist für den Editor zu groß. | Grenze 10 MiB. |
| Die SSH-Sitzung wurde beendet. | Der Inhalt bleibt im Editor. Sitzung neu verbinden und erneut speichern. |
| Der sudo-Modus ist nicht mehr aktiv. | Im SSH-Browser erneut aktivieren; der Inhalt bleibt erhalten. |
| Speichern fehlgeschlagen – die Datei ist möglicherweise unvollständig. | Inhalt bleibt im Editor; erneut speichern. Falls genannt, liegt eine Sicherung am angegebenen Pfad. |

Weiter: [Zertifikate](certificates.md)
