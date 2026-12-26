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
  gewählten Zeitraum, in der Tabelle je Währung eine Spalte „Zusätzlich ‹Währung›“, in Monatskacheln und Monatsdetail mit
  „+“ und gedämpft, in „Nach Wertpapier“ die Gruppe „Zusätzlich in ‹Währung›“; es wird nichts
  umgerechnet. Die Vermögensseite nimmt dafür auch Depots in anderer Währung mit.
- **Bezugstag:** heute, bei gewähltem Stichtag (#3009) der Stichtag. Nichts danach Gebuchtes zählt, auch nicht in
  Listen; das laufende Jahr und „zwölf Monate“ enden dort (zwölf Kalendermonate, ab dem Tag nach demselben Tag im
  Vorjahr). Am Stichtag steht dessen Banner über der Seite, die Depots und Positionen sind die jenes Tages, und der
  Rhythmus entfällt (der Kern liest ihn aus allen Zahlungen).
- Die Zahlen rechnet der Kern (`Vault.distribution_summary`, `girocrab-core/src/distributions.rs`): Summen nach
  Monat und Wertpapier und der Rhythmus. Die Sicht ruft ihn (alles, gewähltes Jahr, letzte zwölf Monate, die beiden
  Vergleichszeiträume) und liest die Aktivitäten in einem `vaultOffMain`. Angezeigt wird nur, was für die aktuelle
  Wahl geladen wurde (`loadKey`); sonst steht ein Ladezeichen, bei einem Fehler die Meldung mit „Erneut versuchen“.

## Ort

- **Vermögen › Wertpapiere**: der Umschalter „Bestand | Ausschüttungen“ steht rechts neben dem Titel (iOS: unter
  der Ansichtswahl), wie die Reiter im Depot. Die Inhaber-Auswahl gilt auch hier.
  Start mit Demo-Daten: `--demo-seed --view vermoegen-ausschuettungen`.
- **Depot › Ausschüttungen**: eigener Reiter „Positionen | Aktivitäten | Ausschüttungen | Sparpläne“ (⌘1 bis ⌘4;
  auf dem iPhone scrollt die Leiste seitlich, damit jeder Reiter seinen vollen Namen behält). Er zeigt dieselbe Sicht wie unter
  Vermögen, nur für dieses Depot. Der Depot-Kopf zeigt dort nur Name, Bank und Depotwert (`AssetHeaderCard`
  mit `plain`): kein Wertverlauf, kein Zeitraum-Menü, keine Depot-Kacheln, kein Knopf zum Einklappen.
  Wie bei den anderen Reitern liegt oben das farbige Kopfband (macOS): Depot-Kopf und die Karte „Ausschüttungen“
  (Diagramm, Kopfzeile, Jahrestabelle) stehen darauf, Monatskacheln, Monatsdetail und „Nach Wertpapier“ darunter auf
  dem hellen Grund. Beide Teile teilen eine Ladung und den gewählten Monat (`DistributionsState`).
  Unter Aktivitäten zeigt der Filter „Ausschüttungen“ nur die schlichte Liste.
  Start: `--demo-seed --select einzeltitel --depot-tab distributions`.
- **Kachel „Ausschüttungen“** im Kopf von Vermögen › Wertpapiere und im Depot: ein Klick öffnet die Sicht.

## Aufbau

Die Sicht hat ihren eigenen Zeitraum: ein Kalenderjahr oder „Alle Jahre“ (Standard: das laufende Jahr), in Depot
und Vermögen gleich und unabhängig vom Depot-Zeitraum.

1. **Ausschüttungen** (Hauptgrafik, ganz oben wie der Wertverlauf bei Positionen): eine Karte, deren obere Zeile
   wie beim Wertverlauf im Depot aufgebaut ist. Rechts die **Jahres-Chips** in der Optik der Zeitraum-Chips des
   Depot-Diagramms (`ChartPeriodChips`, segmentiert, ohne Kalender-Knopf): die neuesten Jahre mit Zahlungen (höchstens
   fünf, `DistributionYears.maxShown`) und „Alle“. Sie legen den Zeitraum der Kopfzeile, der Kacheln und von „Nach
   Wertpapier“ fest; ein Klick auf einen Jahresbalken setzt den Chip und umgekehrt (ein älteres Jahr kommt dabei als
   eigener Chip dazu). Links daneben der Umschalter „Jahr | Monat“ in Form und Stelle des €/%-Umschalters
   (`ValueChartUnitPicker`); die gewählte Darstellung bleibt gespeichert (`distributions.chartMode`, für Depot und
   Vermögen gemeinsam). Ist die Karte zu schmal (iPhone), stehen die Chips zuerst über die volle Breite, darunter Titel
   und Umschalter.
   - **Kopfzeile** unter dem Titel: groß das Netto des Zeitraums in Euro („165,42 €
     netto 2026“ bzw. „netto, alle Jahre“), daneben eine Plakette „+10,7 % zum Vorjahr“ (grün `inflow`/`inflowBadge`,
     rot `charge`/`outflowBadge`; fehlt ohne Vorjahr und bei „Alle“). Ein abgeschlossenes Jahr wird mit dem ganzen
     Vorjahr verglichen; das laufende Jahr vom 1. Januar bis heute mit dem Vorjahr vom 1. Januar bis zum selben Tag
     (`DistributionGrowth.spans`), die Plakette heißt dann „+10,7 % zum Vorjahreszeitraum“. Darunter gedämpft, jeder
     Wert einmal; die kurzen Werte ohne Umbruch in sich (geschützte Leerzeichen, „Ø 13,78 € je Monat“ bleibt
     zusammen), nur die lange Rendite darf umbrechen: Brutto · Steuern · (Gebühren) · Zahlungen (bei zweiter Währung „… in Euro“) · Ø je
     Monat mit Zahl der Monate (netto ÷ begonnene Monate des Zeitraums, `DistributionData.monthsCovered`). Darunter in
     eigener Zeile „Gesamtrendite (12 M)“ (Brutto der letzten zwölf Monate ÷ Wert aller Positionen, „auf den Einstand“
     dahinter; nur wenn alle Depots die Währung der Zahlungen haben und für jedes mit Wert vollständige Positionen vorliegen, auf den
     Einstand nur, wenn jede Position einen kennt). Darunter je anderer Währung „Zusätzlich in ‹Währung›: ‹Betrag des Zeitraums›. Nicht umgerechnet …“, auch
     mit 0, damit die Karte ihre Höhe behält. In beiden Darstellungen folgen Legende, Diagramm und ein kurzer Hinweis;
     Legende und Hinweis der anderen Darstellung liegen unsichtbar darunter (`evenHeight`), so bleibt die Kartenhöhe
     beim Umschalten gleich.
   - **Jahr**: ein Balken je Kalenderjahr, höchstens fünf ab der ersten Zahlung: bis heute, oder bis zur letzten Zahlung, wenn sie so
     lange her ist, dass nur leere Jahre blieben; ein gewähltes älteres Jahr mit Zahlungen verschiebt das Fenster
     (`DistributionYears.span`). Ältere Jahre wählt „Früher“ neben den Chips.
     netto, gestapelt nach Wertpapier (die fünf größten dieser Jahre mit eigener Farbe aus `WealthPalette`, der Rest als „Übrige“), die Summe über
     jedem Balken, das laufende Jahr mit „bis heute“. Klick/Tippen auf ein Jahr wählt es und wechselt zu „Monat“.
     Ist ein Jahr gewählt, werden die anderen Balken blass. Rechts eine Euro-Skala mit gestrichelten Hilfslinien wie
     bei „Monat“.
   - **Tabelle** Jahr × Monat als eigene Karte unter der Chart-Karte (im Depot unter dem Kopfband), in beiden Darstellungen: (jedes Jahr mit Zahlungen, alle zwölf Monate, leere mit „–“) mit
     Jahressumme, unabhängig vom gewählten Jahr, das älteste Jahr oben, das gewählte hervorgehoben; Beträge mit Cent wie in den Kacheln (gerundet wird nur an Balken und Achsen), die Farbstärke folgt dem Betrag. Passt sie nicht in die Karte, scrollt sie waagerecht. Offen in der
     breiten Ansicht (Mac, iPad), sonst zugeklappt; eine Wahl des Nutzers
     gilt (`distributions.table`). Eine Auswahl zeigt die Zahlungen des Monats und wählt bei gewähltem Jahr sein Jahr.
   - **Monat**: je Monat eine Gruppe mit einem Balken je Jahr in eigener Farbe (`DistributionYears`: kühle Töne der
     App-Palette, das neueste Jahr Blau; ein Jahr behält seine Farbe, wenn andere ein- oder ausgeblendet werden).
     Darüber die Jahre mit ihrer Nettosumme als Legende, das älteste zuerst (Zeit läuft überall von alt nach neu); Klick/Tippen blendet ein Jahr ein oder
     aus (das letzte sichtbare bleibt). Die Legende bietet die neuesten fünf Jahre an, zu Beginn sind die neuesten drei sichtbar, ein gewähltes Jahr immer;
     ist ein Jahr gewählt, treten die anderen zurück. Die Auswahl eines Monats zeigt seine Zahlungen (im gewählten
     Jahr, sonst im neuesten sichtbaren Jahr mit einer Zahlung in diesem Monat); der Monat der Liste ist an der
     Achse hervorgehoben, die Balken der anderen Monate treten zurück. Keine Prognose- oder schraffierten Balken.
   - **iPhone**: bis drei Jahre stehen alle zwölf Monate nebeneinander. Bei mehr als drei sichtbaren Jahren zeigt
     das Diagramm ein halbes Jahr und scrollt seitlich (Achse bleibt stehen); es öffnet auf dem Halbjahr mit dem
     Monat der Liste.
2. **Monate ‹Jahr›**: immer sichtbar, Kacheln Januar bis Dezember des gewählten Jahres (bei „Alle Jahre“ das Jahr des
   gewählten Monats, sonst das neueste mit Zahlungen). Je Kachel Monatsname und Monatssumme netto (je Währung
   getrennt), darunter jede Zahlung mit Logo (`PaymentLogoIcon`, wie in der Positionsliste; Logos aus: kein Logo), Name
   und Netto (bei nur einer Zahlung steht der Betrag nur als Monatssumme oben). Kacheln mit Zahlung auf `Theme.neutralTile` mit Rand `Theme.border`, leere nur ganz blass umrandet (schmal: ohne Rahmen und als niedrige Zeile); Monate ohne Zahlung, auch
   künftige, bleiben als Kachel mit „–“ stehen, keine Prognose. Die Auswahl (Kachel oder Diagramm) ist blau umrandet und getönt
   und zeigt die Zahlungen darunter, ein zweiter Klick blendet sie aus. Spalten: die größte Zahl aus 6, 4, 3, 2, 1, bei der jede Kachel mindestens 190 pt
   breit bleibt (Text-Skalierung eingerechnet; bei den Bedienungshilfen-Schriftgrößen von iOS immer eine), so sind alle Zeilen voll; ein `Grid`, damit die Kacheln einer Zeile
   gleich hoch sind.
3. **Gewählter Monat: ‹Monat›**: erscheint erst, wenn ein Monat gewählt ist (Kachel, Balken oder Tabellenzelle; keine
   Vorauswahl), direkt unter den Kacheln; die Summe im Kopf erst ab zwei Zahlungen. dieselbe Auswahl noch einmal hebt sie auf. Je Zahlung Logo und Wertpapier
   (die Spalte nimmt die übrige Breite), Zahltag, Stück, je Stück, Brutto, Steuern, Gebühren (nur wenn es welche gab),
   Netto und „Je Stück zum Vorjahr“ (Vergleich mit dem Zahltag desselben Wertpapiers, der dem Tag ein Jahr davor am
   nächsten liegt, höchstens 30 Tage daneben; Buchungen eines Tages in einem Depot zählen zusammen; sonst „–“),
   Zahlen rechtsbündig. Schmal und auf dem iPhone auch quer je Zahlung eine Fläche mit denselben Angaben
   umbrechend unter dem Namen. Alle Währungen, jeder Betrag in seiner eigenen.
   Die Zeile selbst reagiert nicht auf Klicks. Der Pfeil ganz rechts (wie in den Aktivitäten) und das Kontextmenü
   „Aktivität im Depot zeigen“ öffnen das Depot der Zahlung auf „Aktivitäten“ (`AppModel.revealActivity`): Art, Jahr,
   Suche und Zeitraum werden nur gelöst, wenn sie die Zeile verdecken, sie rückt in die Mitte und ist kurz getönt.
   „Buchung zeigen“ steht nur bei verknüpfter Buchung im Menü. ‹ führt zu demselben Jahr und
   Monat. Wo es ‹ nicht gibt, tut das nach einem Sprung aus „Vermögen“ der Tab „Vermögen“, wenn er direkt danach gewählt
   wird; innerhalb eines Depots behält sein Reiter „Ausschüttungen“ den Monat. Über die Seitenleiste geöffnet beginnt die
   Seite ohne Auswahl. Was noch zu zeigen ist (`AppModel.arrival`), verfällt, sobald eine andere Ansicht aufgeht.
4. **Nach Wertpapier**: Logo (wie in der Positionsliste, 30 pt), Netto im gewählten Jahr bzw. allen Jahren, Anzahl mit Rhythmus („Bisher 3 Zahlungen
   (quartalsweise)“, „Bisher“ nur solange im Zeitraum noch gebucht werden kann; Rhythmus aus allen bisherigen
   Zahlungen, am Stichtag keiner), letzte Zahlung mit Stück und Betrag je Stück und die „Positionsrendite (12 M)“
   auf Wert und Einstand (nur diese, die Kopfzeile rechnet mit allen Positionen).
Auf dem iPhone zeigen die Inhaber-Chips der Vermögensseite hier keine Beträge (das sind Depotwerte).
5. **Datenlage**: Depots ohne gespeicherte Ausschüttung werden genannt.

Die **Suche** des Depots (Wertpapier, ISIN, WKN) filtert die Zahlungen der Monate und „Nach Wertpapier“;
Kennzahlen, Diagramm und Tabelle zählen weiter alle, ein Hinweis darüber sagt das.

## Regeln

- Begriff: überall „Ausschüttungen“ als Oberbegriff für laufende Zahlungen aus Wertpapieren: Dividenden,
  Ausschüttungen von Fonds und ETFs und später auch Kupons von Anleihen. Nie „Erträge“: das schlösse Kursgewinne
  und Kontozinsen ein. Kupons kennt der Kern noch nicht (keine eigene `SecurityDirection`, die Anbindungen
  verwerfen sie); kommen sie dazu, nennt der Hinweis der Karte „Ausschüttungen“ sie mit, der Begriff bleibt.

- Rhythmus: Zahlungen, die weniger als 14 Tage auseinanderliegen, zählen als eine. Entscheidend ist der Median der
  bis zu sechs neuesten Abstände: 25–40 Tage monatlich, 75–105 vierteljährlich, 160–200 halbjährlich, 330–400 jährlich.
- Hinweistexte sagen auf dem Mac „Klick“, auf iPhone und iPad „Tippen“.
- Breite Fenster zeigen die Zahlungen als Tabelle, schmale (iPhone) als Zeilen mit zweiter Zeile; Zeilen sind
  mindestens 44 pt hoch.
- „Problem melden“: Beträge, Prozentwerte und Achsen `.sensitive(.amounts)`, Wertpapiernamen `.sensitive(.labels)`,
  Depotnamen `.sensitive()`. Auch Balken und
  Zellfarben zeigen Beträge und sind deshalb verdeckt.
- Logos: nur bereits auf dem Gerät gespeicherte; die Seite fragt keinen Anbieter (`localOnly`).
- Logik ohne Ansicht steht in `DistributionMetrics.swift` (Tests: `DistributionMetricsTests`), die des Kerns in
  `distributions/tests.rs`.
