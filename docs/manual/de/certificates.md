# Zertifikate

[Handbuch](README.md) · English: [Certificates](../en/certificates.md)

Das Zertifikatswerkzeug überwacht einen Ordner mit Zertifikaten, erzeugt Schlüssel und Zertifikatsanträge (CSR), zeigt Zertifikatsdateien an, prüft TLS-Server und verwaltet Zertifikate in Nginx Proxy Manager (NPM). Es öffnet sich über **Werkzeuge > Zertifikate** und hat die Bereiche **Übersicht**, **Antrag**, **Ansehen** und **Server prüfen**. Die Seite gilt für Werkterm 1.8.

Ob das Werkzeug als Tab oder in einem eigenen Fenster öffnet, steuert **Einstellungen > Allgemein > Werkzeuge öffnen als**.

## Hauptordner festlegen

Beim ersten Öffnen verlangt die Übersicht einen Hauptordner. Später ändert man ihn über **Ändern…** in der Übersicht oder unter **Einstellungen > Allgemein > Hauptordner für Zertifikate**.

1. In der Übersicht **Ordner wählen…** klicken.
2. Einen Ordner wählen, in dem Anträge und Zertifikate liegen sollen.

Werkterm legt für jeden Antrag einen Ordner `<domain>-<Datum>` mit CSR und Schlüssel an. Ausgestellte Zertifikate (`.crt`, `.cer`, `.pem`) gehören in den passenden Domain-Ordner. Für vorhandene Zertifikate ohne Antrag einen eigenen Ordner anlegen. Die Schaltfläche **Hinweis** wiederholt diese Erklärung.

## Übersicht

Die Übersicht listet die Domain-Ordner mit Gültigkeit, Zustand und der Prüfung, ob Zertifikat und Schlüssel zusammenpassen.

Zustände: **Antrag offen**, **Gültig**, **Läuft bald ab**, **Abgelaufen**, **Passt nicht zum Schlüssel**, **Noch nicht gültig**, **Nur Zertifikat**, **Leer**.

| Bedienelement | Wirkung |
| --- | --- |
| **Suchen** | Filtert nach Text |
| **Sortieren nach** | **Handlungsbedarf**, **Ablaufdatum**, **Ausstellungsdatum**, **Antragsdatum**, **Domain**; **Absteigend** kehrt um |
| **Gruppieren nach** | **Keine**, **Projekt**, **Ablaufmonat**, **Zustand** |
| **Nur mit Handlungsbedarf** | Blendet unauffällige Einträge aus |
| **Ablaufliste kopieren** | Kopiert die Liste der Ablaufdaten |
| **Ordner öffnen** | Öffnet den Hauptordner im Dateimanager |

### Projekte nutzen

Projekte bündeln Domain-Ordner. **Neues Projekt…** legt eines an (Projektname ohne `/ \ : * ? " < > |`, ohne Punkt am Ende). **In Projekt verschieben…** ordnet einen Antragsordner ein.

### Zertifikat exportieren

1. Bei einem Eintrag **Exportieren…** wählen.
2. **Format** wählen: PEM nur Zertifikat, PEM mit Kette (`fullchain.pem`), DER, PKCS#7 (PEM oder DER) oder PKCS#12 (`.pfx` mit Schlüssel und Kette).
3. Für PKCS#12 ein **Exportpasswort** vergeben. Die Datei enthält den privaten Schlüssel; das Passwort schützt ihn. PKCS#12 braucht genau eine passende Schlüsseldatei im Ordner. Ist der Schlüssel verschlüsselt, fragt Werkterm die **Passphrase des Schlüssels**.
4. Zieldatei wählen.

### Archivieren und löschen

Warnung: **Endgültig löschen** entfernt Ordner dauerhaft. Schlüsseldateien werden nicht sicher überschrieben. Vorher **Vorher exportieren…** nutzen.

1. **Archivieren** verschiebt einen Ordner oder ein Projekt ins Archiv. Der Dialog zeigt Zahl der Anträge, Schlüssel und Zertifikate sowie die Verwendung in NPM.
2. **Archiv anzeigen** listet das Archiv; dort **Wiederherstellen** oder **Endgültig löschen**. Das Löschen verlangt die Bestätigung **Schlüssel und Zertifikat werden nicht mehr gebraucht**.

Archivieren betrifft nur die lokale Kopie. NPM läuft unverändert weiter.

