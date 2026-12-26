# Einstellungen

[Handbuch](README.md) · English: [Settings](../en/settings.md)

Die Einstellungen öffnen mit **Einstellungen…** (Menü **Einstellungen**) oder **Strg+,** (außer im Terminal) und gliedern sich in sieben Bereiche. Änderungen gelten sofort. Die Seite gilt für Werkterm 1.8.

## Allgemein

| Einstellung | Wirkung |
| --- | --- |
| **Sprache** | **Systemsprache**, **Deutsch**, **English** |
| **Oberflächengröße** | Skaliert die Oberfläche in Prozent |
| **Werkzeuge öffnen als** | **Tab** oder **Eigenes Fenster**; gilt für ASCII-Tabelle, SSH-Schlüssel, Zertifikate, offene Ports und SSH-Tunnel |
| **Hauptordner für Zertifikate** | Siehe [Zertifikate](certificates.md) |
| **Zuletzt verwendet leeren** | Leert die Liste auf dem Start-Tab |

## Terminal

| Einstellung | Wirkung |
| --- | --- |
| **Tux-Wanderer** | Leerlauf-Animation, siehe [Kleine Werkzeuge](small-tools.md#tux-wanderer) |
| **Einfügen bestätigen** | **Bei mehreren Zeilen**, **Immer**, **Nie**. **Gemerkte Auswahl zurücksetzen** löscht gemerkte Antworten |
| **Schriftart** | Standard (Cascadia Mono / DejaVu Sans Mono), installierte Schriften, importierte Schriften; **Alle Schriften anzeigen** |
| **Schrift importieren** | Lädt eine `.ttf`- oder `.otf`-Datei; **Schrift entfernen** löscht sie wieder |
| **Schriftgröße**, **Zeilenhöhe** | Größe 8 bis 32, Zeilenhöhe 1 bis 2 |
| **Cursorform** | **Block**, **Strich**, **Unterstrich**; **Cursor blinkt** |
| **Vor dem Trennen aktiver SSH-Verbindungen fragen** | Rückfrage beim Schließen |
| **Markierten Text automatisch kopieren** | Kopiert bei jeder Auswahl |
| **Rechtsklick** | **Kontextmenü** oder **Direkt einfügen (wie PuTTY)** |
| **Verlaufszeilen** | 1000 bis 100000 |
| **Zeitstempel je Zeile anzeigen** | Uhrzeit links neben jeder Terminalzeile. Beim Einschalten in einer laufenden Sitzung erscheinen auch die Zeiten der bisherigen Zeilen; ist die Prompt-Hervorhebung aus, beginnt die Anzeige mit der aktuellen Zeile |
| **Zeitformat** | Vorlagen wie `13:05:09`, `1:05:09 PM`, `13.12.2026 13:05` oder `Mo 13:05:09`; **Eigenes Format…** nimmt ein Muster mit Vorschau. Platzhalter: `yyyy`/`yy` Jahr, `MMMM`/`MMM`/`MM`/`M` Monat (Name lang/kurz, Zahl), `dddd`/`ddd` Wochentag lang/kurz, `dd`/`d` Tag, `HH`/`H` Stunde 24 h, `hh`/`h` Stunde 12 h, `tt` AM/PM, `mm`/`m` Minute, `ss`/`s` Sekunde. Text in `'…'` bleibt unverändert (z. B. `HH:mm 'Uhr'`). Die Spalte ist so breit wie der längste mögliche Text |
| **Benutzer und Rechner im Tab lokaler Shells zeigen** | Lokale Tabs heißen `benutzer@rechner`, siehe [Terminal](terminal.md#tabs-verwalten) |
| **Benutzer und Host statt Sitzungsname im Tab gespeicherter Sitzungen zeigen** | SSH-Tabs heißen `benutzer@host` mit dem Namen, den der Server meldet |
| **Farbschema** | **Aus Design**, integrierte oder importierte Schemata |
| **Farben aus MobaXterm importieren…** | Liest die Farben aus einer `MobaXterm.ini` |

## Editor

**Schriftgröße**, **Zeilenumbruch standardmäßig an**, **Tabbreite** (2, 4, 8) und **Vor dem Speichern auf dem Server fragen**. Siehe [Editor](editor.md).

## Protokoll

| Einstellung | Wirkung |
| --- | --- |
| **Protokollordner** | Zielordner der Protokolle (**Ordner wählen…**) |
| **Alle Sitzungen protokollieren** | Schreibt für jede Sitzung ein Protokoll |
| **Farb- und Steuercodes entfernen** | Macht Protokolle lesbarer |

Erscheinen Eingaben als Echo vom Server, stehen sie im Protokoll. Verdeckte Passworteingaben nicht.

## Design

Das Design legt Farben für **Oberfläche**, **Akzent und Status**, **Terminal**, **Editor** und **Monitoring** fest.

Mitgeliefert: **Werkterm Dunkel**, **Werklade Dunkel**, **Werklade Hell**, **Retro Lemminge**, **Retro Gerüst**, **Retro Hüpfer**.

### Design ändern

1. Unter **Design** ein Design wählen. Die Vorschau zeigt die Wirkung.
2. Farben ändern: Farbwähler oder Hex-Wert. Bei einem mitgelieferten Design legt Werkterm automatisch eine eigene Kopie an (**(Kopie)**).
3. Die Anzeige **Kontrast n:1 (empfohlen 4,5:1)** warnt bei schwer lesbaren Farbpaaren.

Weitere Aktionen: **Duplizieren**, **Umbenennen**, **Löschen** (mit Rückfrage), **Exportieren…** und **Importieren…**. Designs liegen im Datenordner unter `designs/`. Externe Änderungen an Designs lädt Werkterm nicht neu.

Zurück zum Ausgangszustand:

- **Änderungen verwerfen** stellt bei einem eigenen Design die Farben wieder her, die es beim Öffnen des Reiters **Design** hatte. Bei einer gerade angelegten Kopie sind das die Farben des mitgelieferten Designs.
- **Auf Original zurücksetzen** gibt einem eigenen Design nach Rückfrage alle Farben des mitgelieferten Designs zurück, aus dem es entstanden ist; Name und Design bleiben. Als Original gilt das mitgelieferte Design mit den meisten gleichen Farben, die Rückfrage nennt es.
- Der Pfeil neben einer geänderten Farbe setzt nur diese Farbe auf das Original zurück.
- **Standarddesign verwenden** wechselt nach Rückfrage zu **Werklade Dunkel**. Das eigene Design bleibt erhalten und lässt sich wieder auswählen oder mit **Löschen** entfernen. Steht das Terminal-Farbschema auf **Aus Design**, zeigt auch das Terminal wieder die Standardfarben.

### Icon-Sets verwenden

Icon-Sets tauschen die Symbole der Oberfläche aus.

1. Unter **Icons** ein **Icon-Set** wählen. **Standard** ist vorgegeben.
2. **Vorlage exportieren…** schreibt alle Icon-Namen als SVG-Dateien in einen Ordner. Vorhandene Dateien überschreibt der Export nicht.
3. Dateien bearbeiten. Dateinamen müssen den Icon-Namen entsprechen, z. B. `folder.svg`. Fehlende Icons verwendet Werkterm aus dem Standard. Die Klasse `class="wl-fill"` markiert Flächen, die im Set Werklade die Akzenttönung erhalten.
4. **Icon-Set importieren…** wählen und einen Namen vergeben.
5. **Löschen** (Icon-Set) entfernt das Set; danach gilt **Standard**.

Importierte SVG-Dateien prüft Werkterm. Ungültige Dateien, Dateien mit DOCTYPE oder Entitäten und zu große Dateien werden abgelehnt oder übersprungen. Icon-Sets liegen im Datenordner unter `icon-sets/`.

## Updates

**Beim Start nach Updates suchen** (ab 1.8.0 standardmäßig an; eine gespeicherte Einstellung „aus“ bleibt aus) und **Update-Kanal** (**Stable** oder **Test**). Siehe [Updates](updates.md).

## Datenordner

Zeigt den aktuellen Datenordner. **Ordner ändern…** wechselt ihn; Werkterm startet danach neu. Offene Verbindungen werden nach Rückfrage getrennt, laufende Tunnel gestoppt. Details und Verhalten bei nicht erreichbarem Ordner: [README.de.md, Datenordner](../../../README.de.md#datenordner).

Warnung: Die Dateien im Datenordner sind nicht verschlüsselt. Sie enthalten Hostnamen und Benutzernamen, aber keine Passwörter.

1. **Ordner ändern…** wählen und den Zielordner bestimmen. Werkterm meldet, ob dort schon Daten liegen.
2. Optional **Bisherige Daten dorthin kopieren** (nichts wird überschrieben, die Quelle bleibt unverändert).
3. **Übernehmen**. Werkterm startet neu.

Rollback: Den alten Ordner im selben Dialog erneut wählen. Ist der Ordner nicht erreichbar, bietet Werkterm **Erneut versuchen**, **Anderen Ordner wählen…** und **Standardordner verwenden**.

## Ansicht

Anzeigeoptionen stehen nicht in den Einstellungen, sondern im Menü **Ansicht**: Menüleiste und Werkzeugleiste (**Menüleiste anzeigen**, **Werkzeugleiste anzeigen**, **Beides**), Größe der Werkzeugleiste (**Kleine Buttons**, **Standard**, **Standard mit Beschriftung**), **Kompaktmodus**, Seitenleiste (ein-/ausblenden, **Links**, **Rechts**), **Tab-Nummern anzeigen**, **Schließen-Button anzeigen**, **Monitoring-Leiste**, Schriftgröße und **Vollbild** (F11).

Die Seitenleiste hat vier Bereiche: **Sitzungen**, **Werkzeuge**, **Makros** und **SSH-Browser**. Im Menü **Ansicht** ist der gerade offene markiert; ein anderer lässt sich dort oder über die Symbole wählen. **Seitenleiste anzeigen** blendet die ganze Leiste samt Symbolen ein oder aus.

Der **Kompaktmodus** blendet Menüleiste und Werkzeugleiste aus. Zurück geht es mit **Kompaktmodus beenden** rechts in der Statusleiste. F10 blendet das Menü vorübergehend ein, auch aus Terminal und Editor.

Weiter: [Updates](updates.md)
