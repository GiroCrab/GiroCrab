---
name: GiroCrab
description: Native Banking-App, lokal verschlüsselt – ruhige, dichte Oberfläche für Konten, Buchungen und Vermögen
colors:
  canvas: "#F8FAFC"
  canvas-dark: "#0F172A"
  card: "#FFFFFF"
  card-dark: "#1E293B"
  sidebar: "#EEF2F7"
  sidebar-dark: "#121B2D"
  border: "#E2E8F0"
  border-dark: "#334155"
  text: "#0F172A"
  text-dark: "#F1F5F9"
  secondary: "#4B5A70"
  secondary-dark: "#A3B1C4"
  tertiary: "#5A697E"
  tertiary-dark: "#8A99AE"
  inflow: "#047655"
  inflow-dark: "#34D399"
  negative: "#B91C1C"
  negative-dark: "#F87171"
  warning: "#A84D08"
  warning-dark: "#F59E0B"
  invest: "#1D7457"
  invest-dark: "#5EC79F"
  loan: "#5A697E"
  loan-dark: "#94A3B8"
  icon-plate: "#2A364B"
typography:
  large-title:
    fontFamily: "SF Pro Rounded, system-ui"
    fontSize: "26pt"
    fontWeight: 600
  title3:
    fontFamily: "SF Pro, system-ui"
    fontSize: "15pt"
    fontWeight: 600
  headline:
    fontFamily: "SF Pro, system-ui"
    fontSize: "13pt"
    fontWeight: 700
  body:
    fontFamily: "SF Pro, system-ui"
    fontSize: "13pt"
    fontWeight: 400
  callout:
    fontFamily: "SF Pro, system-ui"
    fontSize: "12pt"
    fontWeight: 400
  subheadline:
    fontFamily: "SF Pro, system-ui"
    fontSize: "11pt"
    fontWeight: 400
  caption:
    fontFamily: "SF Pro, system-ui"
    fontSize: "10pt"
    fontWeight: 400
rounded:
  inset: "6pt"
  control: "8pt"
  card: "12pt"
spacing:
  section-inset: "16pt"
  section-padding: "8pt"
  section-spacing: "4pt"
  card-gap: "4pt"
  card-spacing: "8pt"
  card-padding-compact: "12pt"
  card-padding: "16pt"
  block: "14pt"
components:
  flat-section:
    backgroundColor: "system"
    padding: "{spacing.section-padding} {spacing.section-inset}"
  card:
    backgroundColor: "{colors.card}"
    rounded: "{rounded.card}"
    padding: "{spacing.card-padding}"
---

# Design System: GiroCrab

Beschreibt den **heutigen Stand** der Apple-Oberfläche (`GiroCrabApp/`); Werte im Kopf sind macOS-Punktgrößen
bei Schriftgröße „Standard“. Quelle der Wahrheit bleibt der Code: Farben in
`GiroCrabUI/Formatting.swift` (`enum Theme`), Schrift in `GiroCrabUI/TextSize.swift`, Abstände in
`GiroCrabUI/ViewLayout.swift`. Linux spiegelt die Farben in `GiroCrabLinux/qml/Theme.qml`.
Wer hier etwas ändert, ändert zuerst den Code. Produktkontext: [`PRODUCT.md`](PRODUCT.md);
Audit-Ablauf: [`docs/ui-audit.md`](docs/ui-audit.md). Verbindliche technische Regeln (Schrift, Schwärzung,
Dialoge) stehen in [`CLAUDE.md`](CLAUDE.md); diese Datei verweist darauf und wiederholt sie nicht.

## Overview

