# AppStream-Screenshots

- PNG im Format 16:9, mindestens 1280 × 720 Pixel (empfohlen 1600 × 900), höchstens 8 MiB je Datei und insgesamt höchstens 40 MiB pro Upload.
- Standardmäßig das dunkle Design verwenden. Keine privaten Hostnamen, IP-Adressen, Benutzernamen oder Pfade zeigen.
- Dateien als `werkterm-<motiv>-<n>.png` benennen. Für das Motiv nur Kleinbuchstaben, Ziffern und Bindestriche verwenden. Den Dateinamen vor `.png` auf 63 Zeichen begrenzen. Bei jeder Bildänderung `n` erhöhen, damit Caches das neue Bild laden. Alte Dateien bleiben auf dem Server, bis sie von Hand entfernt werden.
- Bildunterschriften stehen in der [Metainfo](../../src-tauri/linux/de.werklade.werkterm.metainfo.xml). Dort genau einen Screenshot als Standard markieren und ihn an erste Stelle setzen: Software-Center zeigen die Bilder in der Reihenfolge der Metainfo.
- In diesem Ordner nur Screenshots für die Metainfo ablegen. Andere PNG-Dateien lässt das Skript nicht zu.
- Das App-Center von Ubuntu ignoriert die `cached`-Icons aus DEP-11. Deshalb enthalten die DEP-11-Daten zusätzlich das Stock-Icon `werkterm` und `remote`-Icons (`werkterm-icon-64.png`, `werkterm-icon-128.png`). Die Remote-Icons werden mit den Screenshots hochgeladen.

## Demo-Profil

`werkterm-demo.sh` startet Werkterm unter Linux (Mint, Ubuntu) mit einem getrennten Demo-Profil unter
`/tmp/werkterm-demo`: Demo-Projekt, neutrale Sitzungen, englische Oberfläche, sonst Standardeinstellungen.
Für die Aufnahmen ein Testgerät mit Demo-Benutzer verwenden. Aufruf `bash werkterm-demo.sh [--app <AppImage>]`,
danach `bash werkterm-demo.sh --clean`.
