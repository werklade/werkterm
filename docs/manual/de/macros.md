# Makros

[Handbuch](README.md) · English: [Macros](../en/macros.md)

Makros spielen aufgezeichnete oder von Hand geschriebene Eingaben in ein Terminal ein. Die Seite gilt für Werkterm 1.8.

Warnung: Makrotexte liegen im Klartext in `macros.json`. Keine Passwörter aufzeichnen oder eintragen. Für Geheimnisse den Schritt **Rückfrage** mit **Maskierte Eingabe** verwenden.

## Makro aufnehmen

1. In der Seitenleiste **Makros** öffnen, oder **Makros > Aufnahme starten** wählen. Im Panel heißt die Schaltfläche **Aufnehmen**.
2. Optional **Pausen aufzeichnen** aktivieren, damit Wartezeiten zwischen Eingaben als Warteschritte erscheinen.
3. Im aktiven Terminal tippen. Das Panel zeigt **Aufnahme läuft (n Zeichen)**; der Tab trägt die Markierung **Aufnahme läuft**.
4. **Stoppen** (oder **Makros > Aufnahme stoppen**) beendet die Aufnahme. Der Editor **Makro bearbeiten** öffnet sich.
5. **Name** vergeben, optional ein Tastenkürzel setzen, speichern.

Alles, was während der Aufnahme getippt wird, landet im Klartext im Makro. Der Dialog **Makro aufnehmen** weist darauf hin: Während der Aufnahme keine Passwörter eingeben, sondern danach einen Rückfrage-Schritt anlegen.

## Makro von Hand anlegen

1. **Makros > Neues Makro…** wählen.
2. **Name** eintragen (1 bis 80 Zeichen).
3. Schritte hinzufügen mit **Text hinzufügen**, **Wartezeit hinzufügen** oder **Rückfrage hinzufügen**. Mit **Hoch** und **Runter** ändert man die Reihenfolge.
4. Speichern.

### Schrittarten

| Schritt | Inhalt |
| --- | --- |
| **Text** | Wird ins Terminal getippt. Escapes: `\n` Enter, `\t` Tab, `\e` ESC, `\x03` Strg+C, `\\` Backslash, `\xNN` beliebiges Byte in Hex |
| **Warten** | Pause in Millisekunden, 0 bis 60000 |
| **Rückfrage** | Fragt beim Abspielen nach einem Wert (**Beschriftung**, 1 bis 200 Zeichen). Mit **Maskierte Eingabe** erscheint die Eingabe verdeckt und das Makro enthält sie nicht |

**In Rückfrage umwandeln** macht aus einem Textschritt eine Rückfrage.

Grenzen: höchstens 500 Schritte und 64 KB Text je Makro. Bei Erreichen der Grenze stoppt die Aufnahme; vor dem Speichern die Schritte prüfen.

## Tastenkürzel vergeben

Im Feld **Tastenkürzel** die Kombination drücken; Rücktaste löscht sie. Erlaubt sind Alt-Kombinationen und Funktionstasten. Kürzel, die mit App-Kürzeln kollidieren oder schon vergeben sind, lehnt Werkterm ab.

## Makro abspielen

- Im Menü **Makros** den Eintrag mit dem Namen wählen (ein Kürzel steht daneben), oder das Tastenkürzel drücken.
- Im Panel **Makros**: Rechtsklick, **Abspielen**.
- Das Makro läuft im aktiven Terminal. Fehlt ein aktives Terminal, meldet Werkterm **Kein aktives Terminal für das Makro**.
- **Makro abbrechen** in der Fußleiste stoppt die Wiedergabe.

Die Wiedergabe umgeht bewusst die Einfüge-Rückfrage. Makros mit Befehlen daher vor dem ersten Lauf prüfen, besonders vor dem Einsatz auf Servern.

## Makro verwalten

Rechtsklick auf ein Makro im Panel: **Abspielen**, **Bearbeiten**, **Duplizieren**, **Löschen**. Löschen fragt nach und ist endgültig. **Makros > Makros verwalten** öffnet das Panel.

Makros liegen im Datenordner in `macros.json` (siehe [README.de.md, Datenordner](../../../README.de.md#datenordner)) und wandern mit ihm auf andere Geräte.

## Verifikation

Nach dem Abspielen meldet die Statusleiste **Makro abgespielt**. Bei Fehlern erscheint **Makro konnte nicht abgespielt werden** oder **Makro abgebrochen**.

## Fehlerbehebung

| Meldung | Ursache und Abhilfe |
| --- | --- |
| Zuerst Aufnahme oder Wiedergabe beenden | Es läuft schon eine Aufnahme oder Wiedergabe. |
| Ungültige Escape-Sequenz | Erlaubt sind `\n`, `\t`, `\e`, `\xNN`, `\\`. |
| Tastenkürzel bereits vergeben | Anderes Kürzel wählen. |
| Terminal nicht mehr verfügbar | Das Zielterminal wurde geschlossen. |

Weiter: [Dateien vergleichen](compare.md)