## Antrag erstellen

Der Bereich **Antrag** erzeugt Schlüssel und CSR in einem Schritt im Hauptordner.

1. **Zertifikatstyp** wählen: **Einzeldomain** (optional **www-Variante einschließen**), **Mehrere Domains (SAN)** oder **Wildcard** (deckt `*.example.com` und `example.com`).
2. **Domain** eintragen, z. B. `example.com`. Umlaut-Domains als `xn--…`. Bei SAN weitere Namen über **Hinzufügen** ergänzen.
3. Optional die Felder unter **Organisation** ausfüllen. Bei DV-Zertifikaten ignoriert die CA diese Angaben.
4. **Schlüsseltyp** wählen. Eine **Passphrase (optional)** verschlüsselt den Schlüssel mit AES-256. Ohne Passphrase können nginx und Apache ihn direkt lesen.
5. **Antrag erstellen** klicken. Das Ergebnis zeigt Ordner und Namen; **CSR kopieren** legt den Antrag in die Zwischenablage, **Zur Übersicht** wechselt zurück.

Profile speichern Organisationsangaben: **Profil speichern**, **Profil löschen**, **Als Standard festlegen**, **Verknüpftes Projekt**. Stimmen die eingetragenen Organisationsangaben mit einem Profil überein, wählt Werkterm dieses Profil im Feld **Profil** aus und meldet es unter dem Formular. Das geschieht nur, solange die Profilauswahl leer ist oder von Werkterm selbst gesetzt wurde. Ein Standardprofil oder eine eigene Wahl ersetzt Werkterm nicht.

### Profile aus Zertifikaten und Anträgen

Die Karten der Übersicht und der Bereich **Ansehen** zeigen im Feld **Profil**, welches Profil zu einem Zertifikat oder Antrag gehört. In **Ansehen** erscheint nur die automatische Zuordnung; gespeicherte Zuordnungen und **Ändern** gibt es nur auf den Karten der Übersicht. Die Zuordnung ist automatisch, wenn Organisation, Ort, Bundesland und Land des Zertifikats mit einem Profil übereinstimmen. Groß- und Kleinschreibung und zusätzliche Leerzeichen spielen keine Rolle. Zertifikate ohne diese Angaben passen zu keinem Profil. Die automatische Zuordnung trägt die Markierung **automatisch**; passen mehrere Profile, nennt Werkterm die Zahl der weiteren.

1. Bei **Kein passendes Profil** **Als Profil speichern** wählen (Übersicht und **Ansehen**), einen Profilnamen eingeben und **Speichern** klicken. Das Profil übernimmt Organisation, Ort, Bundesland und Land des Zertifikats oder Antrags.
2. Um einem Antragsordner ein anderes Profil oder keines zuzuordnen, auf der Karte in der Übersicht **Ändern** wählen, in der Liste **Automatisch (…)**, ein Profil oder **Kein Profil** wählen und **Übernehmen** klicken.

Die Zuordnung bleibt auf diesem Gerät gespeichert. Sie folgt dem Profil bei einer Umbenennung und dem Antragsordner bei einem Wechsel in ein anderes Projekt.

## Zertifikat ansehen

Der Bereich **Ansehen** zeigt Zertifikate, Ketten, CSRs und PKCS#12-Dateien.

1. **Datei öffnen…** wählen. Alternativ im [SSH-Browser](ssh-browser.md) **Als Zertifikat öffnen** wählen.
2. Bei PKCS#12 oder verschlüsselten Dateien das **Passwort der Datei** eingeben.
3. Die Karten zeigen Inhaber, Aussteller, Gültigkeit, alternative Namen (SAN), Schlüsselverwendung, Fingerabdrücke und mehr.

Private Schlüssel zeigt Werkterm nie an. Ist eine Kette nicht geordnet, weist Werkterm darauf hin.

## Server prüfen

Der Bereich **Server prüfen** liest die Zertifikatskette eines TLS-Servers.

1. **Host** eintragen, z. B. `server.example.com`, und **Port** (z. B. 443).
2. Optional **Servername (SNI, optional)** setzen.
3. **Kette abrufen** klicken.

Angezeigt werden Adresse, TLS-Version, Cipher-Suite, Namensprüfung und die Kette. Die Funktion zeigt nur an und führt keine Vertrauensprüfung durch. Werkterm verbindet sich ausschließlich mit dem eingetragenen Ziel.

