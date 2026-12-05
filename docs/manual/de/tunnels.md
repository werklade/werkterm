# SSH-Tunnel

[Handbuch](README.md) · English: [SSH tunnels](../en/tunnels.md)

Der Tunnel-Manager leitet Ports über eine gespeicherte SSH-Sitzung weiter. Jeder Tunnel nutzt eine eigene SSH-Verbindung im Hintergrund. Die Seite gilt für Werkterm 1.8.

## Voraussetzungen

- Eine gespeicherte SSH-Sitzung, siehe [Sitzungen](sessions.md).
- Unter Linux brauchen Ports unter 1024 meist Root-Rechte. Einen Port ab 1024 wählen, z. B. 8181.

## Tunnelarten

| Art | Wirkung |
| --- | --- |
| **Lokal -L** | Leitet einen lokalen Port durch SSH zum Ziel weiter |
| **Entfernt -R** | Leitet einen Port auf dem SSH-Server zu einem Ziel dieses Rechners weiter |
| **Dynamisch -D** | Stellt einen lokalen SOCKS5-Proxy bereit; unterstützt nur Verbindungen ohne Anmeldung |

## Tunnel anlegen

1. **Werkzeuge > SSH-Tunnel** öffnen und **Neuer Tunnel** wählen.
2. **Name** vergeben, **Typ** wählen und unter **Sitzung** die SSH-Sitzung (**SSH-Sitzung wählen**).
3. Lauschadresse und Port eintragen:
   - Lokal und dynamisch: Gruppe **Auf diesem Rechner**. `127.0.0.1` bedeutet nur dieser Rechner.
   - Entfernt: Gruppe **Auf dem SSH-Server**. Port 0 vergibt der Server automatisch.
4. Bei **Lokal** und **Entfernt** das Ziel (**Host**, **Port**) angeben. Bei **Lokal** gilt es aus Sicht des SSH-Servers (`localhost` = der SSH-Server selbst), bei **Entfernt** aus Sicht dieses Rechners. Dynamische Tunnel haben kein festes Ziel.
5. Optional **Beim Programmstart starten** und **Automatisch neu verbinden** setzen.
6. Speichern. Die Vorschau im Dialog zeigt den Weg, z. B. `127.0.0.1:8080 → über „Webserver“ → localhost:80`.

Beispiel: Lokal, Lauschadresse `127.0.0.1`, Port `8181`, Ziel `localhost:80`, Sitzung auf `server.example.com`. Danach zeigt `http://127.0.0.1:8181` auf den Webserver des Servers.

Warnung: Eine Lauschadresse, die nicht nur diesen Rechner meint (z. B. `0.0.0.0`), macht den Tunnel für andere Geräte im Netzwerk nutzbar. Werkterm verlangt dafür eine ausdrückliche Bestätigung (**Freigeben und starten**), auch für den automatischen Start.

## Tunnel starten und stoppen

Die Tabelle zeigt **Name**, **Typ**, **Lauscht auf**, **Ziel**, **Sitzung**, **Status**, **Verbindungen** und **Bytes ↑/↓**. In der Spalte **Aktionen** stehen **Starten**, **Stoppen**, **Bearbeiten** und Löschen.

- Status: **Gestoppt**, **Verbindet…**, **Aktiv**, **Verbindet erneut…**, **Fehler**.
- Zum Bearbeiten den Tunnel vorher stoppen.
- Löschen stoppt den Tunnel und fragt vorher (**Löschen bestätigen**).
- Die Fußleiste zeigt **Tunnel: n aktiv**.

Eine Sitzung, die ein Tunnel verwendet, lässt sich nicht löschen. Bei einem unbekannten Host-Schlüssel oder fehlenden Anmeldedaten fragt Werkterm beim Start des Tunnels, auch bei **Beim Programmstart starten**.

## Verifikation

- Status **Aktiv** und eine steigende Zahl bei **Verbindungen**.
- Beispiel: `http://127.0.0.1:8181` im Browser öffnen.
- Belegte Ports meldet Werkterm (**Port 8181 ist bereits belegt**). **Offene lokale Ports** zeigt, welcher Prozess den Port nutzt (siehe [Kleine Werkzeuge](small-tools.md)).

## Fehlerbehebung

| Meldung | Ursache und Abhilfe |
| --- | --- |
| Port ist bereits belegt | Anderen Port wählen. |
| Port lässt sich unter Linux meist nur mit Root-Rechten öffnen | Port ab 1024 wählen. |
| Remote-Weiterleitung abgelehnt | Port auf dem Server belegt, oder die Serverrichtlinie verbietet die Weiterleitung. |
| Tunnel nicht gestartet | Sitzungsdaten, Host-Schlüssel und Anmeldung prüfen. |

## Rollback

Tunnel **Stoppen** beendet die Weiterleitung. Beim Beenden von Werkterm und beim Wechsel des Datenordners stoppt Werkterm laufende Tunnel; Beenden listet sie vorher auf.

## Bekannte Einschränkungen

- Tunnel mit **Beim Programmstart starten** bauen beim Start von Werkterm ohne weiteren Klick eine SSH-Verbindung zum gespeicherten Ziel auf.
- Dynamische Tunnel (SOCKS5) unterstützen keine Anmeldung am Proxy.

Weiter: [Makros](macros.md)
