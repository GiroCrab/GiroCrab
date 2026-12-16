# Buchungsliste (UI-Aufbau)

Diese Seite beschreibt die Buchungsliste im Hauptfenster (`BookingStreamView`, `DayHeader`, `DayCardRow`, `BookingRow` in
`GiroCrabApp/Sources/GiroCrabUI/BookingListView.swift`). Auf macOS stehen **Standard**, **Großzügig** und **Kompakt**
unter Ansicht › Dichte zur Wahl. Standard bleibt zweizeilig und zeigt die Details im Inspektor. Großzügig zeigt die Details
unter jeder Buchung. Kompakt klappt die Details für die ausgewählte Buchung auf.

## Grundprinzip

Die Liste liest sich wie eine Tabelle: Jeder Tag beginnt mit einem grauen Band, die Zeilen darunter wechseln zwischen fast
weiß und hellgrau, und zwischen den Tagen gibt es keinen Abstand. Links stehen Signet und Buchungstext, rechts der Betrag.

## Kopfbereich (macOS)

Der feste Kopf über der Liste (Titel, Kontostand, Saldo-Diagramm, Kennzahlen; `StreamHeaderCard`) liegt auf einem
farbigen Band (`HeaderBand.swift`, `.headerBand()`). Die Filterzeile darunter ist ein eigener Bereich: eine dezente Tönung in der
Akzentfarbe (`Theme.accent`, 10 %), unabhängig von der Bandfarbe und bei ein- wie ausgeblendetem Kopfbereich gleich.
Die Karten Cashflow und Monatsbudgets liegen auf dem neutralen Seitengrund. Trennlinien setzen die Bereiche ab. Die Buchungsliste schließt direkt an die Analysen an. Sind die Analysen ausgeblendet, beginnt die Liste direkt unter der Kopfleiste. Kopfbereich und Analysen haben denselben seitlichen Innenabstand von 16 pt.
Der Scrollbalken behält oben und unten einen kleinen Abstand, damit seine Enden vollständig sichtbar sind (#932).

| Element | Verhalten |
| --- | --- |
| Farbe | Der Standard folgt dem Farbstil und verwendet auf macOS dieselbe Grundfläche wie Seitenleiste, Buchungszeilen und Inspektor. Das Paletten-Symbol rechts in der Diagramm-Zeile öffnet die Auswahl: Schieferblau, Anthrazit, Petrol, Tannengrün, Aubergine, Hellgrau oder eine eigene Farbe (Einstellung `list.headerBandColor`, leer = Standard). |
| Schrift | Dunkles Band (relative Leuchtdichte < 0,18): Inhalt in den dunklen Theme-Farben, weiße Schrift. Helles Band: normale Farben, dunkle Schrift. Neben-, Dritt- und grüner Text nehmen auf dem Band die kontrastreichen Theme-Varianten (`BandText`, Umgebung `headerBandTone`); außerhalb des Bands die normalen Farben. |
| Kontrast | Jede Bandfarbe wird in der Helligkeit (Farbton und Sättigung bleiben) gerade so weit verschoben, dass Text, Neben-, Dritt- und grüner Text mindestens 4,5:1 erreichen (`ReadableColor.bandFill`, Tests in `ReadableColorTests`). Budgetbeträge in Gelb oder Rot erscheinen auf dem Band in der Textfarbe, den Status zeigt der Balken. |
| Saldo-Diagramm | Auf dunklem Band Linie, Fläche und Balken weiß (`EnvironmentValues.onHeaderBand`), negative Balken rot. Das Wertekästchen ist dunkelgrau (`Theme.bandBarHover`). Auf hellem Band das normale blaue Diagramm. Auf beiden behält der hervorgehobene Balken (unter dem Mauszeiger, sonst der des obersten Tags der Liste) seine Farbe; dabei blendet ein Schleier in der Bandfarbe die übrigen ab (`HeaderBand.chartSurface`), die Diagrammfläche selbst bleibt unsichtbar. Der Wertverlauf der Depot- und Sachwerte-Ansicht liegt auf demselben Band und ist dort ebenso weiß (`DepotValueChart`); die Vermögensansicht hat kein Band. |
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

| Element | Anzeige auf dem Mac |
| --- | --- |
| Buchungsdatum | Im Tageskopf. In Ansichten ohne datierten Tageskopf steht das Datum in der Buchungszeile, etwa in „Kompakt“ oder „Neue Umsätze“. |
| Betrag | Rechtsbündig. Die Spalte reserviert bei Standardschrift 136 pt und wächst mit der Schriftgröße. Sehr lange Beträge erweitern die Spalte der einzelnen Zeile. Passt in Kompakt selbst das Kategoriesymbol nicht mehr, belegen Betrag, Notiz und Vormerkung nur ihre tatsächliche Breite. So bleibt mehr Platz für den Händlernamen. |
| Kategorie | In Standard und Großzügig unter dem Händler. Bei Aufteilungen steht „Aufgeteilt“ mit der Anzahl der Teile im Kategoriefeld. In Kompakt folgen Symbol und Kategoriename einzeilig auf den Händler. Lange Kategorienamen nutzen den Platz des Verwendungszwecks. Dieser wird zuerst gekürzt und entfällt, wenn weniger als 80 pt bei Standardschrift bleiben. Passt der Kategoriename auch dann nicht, bleibt das Symbol. Der Chip mit Symbol bleibt gleich hoch. Erst wenn auch dafür der Platz fehlt, entfällt er. |
| Symbole | Der Prüfstatus steht ganz links, in Kompakt vor dem Datum. Neu-Punkt und Prüfhaken teilen sich einen Platz. Notiz und Vormerkung stehen beim Betrag. Bei ausgeblendeter Kategoriespalte steht das Aufteilungssymbol beim Händler. |
| Verwendungszweck | Im Textbereich. Standard kürzt ihn bei Platzmangel. Großzügig zeigt die Details unter der Zusammenfassung. |

### Aufgeklappte Details

Auf dem Mac stehen die Detailfelder in ihrer Reihenfolge nebeneinander und nutzen die verfügbare Breite.
Passt das nächste Feld nicht mehr daneben, beginnt es in einer neuen Zeile. Ein Wert kann umbrechen,
wenn sein Feld breiter als die gesamte Zeile ist. In der aufgeklappten Kompaktzeile steht der Verwendungszweck
unter dem Händlernamen und die Kategorie im Zeilenkopf. Eine bereits im Titel oder am Anfang des Verwendungszwecks sichtbare Umsatzart entfällt im Detailbereich. Bei wenig Platz öffnet das Kategoriesymbol die Auswahl. Entfällt auch das Symbol aus Platzgründen, bleibt die Kategorie in den aufgeklappten Details bedienbar. Amazon-Gutschriften zeigen den Block
„Erstattung zu“ in der Buchungsliste, wenn die zugehörige Bestellung Artikeldaten enthält.

In Kompakt scrollen ↑ und ↓ nur so weit, bis die Auswahl sichtbar ist. Ist die aufgeklappte Buchung höher als der sichtbare Bereich, bleibt ihr Titel oben.

### Zeilenfarben

| Fall | Hintergrund |
| --- | --- |
| Gerade Zeile | `Theme.row` (fast weiß / dunkles Blau) |
| Ungerade Zeile | `Theme.rowAlternate` (hellgrau / etwas helleres Blau); gezählt wird über die ganze Liste |
| Vorgemerkt (noch nicht gebucht) | Schrägstreifen (`PendingHatch`, `Theme.pendingStripe`) über der Zeilenfarbe, in allen drei Dichten mit 35 % Deckkraft. Uhr, gestricheltes Signet und Betragsrahmen bleiben sichtbar. |
| Ausgewählt | `Theme.selection` darüber |

### Saldo

Der Saldo steht einmal pro Tag in der Tagesüberschrift. Den Zwischensaldo nach einer einzelnen Buchung nennt der Tooltip
des Betrags („Saldo nach dieser Buchung: …“). Die Dichte Kompakt hat keine Tagesüberschriften und zeigt den Zwischensaldo
deshalb auch nach dem Aufklappen neben dem Betrag. Bei schmaler Buchungsspalte liest man den Zwischensaldo im Tooltip des Betrags.
Die Kompaktzeile bekommt dafür keine zusätzliche Zeile. iOS hat keine Tooltips und zeigt den Saldo in allen Dichten unter dem Betrag.

## Problem melden (Redaktion)

| Element | Modifier |
| --- | --- |
| Name, Verwendungszweck, Gegenkonto, Bestellnummer | `.sensitive()` |
| Betrag, Saldo (Zeile und Tag) | `.sensitive(.amounts)`; Tooltip über `redaction.masking(…, .amounts)` |
| Kategorie-Etikett | `.sensitive(.labels)`; Tooltip über `redaction.masking(…, .labels)` |
| Datum, Tagesüberschrift | sichtbar |

Prüfen: `swift run GiroCrabMac --demo-seed --redact --screenshot /tmp/r.png` und `--redact=labels`.