## Nginx Proxy Manager verwalten

Werkterm kann Zertifikate in Nginx-Proxy-Manager-Instanzen ansehen und ändern. Der Zugriff erfolgt nur auf Klick oder beim Öffnen der Übersicht, nicht im Hintergrund.

### Verbindung einrichten

1. In der Übersicht **NPM-Verbindungen…** wählen, dann **Verbindung hinzufügen**.
2. **Verbindungsart** wählen:
   - **Über SSH-Sitzung (empfohlen)**: Zugriff durch einen SSH-Tunnel einer gespeicherten Sitzung. Als Ziel gilt die Sicht des SSH-Servers; `localhost` ist der SSH-Server selbst.
   - **HTTPS**: Werkterm merkt sich den SHA-256-Fingerabdruck des Serverzertifikats (**Fingerabdruck vertrauen**). Ändert er sich, fragt Werkterm vor dem Ersetzen.
   - **HTTP (unverschlüsselt)**: nur nach **Unverschlüsselte Verbindung zulassen**; Passwort und Token gehen unverschlüsselt durchs Netz.
3. **E-Mail** und **Passwort** des NPM-Benutzers eintragen. Das Passwort liegt im Schlüsselbund, das Anmeldetoken nur im Arbeitsspeicher. Bei Zwei-Faktor-Anmeldung fragt Werkterm den **Einmalcode**.

### Zertifikate bearbeiten

Welche Aktionen möglich sind, bestimmt die NPM-Benutzerrolle (**Nur lesen** oder **Lesen und schreiben**).

| Aktion | Wirkung |
| --- | --- |
| **Let’s Encrypt anlegen…** | NPM fordert ein Zertifikat per HTTP-Verfahren an; Port 80 muss für alle Domains erreichbar sein, kein DNS-Verfahren. Die Bedingungen von Let’s Encrypt sind zu akzeptieren. |
| **Erneuern…** | Nur Let’s-Encrypt-Zertifikate |
| **Zuweisen…** | Ordnet einem Proxy-Host ein Zertifikat zu; SSL erzwingen, HTTP/2 und HSTS bleiben unverändert |
| **Löschen…** | Löscht das Zertifikat dauerhaft aus NPM; NPM lehnt das ab, solange es zugewiesen ist |
| **Nach NPM hochladen…** | Lädt ein lokales Zertifikat hoch, als neues oder ersetzend (nur eigene Zertifikate). Der private Schlüssel geht dabei an NPM. |

Einige Aktionen dauern Minuten.

## Server-Zertifikate (ab 1.8.0)

Die Übersicht zeigt zusätzlich die Zertifikate von Apache-Servern, die Werkterm über eine gespeicherte SSH-Sitzung abfragt. Unterstützt ist nur Apache. Werkterm fragt die eingetragenen Server beim Öffnen der Übersicht und beim Zurückwechseln in den Bereich **Übersicht** ab, nach dem Bearbeiten eines Servers und über **Aktualisieren**; im Hintergrund fragt es nicht.

### Server hinzufügen

1. In der Übersicht **Server verwalten** wählen, dann **Server hinzufügen**.
2. **Name** vergeben und unter **Sitzung** die gespeicherte SSH-Sitzung wählen.
3. Optional **Schlüssel und geschützte Konfiguration mit sudo lesen** aktivieren. Das **sudo-Passwort** liegt im Schlüsselbund und geht erst an sudo, wenn sudo danach fragt. Bei `NOPASSWD` ist keines nötig.
4. Optional unter **Ablage der Zertifikate** die Ablage des Servers wählen: **Keine**, **Ein Ordner, Einträge Domain-JJJJ.MM-JJJJ.MM** oder **Ordner je Domain und Zeitraum, getrennt für Zertifikate, Schlüssel und CSRs**. Alternativ **Ablage erkennen** klicken (siehe unten).
   - Bei einem Ordner den **Schema-Ordner (optional)** angeben, z. B. `/etc/apache2/cer` (absoluter Pfad). Er enthält Zertifikatsordner wie `fqdn-2025.07-2026.06`.
   - Bei Ordnern je Domain und Zeitraum den **Zertifikatsordner (erforderlich)** angeben, optional **Schlüsselordner (optional)** und **CSR-Ordner (optional)**. Zeiträume heißen `MM.JJJJ-MM.JJJJ` oder `JJJJ.MM-JJJJ.MM`.
