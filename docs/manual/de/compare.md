# Dateien vergleichen

[Handbuch](README.md) · English: [Compare files](../en/compare.md)

Der Vergleich zeigt Unterschiede zwischen zwei Dateien oder zwei Ordnern, lokal oder auf Servern. Er ändert nichts an den Dateien. Die Seite gilt für Werkterm 1.8.

![Dateivergleich](../../appstream/werkterm-compare-1.png)

## Voraussetzungen

- Für Remote-Quellen: aktive SSH-Sitzung. Der Ordnervergleich auf Servern braucht SFTP (**Ordnervergleich benötigt SFTP**).
- Beide Seiten müssen vom selben Typ sein: zwei Dateien oder zwei Ordner.

## Vergleich starten

Über den Dialog:

1. **Werkzeuge > Dateien vergleichen…** wählen.
2. Für **1. Datei oder Ordner** und **2. Datei oder Ordner** jeweils **Datei…** oder **Ordner…** wählen. Quellen können lokal oder remote sein.
3. **Vergleichen** klicken.

Über den SSH-Browser:

1. Rechtsklick auf die erste Datei, **Zum Vergleich merken**.
2. Rechtsklick auf die zweite Datei, **Mit <Name> vergleichen**.

## Dateien vergleichen

Die Ansicht **Dateivergleich** zeigt beide Seiten nebeneinander, schreibgeschützt. Die Überschrift nennt die Zahl der Unterschiede oder **Dateien sind identisch**.

| Schaltfläche | Wirkung |
| --- | --- |
| **Vorherige Änderung**, **Nächste Änderung** | Zum Unterschied springen |
| **Leerzeichen ignorieren** | Ignoriert Leerraum; nicht verfügbar bei Dateien über 1 MB |
| **Unveränderte einklappen** | Blendet gleiche Bereiche aus |
| **Seiten tauschen** | Links und rechts vertauschen |
| **Neu laden** | Beide Seiten neu einlesen |
| **Im Editor öffnen** | Öffnet die Datei im [Editor](editor.md) |

Grenzen: Dateien bis 5 MB, nur UTF-8, keine Binärdateien. Unterscheiden sich Kodierung oder Zeilenenden, weist Werkterm darauf hin; der Vergleich verwendet dann LF-Text.

## Ordner vergleichen

Die Ansicht **Ordnervergleich** listet die Einträge beider Ordner mit **Name**, **Ordner (relativ)**, **Ergebnis**, **Datum** und **Größe** je Seite.

Ergebnisse: **gleich**, **unterschiedlich**, **nur links**, **nur rechts**, **Typ unterschiedlich**.

| Option | Wirkung |
| --- | --- |
| **Unterordner einbeziehen** | Vergleicht rekursiv |
| **Inhalt vergleichen** | Prüft den Inhalt, nicht nur Größe und Zeit |
| **Nur Unterschiede** | Blendet gleiche Einträge aus |
| **Name suchen…** | Filtert die Liste |

Ein Eintrag, der auf beiden Seiten eine Datei ist, öffnet sich im Dateivergleich (Doppelklick).

Grenzen: Symbolische Links werden nicht verfolgt. Der Vergleich geht höchstens 64 Ebenen tief; ab 50.000 Einträgen zeigt Werkterm **gekürzt** und markiert fehlende Einträge als unbestätigt. Übersteigt der zu vergleichende Inhalt insgesamt 2 GB, vergleicht Werkterm nur Größe und Zeit (**2-GB-Grenze überschritten**).

## Verifikation

Zwei identische Dateien zeigen **Dateien sind identisch**. Ein geänderter Inhalt erscheint farbig markiert; der Zähler nennt die Zahl der Unterschiede.

## Fehlerbehebung

| Meldung | Ursache und Abhilfe |
| --- | --- |
| Zwei Dateien oder zwei Ordner auswählen | Gemischte Typen sind nicht möglich. |
| Die Datei überschreitet die Grenze von 5 MB | Größere Dateien lassen sich nicht vergleichen. |
| Die Sitzung wurde beendet. Datei erneut auswählen. | SSH-Sitzung neu verbinden. |
| Nur reguläre Dateien und Ordner können verglichen werden | Symbolische Links werden nicht verfolgt. |

Weiter: [Kleine Werkzeuge](small-tools.md)
