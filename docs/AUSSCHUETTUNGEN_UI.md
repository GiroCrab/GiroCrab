# Ausschüttungen (UI-Aufbau)

Diese Seite beschreibt die Sicht **Vermögen › Wertpapiere › Ausschüttungen** (`DistributionsView.swift`) und den
Reiter „Ausschüttungen“ eines Depots. Sie gilt für macOS und iPhone/iPad. Bausteine und Regeln der übrigen
Vermögens- und Depotansichten stehen in `docs/DEPOT_UND_VERMOEGEN_UI.md`.

## Grundprinzip

Die Sicht zeigt nur **gebuchte** Ausschüttungen, also Dividenden von Aktien und Ausschüttungen von Fonds und ETFs: die Wertpapieraktivitäten mit Richtung `dividend`
(`security_transactions`, #314). Sie schätzt nichts, kündigt nichts an und fragt keinen Datendienst; Ex-Tage und
erwartete Zahlungen gibt es deshalb nicht. Was die Bank nicht als Aktivität liefert, fehlt, und die Sicht sagt das.

- Beträge: Brutto ist `value_cents`; Steuern und Gebühren sind die, die die Bank auf der Ausschüttung selbst
  einbehalten hat. Netto = Brutto − Steuern − Gebühren. Eigene Steuerzeilen (`tax`) gehören zu keiner einzelnen
  Ausschüttung und zählen nicht mit.
- comdirect meldet Ausschüttungen nur als Gutschrift auf dem Verrechnungskonto; der Kern legt daraus die Aktivität
  beim Depot an (`docs/DEPOT_DATENMODELL.md`), ebenso für quirion aus dem Liquiditätskonto
  und für FNZ aus der Wiederanlage im Depot. Nennt die Bank nur den Nettobetrag, gilt er auch als Brutto, und der
  Buchungstext endet mit „(netto)“ (`net_only`). Die Kopfzeile sagt es, wenn der Zeitraum solche Zahlungen hat; die
  Zahlung selbst zeigt bei Brutto und Steuern „–“ (schmal: beide fehlen), „Je Stück“ ist dann netto und wird nur mit
  Nettobeträgen des Vorjahres verglichen. Enthält nur der Zeitraum der Rendite (12 Monate) solche Zahlungen, sagt es
  eine eigene Zeile; die Aktivitäten nennen den Betrag „Nettobetrag“ bzw. „netto“.
- Währungen (#569): Summen, Kopfzeile, Diagramm und Tabelle sind in einer Währung: Euro, oder die andere, wenn nie
  in Euro gezahlt wurde (`DistributionData.currency`). Andere Währungen kommen „zusätzlich“: eine Zeile in der Kopfkarte für den
  gewählten Zeitraum, in der Monatsübersicht je Währung eine Spalte „+ ‹Währung›“, in Monatskarten und Monatsdetail mit
  „+“ und gedämpft, in „Zahlungen“ die Gruppe „Zusätzlich in ‹Währung›“; es wird nichts
  umgerechnet. Die Vermögensseite nimmt dafür auch Depots in anderer Währung mit.
- **Bezugstag:** heute, bei gewähltem Stichtag (#3009) der Stichtag. Nichts danach Gebuchtes zählt, auch nicht in
  Listen; das laufende Jahr und „zwölf Monate“ enden dort (zwölf Kalendermonate, ab dem Tag nach demselben Tag im
  Vorjahr). Am Stichtag steht dessen Banner über der Seite, die Depots und Positionen sind die jenes Tages, und der
  Rhythmus entfällt (der Kern liest ihn aus allen Zahlungen).
- Die Zahlen rechnet der Kern (`Vault.distribution_summary`, `girocrab-core/src/distributions.rs`): Summen nach
  Monat und Wertpapier und der Rhythmus. Die Sicht ruft ihn einmal für alles (alle Zahlungen, jedes Jahr, letzte zwölf Monate, die beiden
  Vergleichszeiträume des laufenden Jahres; ein anderes Jahr zu wählen lädt nichts nach) und liest die Aktivitäten in einem `vaultOffMain`. Angezeigt wird nur, was für die aktuelle
  Wahl geladen wurde (`loadKey`); sonst steht ein Ladezeichen, bei einem Fehler die Meldung mit „Erneut versuchen“.

## Ort

- **Vermögen › Wertpapiere**: der Umschalter „Bestand | Ausschüttungen“ steht rechts neben dem Titel (iOS: unter
  der Ansichtswahl), wie die Reiter im Depot. Die Inhaber-Auswahl gilt auch hier.
  Start mit Demo-Daten: `--demo-seed --view vermoegen-ausschuettungen`.
- **Depot › Ausschüttungen**: eigener Reiter „Positionen | Aktivitäten | Ausschüttungen | Sparpläne“ (⌘1 bis ⌘4;
  auf dem iPhone scrollt die Leiste seitlich, damit jeder Reiter seinen vollen Namen behält). Er zeigt dieselbe Sicht wie unter
  Vermögen, nur für dieses Depot. Der Depot-Kopf zeigt dort nur Name, Bank und Depotwert (`AssetHeaderCard`
  mit `plain`): kein Wertverlauf, kein Zeitraum-Menü, keine Depot-Kacheln, kein Knopf zum Einklappen.
  Wie bei den anderen Reitern liegt oben das farbige Kopfband (macOS): Depot-Kopf, Zeitraumauswahl und die erste
  Karte (Kennzahlen und Diagramm) stehen darauf, alles Weitere darunter auf dem hellen Grund. Beide Teile teilen eine
  Ladung und jede Auswahl (`DistributionsState`). In Vermögen steht die Summe im Kopfband und deshalb nicht noch einmal in der Karte.
  Unter Aktivitäten zeigt der Filter „Ausschüttungen“ nur die schlichte Liste.
  Start: `--demo-seed --select einzeltitel --depot-tab distributions`.
- **Kachel „Ausschüttungen“** im Kopf von Vermögen › Wertpapiere und im Depot: ein Klick öffnet die Sicht.

## Aufbau

Ganz oben steht der **Zeitraum der ganzen Seite**: „Alle Jahre“ oder ein Jahr, unabhängig vom Depot-Zeitraum. Die Seite
startet in Depot und Vermögen mit dem **laufenden Jahr**, auch vor seiner ersten Zahlung, solange das Vorjahr welche hat; sonst
mit dem letzten Jahr mit Zahlungen (`DistributionData.shownYear`). Dasselbe gilt für ein gewähltes Jahr, das es hier nicht gibt
(anderes Depot, früherer Stichtag). Angeboten werden die neuesten fünf Jahre (schmal drei), ältere über „Früher“. Daneben der
Schalter **„Mit Vorjahr vergleichen“**, ab Werk aus. Ist er an, kommt bei einem Jahr überall genau das Jahr davor dazu, bei „Alle Jahre“ die
Veränderung unter jeden Balken; ohne Zahlungen im Vorjahr ist er ausgegraut. Gibt es nur ein Jahr, stehen dort nur Jahr und Hinweis.

Die Abschnittstitel nennen den Zeitraum nicht noch einmal:

| Alle Jahre | Ein Jahr |
|---|---|
| **Ausschüttungen je Jahr** | **Ausschüttungen je Monat** |
| **Jahre im Vergleich** | **Monatsübersicht** |
| **Monatsübersicht** | **Jahreskalender** |
| **Zahlungen** | **Zahlungen** |

1. **Kennzahlen** (erste Karte): im Depot groß das Netto des Zeitraums, verglichen die Plakette „+10,7 % zum Vorjahr“ (grün
   `inflow`/`inflowBadge`, rot `charge`/`outflowBadge`). Ein abgeschlossenes Jahr steht gegen das ganze Vorjahr, das laufende
   gegen dieselben Tage („zum Vorjahreszeitraum (1.1. bis …)“, `DistributionGrowth.spans`). Darunter Brutto · Steuern ·
   (Gebühren) · Zahlungen · Ø je Monat (netto ÷ begonnene Monate, `DistributionData.monthsCovered`). „Rendite der letzten
   12 Monate“ (Brutto ÷ Wert aller Positionen, „auf den Einstand“ nur mit bekanntem Einstand jeder Position) steht nur bei
   „Alle Jahre“ und beim laufenden Jahr, und nur, wenn alle Depots die Währung der Zahlungen und vollständige Positionen haben.
   Je anderer Währung eine Zeile „Zusätzlich in …“.
2. **Ausschüttungen je Jahr** (`DistributionYearsChart`): ein einfarbiger Balken für jedes Jahr ab der ersten Zahlung
   (`DistributionYears.span`), die Summe darüber, solange Platz ist. Eine Auswahl setzt den Zeitraum. Mit Vergleich und vielen
   Jahren scrollt das Diagramm auf schmalen Flächen seitlich und beginnt beim neuesten Jahr.
3. **Jahre im Vergleich** (`DistributionMonthsComparison`): zwölf Gruppen, ein Balken je Jahr. Die Jahre darüber schalten
   nur dieses Diagramm; zu Beginn die neuesten drei, höchstens vier (mehr Farben lassen sich nicht unterscheiden), das letzte
   bleibt an. Ein Jahr behält seine Farbe, solange es an ist. Ältere Jahre: „Weitere Jahre“.
4. **Je Monat eines Jahres** (`DistributionYearMonthsChart`): ein einfarbiger Balken je Monat. Die gestrichelte Linie ist der
   Durchschnitt je Monat, das Vorjahr steht als heller Umriss links daneben. Der Schalter „Nach Wertpapier aufteilen“ rechts
   vom Titel (ab Werk aus, wird gemerkt) stapelt die Balken: Die fünf größten Wertpapiere über alle Zahlungen behalten ihre
   Farbe in jedem Jahr, der Rest ist „Übrige“. Ihre Legende steht unter dem Diagramm, damit die Balken beim Umschalten
   stehen bleiben. Farben je Wertpapier gibt es nur hier; Kalender und Listen zeigen Logos.
5. **Monatsübersicht** (`DistributionMonthTable`): Jahr × Monat, immer offen, als Tabelle mit Rahmen, Kopfzeile und feinen Linien.
   Die Zellen sind bis an die Linien gefärbt; die Farbstärke folgt dem Betrag, gemessen am höchsten Monat. „Gesamt“ und
   „Ø Monat“ stehen hinter einer Linie und bleiben ohne Farbe. Ein Strich heißt: nichts gezahlt, „+“: nur in anderer Währung (wählbar wie die übrigen); künftige Monate sind leer.
   Das älteste Jahr steht oben, der Spaltenkopf „Jahr“ dreht die Reihenfolge um. Die Summenzeile „Alle“ gibt es nur bei
   „Alle Jahre“, immer unten. Reicht die Breite nicht, stehen ganze Beträge, erst danach scrollt die Tabelle seitlich.
6. **Jahreskalender** (`DistributionMonthCards`): zwölf Karten mit Anzahl und Summe, verglichen mit der Summe
   des Vorjahresmonats. Ein Wertpapier ist je Monat und Währung eine Zeile, auch aus mehreren Depots: mit dem Tag, bei mehreren
   Zahlungen mit „7×“. Alle Beträge zählen mit ihrem Vorzeichen, nichts wird gepaart oder weggelassen. Spalten: die größte Zahl
   aus 6, 4, 3, 2, 1, bei der jede Karte mindestens 218 pt breit bleibt; auf dem iPhone mindestens 150 pt,
   ohne Tag und Logo (im Hochformat zwei Spalten, quer mehr). Bei den Bedienungshilfen-Schriftgrößen ist es eine Spalte.
   Alle zwölf Karten sind gleich hoch, auch Monate ohne Zahlung und künftige. Eine Karte hat höchstens fünf Zeilen (iPhone
   drei); passt mehr nicht hinein, ist die letzte „3 weitere …“ und öffnet alle Zahlungen des Monats als Popover, auf dem
   iPhone als Blatt. In der Karte wird nicht gescrollt: das finge das Scrollen der Seite ab.
7. **Zahlungen im ‹Monat›**: erscheint nach der Auswahl eines Monats in Diagramm, Tabelle (dann unter der Monatsübersicht) oder
   Karte (dann unter den Karten); „Schließen“ rechts vom Titel oder dieselbe Auswahl hebt sie auf. Je Zahlung Wertpapier (bei mehreren Depots mit Depotname),
   Zahltag, Stück, je Stück, Brutto, Steuern, Gebühren (nur wenn es welche gab) und Netto, ein Wertpapier zusammen, nach Tag.
   „Je Stück zum Vorjahr“ nur mit Vergleich: gegen den Zahltag desselben Wertpapiers, der dem Tag ein Jahr davor am nächsten
   liegt, höchstens 30 Tage daneben; Buchungen eines Tages in einem Depot zählen zusammen; sonst „–“. Schmal und auf dem
   iPhone auch quer je Zahlung eine Fläche mit denselben Angaben.
   Die Zeile selbst reagiert nicht auf Klicks. Der Pfeil ganz rechts und das Kontextmenü „Aktivität im Depot zeigen“ öffnen
   das Depot auf „Aktivitäten“ (`AppModel.revealActivity`): Art, Jahr, Suche und Zeitraum werden nur gelöst, wenn sie die Zeile
   verdecken. „Buchung zeigen“ steht nur bei verknüpfter Buchung im Menü. ‹ führt zu demselben Jahr und Monat, mit
   demselben Umschalter, Vergleich und denselben Sortierungen (`DistributionPick`). Wo es ‹ nicht
   gibt, tut das nach einem Sprung aus „Vermögen“ der Tab „Vermögen“, wenn er direkt danach gewählt wird; innerhalb eines
   Depots behält sein Reiter „Ausschüttungen“ den Monat. Was noch zu zeigen ist (`AppModel.arrival`), verfällt, sobald eine
   andere Ansicht aufgeht.
8. **Zahlungen** des ganzen Zeitraums, auch bei gewähltem Monat (dessen Zahlungen stehen in 7.). Der Umschalter rechts vom Titel:
   - **Je Wertpapier** (Start, `DistributionSecuritiesTable`): Wertpapier, Rhythmus (am Stichtag keiner), Zahlungen, Zuletzt,
     Rendite und auf Einstand (nur wie oben), Anteil an der Summe in der Währung der Seite und Netto, Start ist Netto absteigend;
     Zeilen ohne Wert stehen zuletzt.
   - **Einzeln** (`DistributionPaymentsList`): jede Zahlung mit Zahltag, Wertpapier, Depot (nur bei mehreren) und Netto, neueste
     zuerst. Beträge verschiedener Währungen werden beim Sortieren nicht verglichen. Pfeil und Kontextmenü führen wie in 7. zur Aktivität.

   Jede Spalte sortiert; schmal zweizeilige Zeilen mit Sortiermenü.

**Hinweise am Zeiger** (`DistributionHint`): Balken, Felder der Monatsübersicht, Kartenzeilen und „Zuletzt“ zeigen auf dem Mac Einzelheiten. Auf iPhone und
iPad stehen sie nach dem Tippen auf der Seite: unter dem Diagramm für den gewählten Monat, in „Zahlungen im ‹Monat›“ und unter
der angetippten Zeile der Wertpapiere.

Passen die zwölf Monate nicht in die Breite, scrollt nur die Monatstabelle seitlich; die Jahre bleiben links stehen. Bei den
größten Schriftgrößen von iPhone und iPad werden die Diagramme höher, schmale nennen nur jeden dritten Monat, und Tabellen
erscheinen auch auf dem iPad als zweizeilige Zeilen.

Auf dem iPhone zeigen die Inhaber-Chips der Vermögensseite hier keine Beträge (das sind Depotwerte).
**Datenlage**: Depots ohne gespeicherte Ausschüttung werden genannt.

Die **Suche** des Depots (Wertpapier, ISIN, WKN) filtert die Zahlungen der Monate samt Vorjahr und „Zahlungen“;
Kennzahlen, Diagramm und Monatsübersicht zählen weiter alles, ein Hinweis darüber sagt das. Gesucht
wird das Wertpapier: Passt eine seiner Buchungen, auch ein Kauf oder eine frühere Bezeichnung, erscheinen überall alle
seine Zahlungen.

## Regeln

- Begriff: überall „Ausschüttungen“ als Oberbegriff für laufende Zahlungen aus Wertpapieren: Dividenden,
  Ausschüttungen von Fonds und ETFs und später auch Kupons von Anleihen. Nie „Erträge“: das schlösse Kursgewinne
  und Kontozinsen ein. Kupons kennt der Kern noch nicht (keine eigene `SecurityDirection`, die Anbindungen
  verwerfen sie); kommen sie dazu, nennt der Hinweis der ersten Karte sie mit, der Begriff bleibt.

- Rhythmus: Zahlungen, die weniger als 14 Tage auseinanderliegen, zählen als eine. Entscheidend ist der Median der
  bis zu sechs neuesten Abstände: 25–40 Tage monatlich, 75–105 vierteljährlich, 160–200 halbjährlich, 330–400 jährlich.
- Hinweistexte sagen auf dem Mac „Klick“, auf iPhone und iPad „Tippen“.
- Breite Fenster zeigen die Zahlungen als Tabelle, schmale (iPhone) als Zeilen mit zweiter Zeile; Zeilen sind
  mindestens 44 pt hoch.
- „Problem melden“: Beträge, Prozentwerte und Achsen `.sensitive(.amounts)`, Wertpapiernamen `.sensitive(.securityNames)`,
  Depotnamen `.sensitive()`. Auch Balken und
  Zellfarben zeigen Beträge und sind deshalb verdeckt.
- Logos: nur bereits auf dem Gerät gespeicherte; die Seite fragt keinen Anbieter (`localOnly`).
- Logik ohne Ansicht steht in `DistributionMetrics.swift` (Tests: `DistributionMetricsTests`), die Diagramme in `DistributionCharts.swift`, die des Kerns in
  `distributions/tests.rs`.
