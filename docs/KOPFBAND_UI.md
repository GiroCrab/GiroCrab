# Kopfband

Jede Hauptansicht und jede Sicht hat ein gemeinsames Kopfband (`ViewBand.swift`). Es zeigt ihren Namen und ihre wichtigste Zahl.

## Inhalt

- links der Name der Ansicht,
- rechts eine Hauptzahl mit Beschriftung und höchstens eine Zusatzzeile,
- auf dem Mac eine mit der Schrift skalierende Mindesthöhe (`ViewLayout.bandHeight`). Auf iPhone und iPad wächst das Band bei großen Bedienungshilfenschriften und stellt die Zahl dann unter den Titel.

Diagramme, Filter, Umschalter, Knöpfe und Kennzahlenreihen gehören nicht ins Band. Die Sicht-Umschalter bleiben in der Symbolleiste beziehungsweise in der Ansicht. Beträge und Stückzahlen sind `.sensitive(.amounts)`.

| Ansicht | Hauptzahl | Zusatzzeile |
| --- | --- | --- |
| Alle Konten, Gruppen | Saldo mit Beschriftung des Kopfbereichs | Gesamt aller Konten |
| Konto | Saldo | Bank, IBAN, Inhaber, Notiz; bei Karten mit Limit der Verfügungsrahmen |
| Konten-Filter | Summe der gewählten Konten, nur Hauptwährung | – |
| Kategorie | Summe im Zeitraum | – |
| Neue Umsätze | Anzahl | Eingänge · Ausgänge (Euro, erst wenn alle geladen sind) |
| Ohne Kategorie | Anzahl | – |
| Sparpläne & Perks | monatlich investiert | aktive Sparpläne |
| Depot, Sachwerte-Konto | Wert | unrealisierter Gewinn bzw. Anzahl Positionen |
| Vermögen – Alles, Cash, Wertpapiere, Sachwerte | Nettovermögen bzw. Wert des Reiters | Werte · Schulden, unrealisierter Gewinn bzw. Positionen |
| Vermögen – Ausschüttungen | Netto im gewählten Jahr bzw. über alle Jahre | – |
| Geplant | abgehend im Zeitraum | eingehend |
| Lastschriften | aktive Mandate | inaktive |
| Abos & Verträge | Ausgaben im gewählten Takt (Euro) | Einnahmen |
| Belege & Postbox | Anzahl Dokumente | – |

Beträge verschiedener Währungen werden nicht summiert (#569). Weitere Währungen stehen in der Zeile unter dem Band.

## Darunter

Unter dem Band folgen gegebenenfalls Sicht-Umschalter, zuletzt abgerufene Daten oder ergänzende Angaben, das Diagramm, die Filter und der Inhalt. Auf iPhone und iPad stehen die Sicht-Umschalter der Buchungen und des Depots wie bisher über dem Band. Die Filter bleiben beim Ausblenden des Diagramms verfügbar. Die Kennzahlenreihe der Buchungsliste gehört zum Inhalt und scrollt mit ihm.

In Vermögen stehen die Inhaber und die Häkchen für Verbindlichkeiten und Direktbesitz in der Filterzeile. Die Zusammensetzung steht über den Filtern. Hinweise zum Stichtag und zu ausgeblendeten Immobilien folgen darunter.

## Diagrammhöhe

Die Standardhöhe für Verlaufs- und Kopfdiagramme beträgt bis zu 140 pt auf dem Mac, 130 pt bei regulärer Breite auf dem iPad und 92 pt bei kompakter Breite (`ChartArea`). Bei geringer Fensterhöhe verkleinert sich das Diagramm. Reicht die Höhe auch für das kleinste Diagramm (44 pt) nicht mehr, bleibt das Diagramm auf dem Mac weg, damit Band, Diagramm und Filter nie mehr als die halbe Fensterhöhe belegen (`ChartArea.fits`). In Vermögen teilen sich Band, Diagramm und Filter die obere Hälfte der verfügbaren Höhe. Die Sicht-Umschalter haben ihr eigenes Höhenbudget. Umfangreiche Legenden bleiben im begrenzten Diagrammbereich scrollbar.

Linie und Fläche tragen die Farbe des Kopfband-Farbschemas, der Diagrammbereich liegt auf einem eigenen getönten Feld (`ChartColors`, `chartArea()`); bei „Dezent“ zurückhaltender. Kategorien in Balken und Torte behalten ihre Farben.

## Diagramm ein- und ausblenden

„Diagramm“ in der Symbolleiste (`chart.xyaxis.line`) steuert die Anzeige in allen Ansichten (`ViewLayout.compactHeaderKey`). Auf dem Mac gibt es denselben Schalter auch unter Ansicht › „Diagramm anzeigen“. Ohne Diagramm ist der Schalter ausgegraut (`AppModel.hasDiagram`). Ein zuvor am Diagramm eingeklapptes Diagramm bleibt nach dem Update ausgeblendet.

Ändert der Zeitraum nur das Diagramm, verschwindet seine Auswahl mit ihm. Ändert er Hauptzahl, Liste oder Kennzahlen, bleibt sie sichtbar.

## Prüfen

Die wichtigsten Demo-Ansichten öffnen auf dem Mac mit `GIROCRAB_NO_KEYCHAIN=1 swift run GiroCrabMac --demo-seed --view <alle|neu|vermoegen|geplant|lastschriften|abos|belege>`. Für iPhone und iPad sind die Navigations-UI-Tests in `docs/ui-screens.tsv` aufgeführt.