Charakter **Operate**: ein ruhiges, dichtes Arbeitswerkzeug mit nativen Plattformmustern, ein blauer Akzent,
Farbe nur dort, wo sie etwas bedeutet. Der Mac ist die Hauptplattform: drei Spalten
(Seitenleiste, Buchungsliste, Inspektor), viel Information auf wenig Fläche, Bedienung auch per Tastatur.
Die Hauptspalten (Übersicht, Kennzahlen, Buchungsliste) sind flach wie klassische Mac-Apps:
Systemflächen, Trennlinien und klare Typografie statt Kacheln (#1666). Zeilen mit wechselnder Farbe (auf dem Mac
auch Buchungen, Abos, Geplant, Lastschriften und Belege) trennt nur `Theme.rowAlternate`, keine Linie. In den
Buchungs- und Zahlungslisten reichen Zeilen, Auswahl und Linien bis an die Kanten der Spalte, ohne Rundung; Text und Beträge stehen
bei 16 pt (`listInset`, `listRowPadding`, `streamRowInset`). Ausnahme: In der Dichte „Kompakt“ beginnen die
Linien zwischen Buchungen, die „Kontrast erhöhen“ einblendet, ebenfalls bei 16 pt. Der Inspektor nutzt Gruppen wie die Systemeinstellungen (siehe „Inspector Groups“). Andere Ansichten (Vermögen, Depots,
Konto-Ansichten, Einrichtung) nutzen noch Karten auf `canvas` (Schiefer-Grautöne, „Daylight“ / „Nightfall“).
Auf dem iPhone dieselben Inhalte im Navigationsstapel, der Inspektor als Sheet.

Beträge sind das zentrale Element. Sie sind gleich breit gesetzt, stehen rechts und werden nie gekürzt;
wenn der Platz knapp wird, kürzt sich der Name daneben.

## Colors

Jede Farbe hat vier Varianten: hell, dunkel und je eine für „Kontrast erhöhen“ (`ThemeShade`).
Alle Textfarben erreichen mindestens 4,5:1 auf `canvas` und `card`; `ThemeContrastTests` prüft das
für jede Variante. Ein neues Text-Token gehört in `Theme.textSpecs`, sonst prüft es niemand.
**Offen:** Die Systemflächen der Hauptspalten (`systemBackground`, `systemSurface`) prüft der Test nicht.

### Primary

Akzent: das App-Blau aus dem Asset-Katalog (`AccentColor`). Wählt jemand in den Systemeinstellungen einen
anderen Akzent, gilt dieser. `Theme.selection` zeigt diesen Akzent mit geringer Deckkraft.
Auf dem Mac verwenden dauerhaft ausgewählte Zeilen wie in Buchungsliste, Hauptseitenleiste,
„Geplant“ und Mandatsliste die gemeinsame `ListSelectionPalette` mit `ListSelectionFill`.
Die Zeile liest die Palette aus `@Environment(\.listSelectionPalette)`. Damit folgt sie dem
aktuellen Farbstil, dem Hell- oder Dunkelmodus und „Kontrast erhöhen“ unabhängig von der Zeilendichte.
Bei „Akzent“ übernimmt die Auswahl das Kopfband, bei „Dezent“ wird dessen Farbe in Richtung
der Schriftfarbe abgestuft. Ein schmaler Streifen links kennzeichnet die Auswahl zusätzlich.
Die Schrift richtet sich nach der tatsächlichen Auswahlfläche. Das gilt auch für Summen,
Symbole und hinterlegte Beschriftungen. Für einen neuen Farbstil werden Kontraste zentral an
der Palette geprüft. Verwende für Statusfarben auf der Auswahl `readable(hex:)` und erhalte
die Bedeutung zusätzlich durch Text oder Symbol.

### Neutral

