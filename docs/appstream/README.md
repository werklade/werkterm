# AppStream-Screenshots

- PNG im Format 16:9, mindestens 1280 × 720 Pixel (empfohlen 1600 × 900), höchstens 8 MiB je Datei und insgesamt höchstens 40 MiB pro Upload.
- Standardmäßig das dunkle Design verwenden. Keine privaten Hostnamen, IP-Adressen, Benutzernamen oder Pfade zeigen.
- Dateien als `werkterm-<motiv>-<n>.png` benennen. Für das Motiv nur Kleinbuchstaben, Ziffern und Bindestriche verwenden. Den Dateinamen vor `.png` auf 63 Zeichen begrenzen. Bei jeder Bildänderung `n` erhöhen, damit Caches das neue Bild laden. Alte Dateien bleiben auf dem Server, bis sie von Hand entfernt werden.
- Bildunterschriften stehen in der [Metainfo](../../src-tauri/linux/de.werklade.werkterm.metainfo.xml). Dort genau einen Screenshot als Standard markieren.
