# Updates

[Handbuch](README.md) · English: [Updates](../en/updates.md)

Werkterm sucht nach neuen Versionen, installiert sie je nach Installationsart selbst oder zeigt den passenden Weg. Die Seite gilt für Werkterm 1.8 unter Linux und Windows 10/11 (x64). Ausführliche Beschreibung der Kanäle und APT-Befehle: [README.de.md, Abschnitt Updates](../../../README.de.md#updates).

## Datenschutz

Die Prüfung kontaktiert ausschließlich `pkg.werklade.de` und überträgt keine Daten. Sie läuft auf Klick und einmal beim Start, solange **Beim Start nach Updates suchen** an ist. Ab 1.8.0 ist die Einstellung standardmäßig an; eine bereits gespeicherte Einstellung „aus“ bleibt aus.

## Nach Updates suchen

1. **Hilfe > Nach Updates suchen…** wählen. Ist eine neue Version bekannt, steht dort **Nach Updates suchen… (Version <x> verfügbar)**; die Fußleiste zeigt **Version <x> verfügbar**.
2. Der Dialog nennt die installierte Version mit Installationsart (**AppImage**, **DEB-Paket**, **RPM-Paket**, **Windows-Installer (NSIS)**, **Windows-Installer (MSI)**), die verfügbare Version, das Datum und die Änderungen.
3. Weiter je nach Installationsart:

| Installationsart | Ablauf |
| --- | --- |
| AppImage, NSIS, MSI | **Herunterladen und installieren**. Werkterm prüft die Signatur gegen einen eingebauten Schlüssel, installiert und startet neu. |
| DEB-Paket | Der Dialog zeigt APT-Befehle zum Kopieren, normalerweise `sudo apt update && sudo apt upgrade`. Werkterm führt sie nie selbst aus. Das setzt voraus, dass das Werklade-Repository eingebunden ist. |
| RPM-Paket, sonstige Installation | Der Dialog nennt die Download-Adresse; die Aktualisierung erfolgt von Hand. |

Warnung vor dem Schritt: Beim Installieren beendet Werkterm offene Verbindungen und stoppt Tunnel und Protokolle. Laufende Übertragungen werden abgebrochen; der Dialog warnt davor. Gestoppte Tunnel und Protokolle starten nach dem Neustart nicht automatisch. Unter Windows kann nach dem Beenden eine Administratorabfrage erscheinen; bei Ablehnung bleibt die bisherige Version installiert und Werkterm muss von Hand gestartet werden.

## Update-Kanal wählen

Unter **Einstellungen > Updates > Update-Kanal**:

- **Stable**: Standard.
- **Test**: liefert Testversionen vor dem Release. Sie können unfertig sein.

Die Einstellung gilt je Gerät. Die Umgebungsvariable `WERKTERM_UPDATE_CHANNEL` (`test` oder `stable`) hat Vorrang; die Einstellung gilt dann nicht.

Bash:

```bash
WERKTERM_UPDATE_CHANNEL=test ./Werkterm_<version>_amd64.AppImage
```

PowerShell:

```powershell
$env:WERKTERM_UPDATE_CHANNEL='test'; & "$env:LOCALAPPDATA\Werkterm\werkterm.exe"
```

### Zurück auf Stable wechseln

Warnung: Der Wechsel kann auf eine ältere Version führen. Einstellungen, die es nur in der neueren Version gibt, können verloren gehen.

1. **Update-Kanal** auf **Stable** stellen.
2. **Nach Updates suchen…** wählen. Werkterm bietet die stabile Version an, auch wenn sie älter ist als die installierte Testversion.
3. Den Hinweis lesen und **Auf Stable zurückwechseln** bestätigen.

Bei DEB-Installationen zeigt der Dialog stattdessen die APT-Befehle, um `test` aus der Paketquelle zu entfernen und die stabile Version mit `sudo apt install werkterm=<Version>` zu installieren. `apt policy werkterm` zeigt die verfügbare stabile Version.

## Verifikation

- Nach dem Neustart zeigt der Fenstertitel `Werkterm v<Version> [Kanal: <Kanal>]`.
- **Hilfe > Nach Updates suchen…** meldet **Werkterm ist aktuell (Version <x>)**.

## Rollback

Die bisherige Version bleibt als Sicherung erhalten, wenn ein Update fehlschlägt (**Update fehlgeschlagen, die bisherige Version liegt als Sicherung neben der App**). Ältere Pakete liegen auf der [GitHub-Releases-Seite](https://github.com/werklade/werkterm/releases).

## Fehlerbehebung

| Meldung | Ursache und Abhilfe |
| --- | --- |
| Update-Server nicht erreichbar | Netzwerk prüfen und erneut versuchen. |
| Signatur des Updates ist ungültig | Update nicht installieren; erneut suchen. |
| Der Ordner des AppImage ist nicht beschreibbar | AppImage in einen beschreibbaren Ordner legen. |
| Diese Installation wird über die Paketverwaltung aktualisiert | DEB-Installation: APT verwenden. |
| Das Update wurde nicht installiert. Werkterm muss neu gestartet werden. | Werkterm neu starten und erneut suchen. |
| Testkanal nicht erreichbar, nur Stable geprüft | Der Testkanal antwortet nicht; später erneut prüfen. |

## Bekannte Einschränkungen

- Nach einem Update zeigt die Windows-Taskleiste unter Umständen noch das alte Symbol; Abhilfe: [README.de.md, Windows-Installation](../../../README.de.md#appimage-windows-installer-und-deb-datei).

Weiter: [Tastenkürzel](shortcuts.md)