Hauptspalten: Systemfarben `Theme.systemBackground` (Spaltenhintergrund), `Theme.systemSurface`
(Eingabe- und Diagrammflächen), `Theme.systemSeparator` (Trennlinien); sie folgen Hell/Dunkel und den
Bedienungshilfen des Systems. Übrige Ansichten: `canvas` (Hintergrund), `card` (Karten), `sidebar`,
`border` (1-pt-Haarlinie).
Farbstil (Einstellungen › Allgemein, `AppSurfaceStyle`): Zeilen, Tagesband, Seitenleiste und
Inspektor gibt es als „Neutral“ (Graphit/Papier) und „Akzent“ (Schieferblau, Standard; die Werte oben),
Hex-Werte in `Theme.surfaces`, übernommen aus der Golden-Gate-Workbench (#1866): im Hellmodus für beide
Stile dieselben ruhigen hellen Flächen, im Dunkelmodus Graphit bzw. Schieferblau. Alle Text-Tokens erreichen 4,5:1 auf beiden Stilen (`ThemeContrastTests`).
Auf macOS teilen Seitenleiste und Inspektor die Grundfläche der Buchungszeilen.
Die Seitenleiste einschließlich Fußleiste ist deckend; die Symbolleiste verwendet dieselbe Fläche.
Mac-Symbolleiste: 38 pt hoch; über der Seitenleiste nur ihr Schalter, Vor/Zurück und der Rest beginnen an der Hauptspalte (`MacToolbarGeometry`).
Farbe und Kopfband-Stärke sind eine Auswahl (Einstellungen › Darstellung › Farbstil, `AppColorLook`): Schiefer oder Graphit, jeweils mit Akzent oder Dezent, Standard Schiefer · Akzent, mit Live-Vorschau
([Optionen](docs/KOPFBAND_UI.md#darstellungsoptionen), [Werte und Kontrast](docs/BUCHUNGSLISTE_UI.md#kopfbereich-macos)).
Beide Seitenleistendichten nutzen eine flache Liste ohne eingerückte, gerundete Listenfläche;
dadurch entsteht kein andersfarbiger Rahmen um den Kontenbaum.
Die zusätzliche native Glas-Randkontur der Seitenleiste wird auch im aktiven Fenster unterdrückt;
der eigentliche Fensterrahmen und die Bedienung der Seitenleiste bleiben erhalten.
Kopfbereich, Cashflow, Monatsbudgets und Inspektor nutzen 16 pt seitlichen Innenabstand (#932).
Text in drei Stufen: `text` → `secondary` (Beschriftungen) → `tertiary` (Metadaten, Symbole).
Die Stufen müssen unterscheidbar bleiben.

### Named Rules

- **Richtung statt Wertung:** Zuflüsse `inflow` (grün); Abflüsse in `text`-Farbe, nicht rot.
  Rot (`negative`) steht für negative Salden und Belastungen auf Bestellkonten, nicht für jede Ausgabe.
- **Kredite neutral:** Darlehen erscheinen in `loan` (grau), nicht als Warnung.
- **Bedeutung nie nur über Farbe:** Vorzeichen, Symbol oder Text tragen dieselbe Information.

## Typography

Systemschrift (SF Pro), gesetzt über `.appFont`, damit sie der Schriftgröße folgt
(macOS ×1 / ×1,15 / ×1,3, iOS Dynamic Type). Regeln und Ausnahmen: `CLAUDE.md` › Text size.

### Hierarchy

Auf dem Mac vier Stufen der nativen Skala und zwei Stärken (regulär, halbfett); `TextSize.swift` bildet
alle Textstile darauf ab, `medium` wird regulär, `bold` halbfett. iOS behält die System-Stile.

| Stufe (Mac) | Stile | Verwendung |
|---|---|---|
| 22 pt halbfett | `largeTitle`, `title` | Große Beträge und Salden |
| 15 pt halbfett | `title2`, `title3` | Händler-/Kontoname im Kopf |
| 13 pt | `headline` (halbfett), `body`, `callout` | Zeilen, Seitenleiste, Inspektor, Erklärtexte |
| 11 pt | `subheadline`, `footnote`, `caption`, `caption2` | Datum, Metadaten, Summen, kleine Aktionen |

Festbreitenschrift nur, wo man Zeichen vergleicht (IBAN, TAN, Schlüssel, Muster, Rohdaten); keine runde Variante.

### Named Rules

- **Ziffern gleich breit:** Beträge, Salden, Kurse, Stückzahlen, Prozentwerte und Daten in Spalten mit
  `monospacedDigit: true`, damit sie ruhige Fluchtlinien bilden.
- **Format aus einer Hand:** Beträge nur über `Money.format` / `Money.signed` (Locale des Nutzers,
  echtes Minuszeichen U+2212, Währung nach Locale). Nie selbst zusammensetzen.
- **Vergleichbare Beträge, gleiche Stufe:** Summen und die Beträge, die sie zusammenfassen, stehen in derselben Größe.
- **Nie abschneiden:** Beträge bekommen `.fixedSize()`; der Name daneben kürzt sich. Kein `minimumScaleFactor`.

## Layout

- macOS: `NavigationSplitView` mit Seitenleiste, Buchungsliste (nach Tagen gruppiert) und Inspektor.
  Der Inspektor ist eine Folge abgerundeter Gruppen auf leicht abgedunkelter Grundfläche; Reihenfolge und Sichtbarkeit sind einstellbar.
- iOS: Navigationsstapel. Auf dem iPhone öffnet sich der Inspektor als Sheet (`.medium`, `.large`), bei Bedienungshilfen-Schriftgrößen in voller Höhe (`.large`).
- Abstände der Hauptspalten: `ViewLayout.sectionInset` (12 pt) seitlich, `sectionPadding` (8 pt) oben und
  unten, `sectionSpacing` (4 pt) zwischen Elementen; `cardGap` (4 pt) zwischen den Blöcken der Buchungsliste.
  Konto-Ansichten: `assetBlockSpacing` (14 pt), Karten dort 16 pt Innenabstand.
- **Feste Maße, die Text enthalten, wachsen mit** der Schriftgröße (`textScale`, `CLAUDE.md` › Text size).
- **Lange deutsche Texte:** Ansichten bleiben bei schmalen Fenstern und auf dem iPhone lesbar; lieber eine
  zweite Zeile als ein abgeschnittenes Wort.
- **Trefferflächen:** auf iOS mindestens 44 pt hoch (Listenzeilen, Tabellenzeilen, Diagramme zum Antippen).

## Elevation & Depth

Flach, ohne Schatten. In den Hauptspalten gliedern volle Trennlinien (`Divider()`) und Typografie die
Abschnitte (Zeilen mit wechselnder Farbe nur ihr Farbwechsel, mit „Kontrast erhöhen“ auch Linien); in den übrigen Ansichten trennen Flächenfarbe (`canvas` → `card`) und eine 1-pt-Haarlinie
(`border`). Sheets und Popover nutzen die Systemdarstellung.

Bewegung ist knapp und funktional (meist 0,15–0,25 s). Animationen laufen über
`Motion.animation(_:)` bzw. `Motion.slide(_:)` (`Formatting.swift`): Mit „Bewegung reduzieren“ erscheinen
Änderungen sofort oder blenden nur über.

## Shapes

- Abschnitte der Hauptspalten: ohne Rahmen und ohne Radius.
- Karten (übrige Ansichten): 12 pt, `.continuous` (`CardBackground`, `.card()`).
- Kleinere Flächen und Rahmen (Kacheln, Vorschlagsboxen, Felder): meist 5–8 pt.
- **Offen:** Im Code kommen heute rund zehn verschiedene Radien vor (4–16 pt). Ein festes Set ist noch
  nicht entschieden; neue Ansichten verwenden 12 / 8 / 6 pt.

## Components

### Wiederkehrende UI-Muster

Für vergleichbare Aufgaben sind bewährte Muster der Standard. Vertraute Begriffe, Symbole und Positionen
helfen, dieselbe Funktion wiederzufinden. Entscheidend ist, welchen Zweck das Muster erfüllt. Wo Platz,
Bedienung oder Plattformkonventionen eine andere Darstellung nahelegen, begründe die Abweichung kurz.

In der [Buchungsliste](docs/BUCHUNGSLISTE_UI.md) auf dem Mac teilen sich Neu-Punkt und Prüfhaken einen
festen Platz. So verschieben sich die übrigen Spalten beim Statuswechsel nicht. In
[Belege & Postbox](docs/BELEGE_UND_POSTBOX_UI.md) sitzt der Punkt für ungelesene Dokumente direkt am
Dokumentsymbol. Beim Lesen verschwindet der Punkt, ohne den Titel seitlich zu verschieben. Ein Prüfhaken
würde hier eine inhaltliche Prüfung nahelegen.

Wird eine Verbesserung am Muster akzeptiert, prüfe, welche anderen Ansichten davon profitieren und wie
sich das Muster dort sinnvoll anpassen lässt.

Bei einer dauerhaften Zeilenauswahl wie in Buchungsliste und Seitenleiste bleiben die Spalten an
ihrem Platz. Prüfe Kontraste auch auf den Flächen innerhalb der Zeile. Auswahl, Tastaturfokus und
fachliche Merkmale wie „Geprüft“ bleiben unterscheidbar.

### Eingabefelder

Wähle nach dem **Inhalt**, nicht nach Pixeln. Die Größe folgt aus der Rolle und wächst mit der Schriftgröße.

| Inhalt | Größe | macOS / iOS | Linux |
|---|---|---|---|
| Kurzer Code (TAN, Anzahl) | 8 Zeichen | `TextField` + `.frame(width: 90 * textScale)` | `AppTextField { role: "code" }` |
| BIC | 11 Zeichen | `TextField` + `.frame(maxWidth: 160 * textScale)` | `AppTextField { role: "bic" }` |
| Betrag | 12 Zeichen, rechtsbündig, Ziffern gleich breit | `TextField` + `.frame(width: 120 * textScale)` | `AppTextField { role: "amount" }` |
| IBAN | 28 Zeichen (deutsche IBAN mit Leerzeichen; längere ausländische scrollen) | `TextField` + `.frame(width: 260 * textScale)` | `AppTextField { role: "id" }` |
| Name, freier Text in einer Zeile | volle Zeilenbreite | `TextField` | `AppTextField {}` |
| Verwendungszweck, Empfänger (geht einzeilig an die Bank) | 2–4 Zeilen | `LinesEditor(lines:…, typed:…)` | `LinesField`, Wert über `edited` |
| Notiz (Zeilenumbrüche bleiben erhalten) | 4 Zeilen | `LinesEditor(lines: 4)` ohne `typed` | `LinesField { lines: 4 }`, Wert über `text`, nie über `edited` |
| Suche | volle Breite der Liste | `PillSearchField` | `AppTextField {}`; sucht es nichts Persönliches (Banken), mit `personal: false` |
| Auswahl aus einer Liste | – | `Picker` | `AppComboBox` |

- **Ein Feld ist zu klein?** Prüfe zuerst, ob es die richtige Rolle hat. Mehr Text heißt andere Rolle, nie eine
  eigene Höhe in Punkten. Passt die Rolle und das Feld ist trotzdem zu klein, ändere die Zahl in dieser Tabelle und
  an allen Feldern der Rolle im selben PR. Eine einzelne Ausnahme braucht einen Satz in der PR-Beschreibung.
- Dieselbe Angabe hat auf jeder Plattform dieselbe Rolle.
- Kein `TextEditor`, `TextArea` oder `TextField` mit eigener Höhe, eigenem Rahmen oder eigenem Radius.

### Säulendiagramme

Säulen je Zeitraum zeichnet `PeriodColumns.swift`, nebeneinander oder gestapelt, mit einem Satz Vorgaben (`ColumnChart.swift`),
abgeleitet von den [Ausschüttungen](docs/AUSSCHUETTUNGEN_UI.md):

- **Farbe:** einfarbig, kein Verlauf. Eine Farbe je Bedeutung.
- **Form:** 66 % der Breite eines Zeitraums, unten gerade, am freien Ende 3 pt gerundet. In einer gestapelten Säule ist nur
  das oberste Stück gerundet.
- **Skala:** rechts, mit Währung und gestrichelten Hilfslinien (`DistributionChart.axis`). Reicht die Höhe
  dafür nicht (große Schrift, Beträge an niedrigen Säulen), nennt sie nur 0 und einen runden Betrag. Senkrechte Linien nur am
  Jahreswechsel, wenn die Zeiträume kürzer als ein Jahr sind.
- **Beträge** über den Säulen, wenn alle Platz haben, sonst keiner.
- **Zeitraum** darunter, der laufende mit „laufend“. Reicht die Breite nicht, steht nur jeder zweite, dritte … Name. Beginnen
  dabei mindestens zwei Jahre, stehen stattdessen die Jahre rechts einer gestrichelten Linie am Jahresanfang. Reicht die Höhe
  nicht, entfallen „laufend“ und die Beträge.
- **Höhe:** `.columnChartHeight()`, ohne die Legende, mit `least:` nie niedriger (Cashflow, der mit der Liste scrollt). Auf iPhone und iPad wächst sie mit der Schriftgröße.
- **Legende** darüber, ab zwei Farben. Bei den Sparplänen nennt die Karte am Zeiger die Pläne, die Farben erklärt die Karte
  „Anteil an der Sparrate“ darunter.
- **Hervorheben:** Die übrigen Zeiträume verblassen auf 40 %, eine Karte am Zeiger nennt die Beträge (`.columnCard`), auf iPhone
  und iPad nach einem Tipp. Ein Zeitraum ohne Säule hat keine Karte. Öffnet ein Klick oder Tipp etwas (`tap`), verblasst auch die
  andere Säule des Zeitraums, auf iPhone und iPad kommt nach einem Tipp keine Karte, und VoiceOver bietet jede Säule als Aktion an.
- **VoiceOver** liest jeden Zeitraum mit den Namen und Beträgen seiner Stücke.

Swift Charts liefert nur Skala und Namen, die Säulen malt ein `Canvas` in einem Zug. Der Mauszeiger ändert nur Hervorhebung und
Karte (`ColumnPointer`), nie das Diagramm. Bisher nutzen es „Konsum vs. Investition“, die Sparpläne eines Depots und der
Cashflow. Beim Cashflow hebt der Zeiger nur die nächste Säule hervor, ein Klick oder Tipp öffnet ihre Buchungen.
Kategorie-Summen, Kontostand und Ausschüttungen zeichnen ihre Säulen noch selbst.

### Kreisdiagramme

Jeden Kreis der App zeichnet `PieRing.swift`: ein Ring ohne Verlauf mit schmalen Lücken, im Uhrzeigersinn ab zwölf Uhr. Unter dem Zeiger
verblassen die übrigen Stücke auf 35 %, eine Karte nennt Name, Betrag und Anteil. Ein Klick auf ein Stück tut dasselbe wie einer auf
seine Zeile in der Legende. Gibt es dort nichts zu öffnen, zeigt auf iPhone und iPad ein Tipp die Karte. Die Legende gehört zur
jeweiligen Ansicht. Das Loch ist größer, wenn die Summe darin steht (Zusammensetzung).
Der Kreis im Kopf ist im Datenschutzmodus verdeckt, denn die Größe eines Stücks verrät seinen Anteil.

### Flat Sections

`.flatSection()` (`Formatting.swift`): kein Hintergrund, kein Rahmen, `sectionInset` / `sectionPadding` als
Innenabstand. Abschnitte stehen untereinander und werden durch `Divider()` getrennt. Standard für Übersicht,
Buchungsliste und Planung.

### Inspector Groups

`.inspectorGroup()` (`InspectorGroups.swift`): eine Gruppe mit 10 pt Radius, Systemfläche, Haarlinie und
12 pt Innenabstand, 12 pt Abstand zur Spaltenkante (iOS 8 pt plus 4 pt Scroll-Inset), 6 pt Luft darüber und darunter. Auf
macOS ist die Grundfläche des Inspektors um 3,5 % abgedunkelt, auf iOS ist sie `systemGroupedBackground` mit
`secondarySystemGroupedBackground` als Gruppenfläche. Im Layout-Editor bleibt es `.flatSection()`. Label/Wert-Zeilen:
`InspectorValueRow` mit `InspectorRowDivider`; lange Werte (Verwendungszweck) stehen unter dem Label.
Die Kategorie ist eine solche Zeile mit Symbol; darunter Suchfeld und Trefferzeilen (Symbol, Name, Zweig, Haken), das
Kachelraster erst hinter „Alle Kategorien“.

### Cards / Containers

Nur noch in Ansichten außerhalb der Hauptspalten. `.card()` (`Formatting.swift`): `card`-Fläche, Radius 12 pt, Haarlinie, 16 pt Innenabstand
(`padding:` und `vertical:` überschreibbar). Karten werden nicht in Karten geschachtelt.

### Navigation

Seitenleiste: Zeilen mindestens `34 * scale` hoch; Salden rechts in `subheadline` mit
`monospacedDigit`, Name kürzt sich. Gruppen- und Bereichssummen in derselben Spalte.
Mac, Dichte „Kompakt“: Kontozeilen ohne Symbol; mit eingeschalteten Bank-Logos trägt (außer unter „Nach Bank“) jede Zeile ein Logo oder,
wo es keines gibt, das Symbol des Kontos (`SidebarDensity.showsAccountIcons`). Name in normaler
Stärke, positive Salden in `secondary`; negative und Kreditsalden behalten ihre Farbe. „Großzügig“ zeigt die Symbole.
Konten stehen in jeder Gruppierung („Gruppen“, „Banken“, „Kontoart“) eine Stufe (`DisclosureChevron.indentStep`,
12 pt) rechts vom Symbol ihres Ordners, wie Untergruppen unter ihrer Gruppe; die Ordnerzeilen selbst bleiben links.
Ausnahme Mac „Kompakt“ ohne Bank-Logos oder unter „Nach Bank“: Ohne Symbol beginnen die Konten auf der Symbolachse ihres Ordners.

Mac: Die Fußzeile trägt rechts „Seitenleiste anpassen“ (`switch.2`) und „+“ in gleicher Größe und Farbe,
iPhone und iPad nur „Seitenleiste anpassen“ (Tippfläche 44 × 44 pt). Das Zahnrad
steht für App- und Kontoeinstellungen, die Regler (`slider.horizontal.3`) für das Bearbeiten von Kategorien und Gruppen.

### Sensible Inhalte

Nicht sichtbar, aber Teil jeder Komponente: Persönliches, Beträge und Bezeichnungen sind für „Problem melden“
markiert, auch in Titeln, Sheets und Popovern. Wie: `CLAUDE.md` › Sensitive UI.

## Do's and Don'ts

### Do:

- Bestehende Tokens (`Theme.*`, `ViewLayout.*`, `.flatSection()`, `.card()`) verwenden, bevor neue Werte entstehen.
- Jede geänderte Ansicht hell und dunkel, bei Schriftgröße „Sehr groß“, schmal und geschwärzt (`--redact`)
  ansehen, immer mit Demo-Daten.
- Fehlertexte so schreiben, dass sie den nächsten Schritt nennen; Codes nur in Klammern dahinter.
- Persönliches und Beträge für „Problem melden“ markieren, auch in Titeln, Sheets und Popovern
  (`CLAUDE.md` › Sensitive UI); prüfen mit `--redact`.
- Beträge nur über `Money.format` / `Money.signed`, mit `monospacedDigit` und `.fixedSize()`.

### Don't:

- Keine Verläufe, Glow-Effekte oder Farbe als Schmuck; einzige Ausnahme ist die dezente Fläche unter Verlaufslinien (`Theme.chartAreaFill`).
- Keine Karten in den Hauptspalten; keine Karte in einer Karte.
- Keine Animation ohne `Motion`.
- Keine Beträge verschiedener Währungen in einer Summe.
