# Buchungsliste (UI-Aufbau)

Diese Seite beschreibt die Buchungsliste im Hauptfenster (`BookingStreamView`, `DayHeader`, `DayCardRow`, `BookingRow` in
`GiroCrabApp/Sources/GiroCrabUI/BookingListView.swift`). Auf macOS stehen **Standard**, **Großzügig** und **Kompakt**
unter Darstellung › Ansicht anpassen … › Buchungsliste zur Wahl. Standard bleibt zweizeilig und zeigt die Details im Inspektor. Großzügig zeigt die Details
unter jeder Buchung. Kompakt klappt die Details für die ausgewählte Buchung auf.
Ist auf dem Mac Ansicht anpassen › Buchungsliste › „Detailansicht bei Buchungsauswahl“ an (Standard: aus) und in Standard der
Inspektor ausgeblendet, zeigt die ausgewählte Buchung die Zeile wie in Großzügig.
Ein weiterer Klick auf die Zeile klappt sie wieder zu (nicht auf den markierbaren Text).
Das Zuklappen wartet das Doppelklick-Intervall ab; ein Doppelklick (außer auf markierbaren Text und Bedienelemente)
öffnet die Notiz im Inspektor.

## Grundprinzip

Die Liste liest sich wie eine Tabelle: Jeder Tag beginnt mit einem grauen Band, die Zeilen darunter wechseln zwischen fast
weiß und hellgrau, und zwischen den Tagen gibt es keinen Abstand. Auf dem Mac trennt nur der Wechsel der Zeilenfarbe die
Buchungen eines Tages, ohne Linie (`DayCardRow.showsLine`). Linien bleiben mit „Kontrast erhöhen“
sowie auf iPhone und iPad, wo sie üblich sind. Die unsichtbare Linie behält ihren Platz, die Zeilenhöhe hängt also nicht davon ab. Links stehen Signet und Buchungstext, rechts der Betrag.

## Kopfbereich (macOS)

