# Buchungsliste (UI-Aufbau)

Diese Seite beschreibt die Buchungsliste im Hauptfenster (`BookingStreamView`, `DayHeader`, `DayCardRow`, `BookingRow` in
`GiroCrabApp/Sources/GiroCrabUI/BookingListView.swift`). Der Tabellenaufbau gilt für macOS in den Dichten **Standard** und
**Großzügig** (Ansicht › Dichte). **Kompakt** bleibt einzeilig, iOS behält die Karten-Optik.

## Grundprinzip

Die Liste liest sich wie eine Tabelle: Jeder Tag beginnt mit einem grauen Band, die Zeilen darunter wechseln zwischen fast
weiß und hellgrau, und zwischen den Tagen gibt es keinen Abstand. Links steht immer dieselbe Spalte (Datum und Kategorie),
rechts der Betrag. Logos und Händler-Signets bleiben.

## Kopfbereich (macOS)

Der feste Kopf über der Liste (Titel, Kontostand, Saldo-Diagramm, Kennzahlen, Filterzeile; `StreamHeaderCard`) und die
Karten Cashflow und Monatsbudgets darunter liegen auf einem durchgehenden farbigen Band (`HeaderBand.swift`,
`.headerBand()`). Erst darunter beginnt die Buchungsliste.

| Element | Verhalten |
| --- | --- |
| Farbe | Standard Schieferblau (`Theme.headerBand`, Ausgangswerte hell `#52627A`, dunkel `#26344A`). Das Paletten-Symbol rechts in der Diagramm-Zeile öffnet die Auswahl: Schieferblau, Anthrazit, Petrol, Tannengrün, Aubergine, Hellgrau oder eine eigene Farbe (Einstellung `list.headerBandColor`, leer = Standard). |
| Schrift | Dunkles Band (relative Leuchtdichte < 0,18): Inhalt in den dunklen Theme-Farben, weiße Schrift. Helles Band: normale Farben, dunkle Schrift. Neben-, Dritt- und grüner Text nehmen auf dem Band die kontrastreichen Theme-Varianten (`BandText`, Umgebung `headerBandTone`); außerhalb des Bands die normalen Farben. |
| Kontrast | Jede Bandfarbe wird in der Helligkeit (Farbton und Sättigung bleiben) gerade so weit verschoben, dass Text, Neben-, Dritt- und grüner Text mindestens 4,5:1 erreichen (`ReadableColor.bandFill`, Tests in `ReadableColorTests`). Budgetbeträge in Gelb oder Rot erscheinen auf dem Band in der Textfarbe, den Status zeigt der Balken. |
| Saldo-Diagramm | Auf dunklem Band Linie, Fläche und Balken weiß (`EnvironmentValues.onHeaderBand`), negative Balken rot. Der Balken unter dem Mauszeiger und das Wertekästchen sind dunkelgrau (`Theme.bandBarHover`). Auf hellem Band das normale blaue Diagramm. Der Wertverlauf der Depot- und Sachwerte-Ansicht liegt auf demselben Band und ist dort ebenso weiß (`DepotValueChart`); die Vermögensansicht hat kein Band. |
| Dialoge | Sheets und Popovers aus dem Band (Monatsbudget, Betrag, Tags, Farbauswahl …) kehren zur Darstellung außerhalb des Bands zurück (`schemeOutsideHeaderBand` in `ReportDialogContent`). |
| Menüs | Ausklapp- und Kontextmenüs, die über dem Band geöffnet werden, übernehmen die Darstellung ihres Fensters (`MenuAppearanceFollowsWindow`, Bandfläche aus `HeaderBandFrames`); andere Menüs der App und die Menüleiste bleiben unberührt. |
| Demo-Hinweis | Liegt als deckende Karte in der normalen Darstellung auf dem Band (`OffBandCard`). |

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
deshalb weiter neben dem Betrag. iOS hat keine Tooltips und zeigt ihn in allen Dichten unter dem Betrag.

## Problem melden (Redaktion)

| Element | Modifier |
| --- | --- |
| Name, Verwendungszweck, Gegenkonto, Bestellnummer | `.sensitive()` |
| Betrag, Saldo (Zeile und Tag) | `.sensitive(.amounts)`; Tooltip über `redaction.masking(…, .amounts)` |
| Kategorie-Etikett | `.sensitive(.labels)`; Tooltip über `redaction.masking(…, .labels)` |
| Datum, Tagesüberschrift | sichtbar |

Prüfen: `swift run GiroCrabMac --demo-seed --redact --screenshot /tmp/r.png` und `--redact=labels`.
