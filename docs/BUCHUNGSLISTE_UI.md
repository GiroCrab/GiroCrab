# Buchungsliste (UI-Aufbau)

Diese Seite beschreibt die Buchungsliste im Hauptfenster (`BookingStreamView`, `DayHeader`, `DayCardRow`, `BookingRow` in
`GiroCrabApp/Sources/GiroCrabUI/BookingListView.swift`). Der Tabellenaufbau gilt für macOS in den Dichten **Standard** und
**Großzügig** (Ansicht › Dichte). **Kompakt** bleibt einzeilig, iOS behält die Karten-Optik.

## Grundprinzip

Die Liste liest sich wie eine Tabelle: Jeder Tag beginnt mit einem grauen Band, die Zeilen darunter wechseln zwischen fast
weiß und hellgrau, und zwischen den Tagen gibt es keinen Abstand. Links steht immer dieselbe Spalte (Datum und Kategorie),
rechts der Betrag. Logos und Händler-Signets bleiben.

## Kopfbereich (macOS)

Der feste Kopf über der Liste (Titel, Kontostand, Saldo-Diagramm, Kennzahlen, Filterzeile; `StreamHeaderCard`) liegt
auf einem Schieferblau-Band (`Theme.headerBand`, hell `#4A5A70`, dunkel `#26344A`). Das Band ist in beiden
Darstellungen dunkel; sein Inhalt nutzt deshalb die dunklen Theme-Farben (`.environment(\.colorScheme, .dark)`), so
bleiben Text, grüne und rote Beträge, Achsen und Bedienelemente lesbar. Das Saldo-Diagramm zeichnet Linie, Fläche,
Balken und den Markierungspunkt dort weiß (`EnvironmentValues.onHeaderBand`); negative Balken bleiben rot. Cashflow und
Monatsbudgets darunter gehören zum scrollenden Inhalt und behalten den normalen Hintergrund. Das Diagramm in der
Vermögensansicht ist davon nicht betroffen.

## Tagesüberschrift (`DayHeader`)

| Element | Inhalt |
| --- | --- |
| Band | `Theme.dayBand`, oben und unten eine Trennlinie |
| Links | „Heute, …“ / „Gestern, …“ / Wochentag und Datum, halbfett in `Theme.secondary` |
| Rechts | „Saldo …“: Kontostand am Ende des Tages (nur mit Ansicht › Saldo anzeigen und einer Kontoauswahl, #577) |
| Markierter Tag | Der Tag, auf den der Marker im Saldo-Diagramm zeigt: Akzentfarbe statt Grau (#593) |

## Buchungszeile (`BookingRow`)

| Spalte / Zeile | Inhalt |
| --- | --- |
| Linke Spalte, oben | Buchungsdatum (`TT.MM.JJJJ`) |
| Linke Spalte, unten | Kategorie als Etikett: Versalien, weiße Schrift, gefüllt mit der Kategoriefarbe, rechts eine Spitze. Die Füllung wird so weit abgedunkelt, bis weiße Schrift einen Kontrast von 4,5:1 hat (`ReadableColor.tagFill`), in Hell und Dunkel dieselbe. Ohne Kategorie: gestrichelter Umriss in der Warnfarbe. Klick öffnet die Kategorieauswahl; der Tooltip nennt den vollen Kategoriepfad. |
| Signet | Logo oder Händler-Signet wie bisher |
| Zeile 1 | Name fett, dahinter Beleg-, Wiederkehr- und Erstattungsmarker, Kontokennung (in gemischten Listen), Tags und Zahlungsart oder Gegenkonto |
| Zeile 2 | Verwendungszweck in normaler Schrift; bei Bestellungen die Artikel in Zeile 1 |
| Rechts | Geprüft-Haken, Notiz, Betrag |

Die Spaltenbreite (136 pt) wird mit der Schriftgröße (`textScale`) multipliziert. Die ausgewählte Zeile klappt die Details
unter Zeile 2 auf, eingerückt bis hinter das Signet.

### Zeilenfarben

| Fall | Hintergrund |
| --- | --- |
| Gerade Zeile | `Theme.row` (fast weiß / dunkles Blau) |
| Ungerade Zeile | `Theme.rowAlternate` (hellgrau / etwas helleres Blau); gezählt wird über die ganze Liste |
| Vorgemerkt (noch nicht gebucht) | Breite Schrägstreifen (`PendingHatch`, `Theme.pendingStripe`) über der Zeilenfarbe, dazu Uhr-Symbol, gestricheltes Signet und gestrichelter Betragsrahmen |
| Ausgewählt | `Theme.selection` darüber |

### Saldo

Der Saldo steht einmal pro Tag in der Tagesüberschrift. Den Zwischensaldo nach einer einzelnen Buchung nennt der Tooltip
des Betrags („Saldo nach dieser Buchung: …“). Die Dichte Kompakt hat keine Tagesüberschriften und zeigt den Zwischensaldo
deshalb weiter neben dem Betrag.

## Problem melden (Redaktion)

| Element | Modifier |
| --- | --- |
| Name, Verwendungszweck, Gegenkonto, Bestellnummer | `.sensitive()` |
| Betrag, Saldo (Zeile und Tag) | `.sensitive(.amounts)`; Tooltip über `redaction.masking(…, .amounts)` |
| Kategorie-Etikett | `.sensitive(.labels)`; Tooltip über `redaction.masking(…, .labels)` |
| Datum, Tagesüberschrift | sichtbar |

Prüfen: `swift run GiroCrabMac --demo-seed --redact --screenshot /tmp/r.png` und `--redact=labels`.