Über der Liste steht das Kopfband (`KOPFBAND_UI.md`) mit Name, Hauptzahl und höchstens einer Zusatzzeile. Darunter folgen das Diagramm
und die Filterzeile (`StreamHeaderCard`). Die Filterzeile trägt eine dezente Tönung in der Akzentfarbe (`Theme.accent`, 10 %)
und bleibt beim Ausblenden des Diagramms sichtbar. Die Kennzahlenreihe gehört zum Inhalt und scrollt mit der Liste.
Die Karten Cashflow und Monatsbudgets liegen auf dem neutralen Seitengrund. Trennlinien setzen die Bereiche ab. Die Buchungsliste
schließt ohne Leerband direkt an die Analysen an. Sind die Analysen ausgeblendet, beginnt die Liste direkt unter der Kopfleiste.
Kopfbereich und Analysen haben denselben seitlichen Innenabstand von 16 pt.
Der Scrollbalken behält oben und unten einen kleinen Abstand, damit seine Enden vollständig sichtbar sind (#932).

Im Zeitraum-Knopf der Filterzeile stehen **‹ ›** vor dem Namen und blättern um einen Zeitraum (`PeriodSetting.stepped`): Monat, Quartal
und Jahr nach dem Kalender, „30 Tage“, „90 Tage“, „12 Monate“, „3 Jahre“ und eigene Zeiträume um ihre Länge. Ein eigener Zeitraum aus
ganzen Kalendermonaten blättert nach Monaten. Ausnahme: Ist er genau so lang wie „30 Tage“ und Co. und endet er ein Vielfaches seiner
Länge vor heute (1. bis 30. November am 30. Dezember), blättert er nach Tagen. Ein so erreichter Zeitraum wird mit seinen Daten
gespeichert; zu „30 Tage“ führt › nur am selben Tag zurück. „Gesamter Zeitraum“ und „Seit letztem
Gehalt“ haben keinen Nachbarn; dort sind beide ausgegraut. Beide stehen links, damit sie nicht wandern, wenn der Name kürzer oder länger wird. Beim laufenden
Zeitraum ist › ausgegraut. Zurück geht es beliebig weit. Einen Zeitraum aus dem Menü merkt sich die
App relativ zu heute („letzter Monat“), einen älteren mit seinem Datum. Auf iPhone und iPad bleibt die Filterzeile nach einem
Wechsel des Zeitraums stehen, damit man weiterblättern kann.

| Element | Verhalten |
| --- | --- |
| Farbe | Einstellungen › Darstellung › „Farbstil“ (Schiefer oder Graphit): **Schiefer** färbt das Kopfband bläulich, **Graphit** grau. Buchungszeilen, Tagesband, Seitenleiste, Inspektor und Tabellen folgen weiter dem Farbstil (Neutral oder Akzent). |
| Stärke | **Akzent** (Standard) hebt das Kopfband mit weißer Schrift und weißem Diagramm ab. Die Ausgangstöne Hell/Dunkel sind für Schiefer `#365686` / `#34639F` und für Graphit `#494641` / `#626262`. Mit „Kontrast erhöhen“ verwendet Akzent in Dunkel `#395387` bzw. `#505050`. **Dezent** verwendet für Schiefer `#E4EEFC` in Hell und `#172746` in Dunkel. Bei Graphit gelten `#F3EFEA` und `#252321`. |
| Schrift | Neben-, Dritt- und grüner Text verwenden auf dem Band die kontrastreichen Theme-Varianten (`BandText`, Umgebung `headerBandTone`). Im dunklen Erscheinungsbild verwendet Akzent hellere Schrift- und Statusfarben, damit das Band selbst heller sein kann. Auf einem hellen Band erscheint dunkle Schrift. |
| Kontrast | Jede Bandfarbe wird in der Helligkeit (Farbton und Sättigung bleiben) gerade so weit verschoben, dass Text, Neben-, Dritt- und grüner Text mindestens 4,5:1 erreichen. Mit „Kontrast erhöhen“ verwendet die Berechnung 5,5:1 für die Band-Textfarben (`ReadableColor.bandFill`, Tests in `ReadableColorTests`). Budgetbeträge in Gelb oder Rot erscheinen auf dem Band in der Textfarbe, den Status zeigt der Balken. |
| Saldo-Diagramm | macOS: liegt unter dem Band auf dem neutralen Grund, mit der gewohnten blauen Linie bzw. den Balken; der hervorgehobene Balken (unter dem Mauszeiger, sonst der des obersten Tags der Liste) behält seine Farbe, die übrigen werden abgeblendet. |
| Dialoge | Sheets und Popovers aus dem Band (Monatsbudget, Betrag, Tags …) kehren zur Darstellung außerhalb des Bands zurück (`schemeOutsideHeaderBand` in `ReportDialogContent`). |
| Menüs (macOS) | Ausklapp- und Kontextmenüs, die über dem Band geöffnet werden, übernehmen die Darstellung ihres Fensters (`MenuAppearanceFollowsWindow`, Bandfläche aus `HeaderBandFrames`); andere Menüs der App und die Menüleiste bleiben unberührt. |
| Demo-Hinweis | macOS: Karte direkt unter dem Band. |

Voreinstellung ist Schiefer · Akzent; Auswahl und Migration alter Installationen: `docs/KOPFBAND_UI.md`.

### Mehrere Kategorien wählen

Auf dem Mac nimmt ein ⌘-Klick in der Seitenleiste eine Kategorie dazu oder heraus, ⇧-Klick wählt einen Bereich (`SidebarItem.combining`).
Die Liste zeigt die Buchungen aus allen gewählten Kategorien; Haupt- und Unterkategorie zusammen zählen einmal. Andere Einträge
(Konten, Gruppen, „Ohne Kategorie“ …) ersetzen die Auswahl, eingeklappte Kategorien bleiben gewählt. Wird eine gewählte Kategorie
gelöscht, zeigt die Liste wieder „Alle Konten“. Der Titel nennt zwei Namen, ab drei die Anzahl; der Tooltip des Titels, Druck und PDF nennen alle.
„Summe im Zeitraum“ ist die Summe der gelisteten Buchungen einschließlich Umbuchungen, wie bei einer Kategorie, weitere Währungen
stehen daneben („Zusätzlich: …“), außer neben „Monatlich investiert“. Es gelten die gemeinsamen Filter der Kategorien; anheften lassen sie sich nur für eine einzelne.
Ein Diagramm gibt es für die gemeinsame Auswahl nicht.

## Tastatur (macOS)

⌘A wählt alle Buchungen der Liste, ⌘C kopiert die gewählte Buchung (`BookingListCommands`). Beide Befehle hängen an der
geteilten Ansicht des Fensters, nicht an der Liste: Eine Liste, die wieder erscheint (nach „Vermögen“ oder einem Depot),
bekommt den Tastaturfokus an anderer Stelle, und ein Befehl an der Liste selbst wäre dann nicht mehr erreichbar.
Ohne kopierbare Buchung bleibt die Zwischenablage unverändert.

## Tagesüberschrift (`DayHeader`)

| Element | Inhalt |
| --- | --- |
| Band | Hellblau wie die Filterzeile (`Theme.accent` mit 10 % Deckkraft), oben und unten eine Trennlinie |
| Links | „Heute, …“ / „Gestern, …“ / Wochentag und Datum, halbfett in `Theme.secondary`. Auf dem iPhone mit Saldenanzeige das kurze Datum ohne Wochentag (VoiceOver liest das lange); bei Bedienungshilfen-Schriftgrößen steht der Tagessaldo dann darunter. Das iPhone hat in „Standard“ außerdem weniger Abstand in Zeile und Tageskopf sowie zwischen den Tagen |
| Rechts | „Saldo …“: Kontostand am Ende des Tages (nur mit „Saldo anzeigen“ und einer Kontoauswahl, #577) |
| Markierter Tag | Der Tag, auf den der Marker im Saldo-Diagramm zeigt: Punkt und Akzentfarbe statt Grau (#593) |

## Buchungszeile (`BookingRow`)

Auf dem iPhone steht die Buchungszeile bei Bedienungshilfen-Schriftgrößen untereinander (#4082): der Name neben dem Signet über die ganze Breite, darunter Kategorie und Zweck, dann Zeichen und Betrag. Die Teile einer aufgeteilten Buchung setzen den Betrag unter die Kategorie (`ViewLayout.stacksBookingRow`).

Die Kategorie der Buchung steht in der Zeile, solange **Kategorie in Buchungen** an ist ([Ansicht anpassen](ANSICHTEN_UI.md)) und das Konto sie nicht über sein Menü ausblendet (`ViewLayout.showsCategoryChip`). Ausgeschaltet steht sie weiter in den Details der Buchung und im Inspektor.

| Element | Anzeige auf dem Mac |
| --- | --- |
| Buchungsdatum | Im Tageskopf. In Ansichten ohne datierten Tageskopf steht das Datum in der Buchungszeile, etwa in „Kompakt“ oder „Neue Umsätze“. |
| Betrag | Rechtsbündig. Die Spalte reserviert bei Standardschrift 136 pt und wächst mit der Schriftgröße. Sehr lange Beträge erweitern die Spalte der einzelnen Zeile. Passt in Kompakt selbst das Kategoriesymbol nicht mehr, belegen Betrag, Notiz und Vormerkung nur ihre tatsächliche Breite. So bleibt mehr Platz für den Händlernamen. |
| Kategorie | In Standard und Großzügig unter dem Händler. Bei Aufteilungen steht „Aufgeteilt“ mit der Anzahl der Teile im Kategoriefeld. In Kompakt folgen Symbol und Kategoriename einzeilig auf den Händler. Lange Kategorienamen nutzen den Platz des Verwendungszwecks. Dieser wird zuerst gekürzt und entfällt, wenn weniger als 80 pt bei Standardschrift bleiben. Passt der Kategoriename auch dann nicht, bleibt das Symbol. Der Chip mit Symbol bleibt gleich hoch. Erst wenn auch dafür der Platz fehlt, entfällt er. |
| Symbole | Der Prüfstatus steht ganz links, in Kompakt vor dem Datum. Neu-Punkt und Prüfhaken teilen sich einen Platz. Notiz und Vormerkung stehen beim Betrag. Bei ausgeblendeter Kategoriespalte steht das Aufteilungssymbol beim Händler. |
| Aktionen | Nur in Standard: „•••“ unter dem Betrag der ausgewählten Zeile und der Zeile unter dem Zeiger: die häufigen Befehle des Kontextmenüs, darunter Kategorie und Tags. Gehört die Zeile zur Mehrfachauswahl, gelten beide für alle ausgewählten Buchungen. |
| Verwendungszweck | Im Textbereich. Standard kürzt ihn bei Platzmangel. Großzügig zeigt die Details unter der Zusammenfassung. |

### Aufgeklappte Details

Auf dem Mac stehen die Detailfelder in ihrer Reihenfolge nebeneinander und nutzen die verfügbare Breite.
Passt das nächste Feld nicht mehr daneben, beginnt es in einer neuen Zeile. Ein Wert kann umbrechen,
wenn sein Feld breiter als die gesamte Zeile ist. In der aufgeklappten Kompaktzeile steht der Verwendungszweck
unter dem Händlernamen und die Kategorie im Zeilenkopf. Eine bereits im Titel oder am Anfang des Verwendungszwecks sichtbare Umsatzart entfällt im Detailbereich. Bei wenig Platz öffnet das Kategoriesymbol die Auswahl. Entfällt auch das Symbol aus Platzgründen, bleibt die Kategorie in den aufgeklappten Details bedienbar. Amazon-Gutschriften zeigen den Block
„Erstattung zu“ in der Buchungsliste, wenn die zugehörige Bestellung Artikeldaten enthält.

Die Detailfelder beginnen in Kompakt ebenfalls unter dem Händlernamen. Brauchen sie dort mindestens vier
sichtbare Zeilen und sparen sie unter dem Datum mindestens eine ganze Zeile, beginnt der gesamte Block
bündig mit der ersten Datumsziffer. Ein etwas größerer Abstand trennt ihn vom Verwendungszweck.
Umbrüche innerhalb eines Feldes zählen mit. Kopfzeile und Verwendungszweck bleiben an ihrer Position
und zählen nicht mit. Bei jeder Größenänderung ist die Breite unter dem Händlernamen der Ausgangspunkt.

In Kompakt scrollen ↑ und ↓ nur so weit, bis die Auswahl sichtbar ist. Ist die aufgeklappte Buchung höher als der sichtbare Bereich, bleibt ihr Titel oben.

### Ränder

Auf dem Mac reichen Zeilenfarbe, Auswahl und Linien bis an beide Kanten der Spalte, auch in „Neue Umsätze“. Der Inhalt beginnt
und endet bei 16 pt. Nur in „Kompakt“ beginnen die Linien zwischen den Buchungen (sichtbar mit „Kontrast erhöhen“) ebenfalls bei 16 pt.
In „Neue Umsätze“ zeigen der Kontokopf mit Linie (und Signet, wenn das Konto in der Seitenleiste steht) und die je Konto neu
beginnende Tönung, zu welchem Konto eine Zeile gehört.

### Zeilenfarben

| Fall | Hintergrund |
| --- | --- |
| Gerade Zeile | `Theme.row` (weiß / dunkles Blau) |
| Ungerade Zeile | `Theme.rowAlternate` (hellgrau / etwas helleres Blau), dieselbe Farbe wie in den Tabellen von Depot und Vermögen; gezählt wird über die ganze Liste, in „Neue Umsätze“ je Konto |
| Vorgemerkt (noch nicht gebucht) | Zeilenfarbe wie bei gebuchten Zeilen, darüber ein Schleier in derselben Farbe, siehe „Vorgemerkte Zeilen“. |
| Ausgewählt | Mac: deckende Fläche und 4 pt breite Markierung links wie in der Seitenleiste (`ListSelectionFill`). iOS: `Theme.selection` darüber. |

Auf dem Mac verwendet „Akzent“ die auf Kontrast geprüfte Farbe des Kopfbands. Bei „Dezent“ werden
14 % der zugehörigen Schriftfarbe beigemischt. So ergibt „Schiefer · Dezent“ in Hell `#C9D3E0` mit
Anthrazit, in Dunkel `#36445F` mit heller Schrift. Der Name und die Summe bei „Alle Konten“ verwenden
dieselbe Vordergrundfarbe. Negative Beträge behalten ihr Vorzeichen.

Kategorie- und Symbolfarben werden in der Helligkeit an die Auswahl angepasst. Tags erhalten eine
eigene deckende Fläche, Bildlogos behalten ihre Farben. `RowTextTests` prüft die Farbpaare für
alle vier Farbstile in Hell und Dunkel sowie mit „Kontrast erhöhen“.

### Vorgemerkte Zeilen

`PendingRow` (`PendingRow.swift`) legt fest, wie eine noch nicht gebuchte Zeile aussieht, auf Mac, iPhone und iPad und in allen
drei Dichten gleich:

- Alle Texte und Symbole stehen in der Textfarbe, auch Kategorie, Konto, Tags, Neu-Punkt, gezeichnete Logos und Gutschriften
  (das Plus bleibt). Etiketten und Logokacheln haben denselben neutralen Grauton. Bildlogos erscheinen in Graustufen.
- Darüber liegt ein Schleier in der Zeilenfarbe. Seine Deckkraft wird berechnet: so stark, wie es 4,5:1 für Text auf einem
  Etikett zulässt (mit „Kontrast erhöhen“ 7:1). Auf dem Mac sind das 37 % in Hell und 45,5 % in Dunkel.
- Unter dem Betrag steht „Vorgemerkt“ mit einer Uhr in der Warnfarbe (`PendingLabel`). Der Schleier spart diese Stelle aus.
  Fehlt der Platz, entfällt die Uhr; das Wort wird nie gekürzt. Auf iPhone und iPad zeigt eine zu lange Kategorie dann
  nur ihr Symbol.
  In gestapelten Zeilen (iPhone, Bedienungshilfen-Schriftgrößen) bleibt der Name stehen und wird notfalls gekürzt.
  In „Kompakt“ entfällt eine Kategorie ohne Platz ganz, wie in gebuchten Zeilen.
- Die ausgewählte Zeile hat keinen Schleier und sieht aus wie jede ausgewählte Zeile.

Eine Farbe in der Buchungszeile, die nicht aus `RowText` kommt, braucht deshalb `RowTint`, sonst bleibt sie in vorgemerkten
Zeilen bunt. `PendingRowTests` misst Kontrast und Farben an der gezeichneten Zeile.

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
| Kontextmenü: Tags, Darlehen, Offline-Konten | `SensitiveMenu`: gesperrter Eintrag ohne Untermenü, solange die Namen verborgen sind |
| Kontextmenü: „Nach „…“ suchen“ | Name über `redaction.masking(…)`, dann gesperrt |
| Datum, Tagesüberschrift | sichtbar |

Prüfen: `swift run GiroCrabMac --demo-seed --redact --screenshot /tmp/r.png` und `--redact=labels`.