5. **Tage bis zur Ablaufwarnung** setzen (1 bis 365).
6. **Speichern**.

### Ablage erkennen

**Ablage erkennen** liest einmalig die Apache-Konfiguration des Servers und schlägt die Ablage vor. Die Schaltfläche ist erst aktiv, wenn eine **Sitzung** gewählt ist. Werkterm liest dabei weder Zertifikate noch Schlüssel.

1. Im Dialog des Servers **Ablage erkennen** klicken.
2. Den Vorschlag prüfen: **Erkannt: …** nennt die Ablage (**Ordner je Domain und Zeitraum** oder **Ein Ordner für alle Domains**) und wie viele TLS-vhosts ihr folgen. Darunter stehen Zertifikats-, Schlüssel- und CSR-Ordner. **Schlüsselordner nicht erkannt** heißt: Aus den Pfaden der vhosts ließ sich kein bekanntes Schema ableiten; ob der Ordner existiert, prüft Werkterm nicht. **CSR-Ordner nicht gefunden** heißt: Von den aus dem Zertifikatsordner abgeleiteten Kandidaten gibt es keiner auf dem Server. Beides ist kein Beweis, dass ein Ordner fehlt; die Felder lassen sich von Hand ausfüllen.
3. **Übernehmen** trägt den Vorschlag in die Felder ein, **Verwerfen** schließt ihn.
4. **Speichern** sichert die Serverkonfiguration und schließt den Editor. Bis dahin ändert sich nichts.

Findet Werkterm keine Ablage, meldet es **Keine Ablage erkennbar: keine TLS-vhosts** oder **Keine Ablage erkennbar: Pfade folgen keinem bekannten Schema**.

### Ergebnis lesen

Die Übersicht zeigt je Server einen Abschnitt **Server: <Name>** und je virtuellem Host mit TLS eine Karte: **Konfigurationsdatei**, **Zertifikatskette**, **Schlüssel** (passt oder nicht, fehlt, verschlüsselt, nicht lesbar), **Namensabdeckung**, **Allgemeiner Name (CN)** und Gültigkeit. Hosts ohne TLS blendet Werkterm aus. Hosts mit Makros oder Variablen wertet Werkterm nicht aus; Hosts in `<IfModule>` sind markiert.

- **Sortieren**: **Dringlichkeit**, **Ablaufdatum**, **Name**.
- **Aktualisieren** fragt den Server erneut ab.
- Ist ein Schema-Ordner gesetzt, zeigt Werkterm jeden Eintrag als **Verwendet** oder **Von keinem virtuellen Host verwendet**.
- Fehlt das sudo-Passwort oder lehnt sudo es ab, erscheint **sudo-Passwort festlegen**.

### Erneuerung vorbereiten

Werkterm erzeugt für ein Server-Zertifikat Schlüssel und CSR für den nächsten Zeitraum. Voraussetzung ist ein festgelegter Hauptordner. Das ausgestellte Zertifikat bleibt in dieser Version lokal; Hochladen und Aktivieren auf dem Server gehören nicht dazu.

1. Auf der Karte des Zertifikats **Erneuerung vorbereiten** wählen. Im Menü **Weitere Aktionen** liegt die Aktion, bei Ablaufwarnung oder abgelaufenem Zertifikat steht sie direkt auf der Karte.
2. Namen, **Zeitraum** und **Schlüsseltyp** prüfen. Werkterm schlägt den nächsten Zeitraum nach dem Schema des Servers vor, übernimmt die Namen des bisherigen Zertifikats und wählt einen Schlüssel gleichen Typs: EC behält die Kurve, RSA wird mindestens 3072 Bit, bei Ed25519 oder unbekanntem Typ entsteht RSA 3072 mit Warnhinweis. Zeitraum und Schlüsseltyp lassen sich ändern.
3. Hinweise zu den Namen lesen. Den Namen mit `www.` vor der Hauptdomain (CN) nimmt Werkterm nicht in die Anforderung auf; er erscheint als Option für die Bestellung, viele CAs ergänzen ihn selbst.
4. **Erneuerung vorbereiten** klicken.
5. Den CSR bei der CA einreichen. Das ausgestellte Zertifikat (PEM, CRT, CER, CA-Bundle, P7B oder ZIP der CA) mit **Zertifikat importieren** übernehmen, entweder auf der Karte oder bei der vorbereiteten Erneuerung in der Übersicht.

