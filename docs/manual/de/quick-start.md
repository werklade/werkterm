# Schnellstart

[Handbuch](README.md) · English: [Quick start](../en/quick-start.md)

Diese Seite führt in einer Viertelstunde vom ersten Terminal bis zur bearbeiteten Datei auf einem Server. Sie gilt für Werkterm 1.8 unter Linux und Windows 10/11 (x64).

## Voraussetzungen

- Werkterm ist installiert. Installation, Systemvoraussetzungen und Paketquellen: [README.de.md, Abschnitt Installation](../../../README.de.md#installation).
- Für die SSH-Schritte: ein Server mit SSH-Zugang, hier `server.example.com` und Benutzer `deploy`. SFTP sollte auf dem Server aktiv sein.

## Beim ersten Start

Werkterm fragt nach dem Datenordner: Standardordner oder ein eigener Ordner, etwa ein synchronisierter. Details: [README.de.md, Abschnitt Datenordner](../../../README.de.md#datenordner).

Beim nächsten Start öffnet Werkterm das Hauptfenster wieder an derselben Stelle und in derselben Größe, gegebenenfalls maximiert.

![Startseite von Werkterm](../../appstream/werkterm-home-1.png)

## Lokales Terminal öffnen

1. Auf dem Start-Tab **Lokales Terminal starten** wählen, oder **Strg+Umschalt+T** drücken.
2. Unter Windows öffnet das Menü neben **+** in der Tab-Leiste weitere Shells (PowerShell, Eingabeaufforderung, WSL-Distributionen).

## Schnell verbinden

1. **Terminal > Schnellverbindung…** wählen oder die Adresse im Suchfeld des Start-Tabs eingeben (**Schnellverbindung: {Ziel}**).
2. Eingeben: `deploy@server.example.com` oder mit Port `deploy@server.example.com:2222`.
3. Beim ersten Kontakt zeigt Werkterm den Fingerabdruck des Servers. Mit **Vertrauen und verbinden** bestätigen, wenn der Fingerabdruck stimmt.
4. Anmeldedaten eingeben, falls abgefragt.

Werkterm fragt danach **Verbindung speichern?** (**Speichern…** oder **Nicht jetzt**).

## Sitzung speichern

1. **Sitzungen > Neue Sitzung…** wählen.
2. **Art** SSH lassen, **Name**, **Host** (`server.example.com`) und **Benutzer** (`deploy`) eintragen.
3. Unter **Anmeldung** die Methode wählen; Passwörter landen im Schlüsselbund des Systems, nicht in einer Datei.
4. Speichern. Ein Doppelklick auf die Sitzung in der Seitenleiste verbindet.

Mehr dazu: [Sitzungen](sessions.md).

## SSH-Browser nutzen

1. In der Seitenleiste das Weltkugel-Symbol **SSH-Browser** wählen.
2. Der Browser zeigt das Verzeichnis der aktiven SSH-Sitzung und folgt dem Terminal, wenn dieses in einen anderen Ordner wechselt.
3. Per Ziehen Dateien hochladen, per Rechtsklick **Herunterladen** oder **Rechte…** wählen.

![Terminal neben dem SFTP-Browser](../../screenshots/terminal-sftp.png)

Mehr dazu: [SSH-Browser](ssh-browser.md).

## Datei öffnen, bearbeiten, speichern

1. Im SSH-Browser auf eine Textdatei doppelklicken, oder Rechtsklick und **Im Editor öffnen**.
2. Datei ändern.
3. **Strg+S** speichert. Bei Server-Dateien fragt Werkterm vor dem Hochladen **Datei auf dem Server überschreiben?**; Dateirechte bleiben erhalten.

Mehr dazu: [Editor](editor.md).

## Werkzeuge im Überblick

Die Werkzeuge stehen im Menü **Werkzeuge** und in der Seitenleiste unter **Werkzeuge**; Makros haben ein eigenes Menü **Makros**. **Root-Terminal** und **Laufende Prozesse** gibt es nur unter Linux.

| Werkzeug | Zweck | Seite |
| --- | --- | --- |
| **Zertifikate** | Zertifikatsordner überwachen, Anträge erstellen, Dateien ansehen, Server prüfen | [Zertifikate](certificates.md) |
| **SSH-Tunnel** | Ports über SSH weiterleiten | [SSH-Tunnel](tunnels.md) |
| **Makros** | Eingaben aufnehmen und abspielen | [Makros](macros.md) |
| **Dateien vergleichen…** | Dateien und Ordner vergleichen | [Dateien vergleichen](compare.md) |
| **SSH-Schlüssel erzeugen** | ed25519- oder RSA-Schlüsselpaar erzeugen | [Kleine Werkzeuge](small-tools.md) |
| **Offene lokale Ports** | Lauschende Ports und Prozesse anzeigen | [Kleine Werkzeuge](small-tools.md) |
| **ASCII-Tabelle** | Zeichen nachschlagen | [Kleine Werkzeuge](small-tools.md) |
| **Root-Terminal**, **Laufende Prozesse**, **Hardware anzeigen** | Systemwerkzeuge | [Kleine Werkzeuge](small-tools.md) |
| **MultiExec** | Eingabe an mehrere Terminals gleichzeitig senden | [Terminal](terminal.md) |

## Wichtigste Tastenkürzel

| Kürzel | Wirkung |
| --- | --- |
| Strg+Umschalt+T | Neues lokales Terminal |
| Strg+Umschalt+W | Tab schließen |
| Strg+Umschalt+M | MultiExec ein/aus |
| Strg+, | Einstellungen (außer im Terminal) |
| Strg+S | Im Editor speichern |
| F11 | Vollbild |

Alle Kürzel: [Tastenkürzel](shortcuts.md).

Weiter: [Sitzungen](sessions.md)