Wo Schlüssel und CSR entstehen, hängt vom Server ab:

- **Mit Schema-Ordner:** Werkterm erzeugt Schlüssel und CSR mit `openssl` auf dem Server, in einem neuen Zeitraum-Ordner neben dem bisherigen (Eigentümer root, Schlüssel 0600, CSR 0644). Werkterm liest den privaten Schlüssel nie, sondern prüft nur den zurückgegebenen CSR (Signatur, Namen). sudo funktioniert wie bei der Abfrage. Scheitert ein Schritt, entfernt Werkterm, was es angelegt hat.
- **Ohne Schema-Ordner** oder bei einem Zertifikat außerhalb des Schemas (z. B. Ordner `-current` als Symlink): Schlüssel und CSR entstehen lokal in einem Antragsordner im Hauptordner. Optional schützt eine Passphrase den Schlüssel.

Vorbereitete Erneuerungen erscheinen in der Übersicht als lokaler Eintrag; die Abfrage des Servers zeigt die vorbereiteten Zeiträume je Zertifikat (**Erneuerung vorbereitet**).

#### Erneuerung verwerfen

Warnung: Werkterm löscht auf dem Server nichts. Die Befehle führt man selbst aus und prüft vorher, dass keine Konfiguration die Dateien verwendet.

1. Bei der vorbereiteten Erneuerung **Verwerfen** wählen.
2. Die Befehle für den Server nach **Aktualisieren** prüfen und mit **Befehle kopieren** übernehmen. Die Befehle `rm` und `rmdir` betreffen den vorbereiteten Schlüssel, den CSR und ihre Ordner.
3. **Ins Archiv verschieben** archiviert den lokalen Ordner. Er lässt sich im Archiv wiederherstellen.

Befehle erscheinen nur nach einer vollständigen, aktuellen Serverprüfung. Für Dateien, die ein virtueller Host verwendet, zeigt Werkterm keine. Konnte Werkterm die Konfiguration nicht vollständig lesen (`Include`, `Define`, Makro in einem vhost, TLS-vhost ohne eigene `SSLCertificateFile`/`SSLCertificateKeyFile`, nicht lesbarer vhost), zeigt es nur die Pfade ohne Befehle. Symlinks und Variablen, die auf die vorbereiteten Dateien zeigen, erkennt Werkterm nicht; vor dem Ausführen prüfen. Fehlt der lokale Ordner, zeigt **Verwerfen** weiterhin die Serverbefehle.

## Verifikation

- Antrag: Im Hauptordner liegt ein neuer Ordner `<domain>-<Datum>` mit CSR und Schlüssel; die Übersicht zeigt **Antrag offen**.
- Zertifikat im Ordner: Die Übersicht zeigt **Gültig** mit Ablaufdatum.
- Erneuerung: Die Karte zeigt **Erneuerung vorbereitet** mit dem Zeitraum; auf dem Server liegen Schlüssel und CSR im neuen Zeitraum-Ordner.

## Fehlerbehebung

| Meldung | Ursache und Abhilfe |
| --- | --- |
| **Passt nicht zum Schlüssel** | Zertifikat gehört nicht zum Schlüssel im Ordner. Passende Dateien zusammenlegen. |
| Schlüssel ist verschlüsselt | Passphrase eingeben. Alte Schlüsselverschlüsselung wird nicht unterstützt; mit `openssl pkcs8 -topk8 -v2 aes-256-cbc` umwandeln. |
| RSA-Schlüssel unter 2048 Bit werden nicht unterstützt | Neuen Schlüssel erzeugen. |
| Das Serverzertifikat hat sich geändert | NPM über HTTPS: neuen Fingerabdruck prüfen, dann **Neuen Fingerabdruck vertrauen**. |
| NPM-Anmeldung fehlgeschlagen | Zugangsdaten prüfen; nach Änderung von Weg, Host oder Port das Passwort neu eingeben. |
| Unklar, ob NPM den Eintrag angelegt hat | Liste neu laden und prüfen. |
| **sudo hat das Passwort abgelehnt** | Bei **Server verwalten** das sudo-Passwort neu festlegen. |

Weiter: [SSH-Tunnel](tunnels.md)
