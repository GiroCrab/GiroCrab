# Kopfband

Jede Hauptansicht und jede Sicht hat ein gemeinsames Kopfband (`ViewBand.swift`). Es zeigt ihren Namen und ihre wichtigste Zahl.

## Inhalt

- links der Name der Ansicht,
- rechts eine Hauptzahl mit Beschriftung und höchstens eine Zusatzzeile, an deren Ende die Abrufzeit steht (abschaltbar),
- auf dem Mac eine mit der Schrift skalierende Mindesthöhe (`ViewLayout.bandHeight`). Auf iPhone und iPad wächst das Band bei großen Bedienungshilfenschriften und stellt die Zahl dann unter den Titel.

Diagramme, Filter, Umschalter, Knöpfe und Kennzahlenreihen gehören nicht ins Band. Die Sicht-Umschalter bleiben in der Symbolleiste beziehungsweise in der Ansicht. Beträge und Stückzahlen sind `.sensitive(.amounts)`.

| Ansicht | Hauptzahl | Zusatzzeile |
| --- | --- | --- |
| Alle Konten, Gruppen | Saldo mit Beschriftung des Kopfbereichs | Gesamt aller Konten |
| Konto | Saldo | Bank, IBAN, Inhaber, Notiz; bei Karten mit Limit der Verfügungsrahmen |
| Konten-Filter | Summe der gewählten Konten, nur Hauptwährung | – |
| Kategorie, mehrere Kategorien | Summe im Zeitraum | – |
| Tag | Summe im Zeitraum, von den Buchungen der Liste (folgt Suche und allen Filtern) | – |
| Neue Umsätze | Anzahl | Eingänge · Ausgänge (Euro, erst wenn alle geladen sind) |
| Ohne Kategorie | Anzahl | – |
| Sparpläne & Investitionen | monatlich investiert | aktive Sparpläne |
| Depot | Wert | Bankname · Depotnummer · Kontoinhaber · Zahl der Positionen, in allen Reitern gleich |
| Sachwerte-Konto | Wert | Anzahl Positionen |
| Vermögen – Alles, Cash, Wertpapiere, Sachwerte | Nettovermögen bzw. Wert des Reiters | Werte · Schulden, unrealisierter Gewinn bzw. Positionen |
| Vermögen – Ausschüttungen | Netto im gewählten Jahr bzw. über alle Jahre | – |
| Geplant | abgehend im Zeitraum | eingehend |
| Lastschrifteinzug | aktive Mandate | inaktive |
| Abos & Verträge | Ausgaben im gewählten Takt (Euro) | Einnahmen |
| Belege & Postbox | Anzahl Dokumente | – |

Beträge verschiedener Währungen werden nicht summiert (#569). Weitere Währungen stehen in der Zeile unter dem Band, außer neben „Monatlich investiert“.

**Abrufzeit** steht überall am selben Platz: rechts, am Ende der Zusatzzeile, mit einem Punkt angehängt (`ViewBand(fetch:)`, `BandFetch`). Ist die Zeile sonst leer, steht sie dort allein. Unter das Band rückt sie nie. Sie ist überall etwas kleiner und heller als die Angaben davor. Auf Mac und iPad wird das Band durch sie nicht höher. Eine Uhr mit Datum und Uhrzeit nennt den letzten Abruf, bei mehreren Bankzugängen die Spanne vom ältesten bis zum neuesten. Ein Einzelabruf zählt mit. Ist der Kontofilter aktiv, zählen nur die gewählten Konten. Blendet der Privatmodus persönliche Angaben aus, fehlt die Zeit, auch im Fenster der Menüleiste. Konten ohne Bankzugang haben keine Abrufzeit. Ein Depot nennt keinen Bewertungstag; er steht unter „Datenlage …“ (Mac) und im Wertverlauf.

Reicht der Platz auf Mac oder iPad nicht, entfällt die Abrufzeit als Erstes, bevor Angaben oder der Name gekürzt werden. Auf dem Mac nennt dann der Tooltip der Zusatzzeile den Abruf.

Ein Schalter gilt für alle Konten, Depots und Gruppen, ab Werk an: Mac **Ansicht anpassen › Kopfleiste › Kontoinformationen** (für „Einfach“ und „Erweitert“ getrennt), iPhone und iPad **⋯ › Ansicht anpassen › Kontokopf** (je Gerät). Wer ihn ausgeschaltet hat, behält das; „Auf Standard zurücksetzen“ schaltet ihn ein. Konten und Depots lassen sich nicht getrennt einstellen.

| Stelle | Folgt „Abrufzeit“ |
| --- | --- |
| Konten, Kreditkarten, Darlehen, Bestellkonten, Depots mit allen Reitern | ja |
| Alle Konten, Gruppen, Banken, Kategorien (auch mehrere zusammen) | ja |
| Einzelnes Konto im Fenster der Menüleiste | ja |
| Seitenleiste unten | nein: Status des ganzen Tresors |
| Sachwerte („Bewertung vom“, „Metallkurs vom“, „Kurs vom“), „Stand“ in der Übersicht mehrerer Depots | nein: Datum des Werts, nicht des Abrufs |
| Einstellungen › Banken, iCloud, Updates | nein: Status des Zugangs oder Dienstes |
| Fehler, Freigaben, unvollständige Historie | nein: Hinweise, die man sehen muss |

Bankname, Nummer und Kontoinhaber folgen bei Konto und Depot denselben Schaltern (`AccountIdentity`). Ein Depot zeigt auf dem Mac seine Depotnummer, wenn die Bank eine liefert, wie beim Konto ohne IBAN; Kontonotiz und Kartenbetrag gibt es dort nicht. Bei wenig Platz entfallen nacheinander Abrufzeit, Zahl der Positionen, Inhaber, Nummer, Bankname. Hinweise wie „Positionen: … Differenz“ stehen unter dem Band.

Die Zusatzzeile eines Kontos bleibt auf Mac und iPad (auch in schmalen Fenstern) einzeilig; was nicht passt, entfällt von rechts. Auf dem iPhone bricht sie bei kompakter Breite auf so viele Zeilen um wie nötig, auch bei sehr großer Schrift (#3939). Auch die Abrufzeit bekommt auf dem iPhone bei Bedarf eine weitere Zeile, denn dort gibt es keinen Tooltip.

## Darunter

Unter dem Band folgen gegebenenfalls Sicht-Umschalter oder ergänzende Angaben, das Diagramm, die Filter und der Inhalt. In der Buchungsliste auf dem Mac stehen die Filter über dem Diagramm ([Gruppieren](GRUPPIEREN_UI.md)). Auf iPhone und iPad stehen die Sicht-Umschalter der Buchungen und des Depots wie bisher über dem Band. Die Filter bleiben beim Ausblenden des Diagramms verfügbar. Die Kennzahlenreihe der Buchungsliste gehört zum Inhalt und scrollt mit ihm.

In Vermögen stehen die Inhaber und die Häkchen für Verbindlichkeiten und Direktbesitz in der Filterzeile. Die Zusammensetzung steht über den Filtern. Hinweise zum Stichtag und zu ausgeblendeten Immobilien folgen darunter.

Umfasst die Auswahl mindestens zwei Darlehen (Kontogruppe, Kontoart, Bank oder Mehrfachauswahl), steht unter dem Diagramm die „Gesamttilgung“: Anteil, Restschuld und ursprünglicher Betrag, je Währung getrennt. Darlehen ohne ursprünglichen Kreditbetrag werden nicht eingerechnet und gezählt genannt.

## Diagrammhöhe

Die Standardhöhe für Verlaufs- und Kopfdiagramme beträgt bis zu 140 pt auf dem Mac, 130 pt bei regulärer Breite auf dem iPad und 92 pt bei kompakter Breite (`ChartArea`). Bei geringer Fensterhöhe verkleinert sich das Diagramm. Reicht die Höhe auch für das kleinste Diagramm (44 pt) nicht mehr, bleibt das Diagramm auf dem Mac weg, damit Band, Diagramm und Filter nie mehr als die halbe Fensterhöhe belegen (`ChartArea.fits`). In Vermögen teilen sich Band, Diagramm und Filter die obere Hälfte der verfügbaren Höhe. Die Sicht-Umschalter haben ihr eigenes Höhenbudget. Umfangreiche Legenden bleiben im begrenzten Diagrammbereich scrollbar. Die Legendenzeile von „Konsum vs. Investition“ kommt zur Diagrammhöhe dazu. Auf iPhone und iPad wachsen dieses Diagramm und das der Sparpläne eines Depots mit der Schriftgröße.

Die Karte „Wertverlauf“ nutzt in Depot und Sachwerte-Konto dieselbe Höhe, dazu, was ihre einzeilige Leiste frei lässt; der Platz darunter gehört der Positionsliste. In `Vermögen › Wertpapiere` ist das Diagramm wie die übrigen Verläufe dort bis zu 220 pt hoch, dazu kommt auch hier der freie Platz der Leiste. Die Linie trägt die Akzentfarbe auf dem Grund der Karte, ohne getöntes Feld.

Linie und Fläche tragen die Farbe des gewählten Farbstils, der Diagrammbereich liegt auf einem eigenen getönten Feld (`ChartColors`, `chartArea()`); bei „Dezent“ zurückhaltender. Kategorien in Balken und Torte behalten ihre Farben.

## Darstellungsoptionen

Es gibt eine einzige Auswahl: Einstellungen › Darstellung › „Farbstil“ (`AppColorLook`), gleich auf Mac, iPhone und iPad. Sie bündelt die Farbe und die Stärke des Kopfbands:

| Auswahl | Farbe | Kopfband |
| --- | --- | --- |
| **Schiefer · Akzent** (Standard) | bläulich | deutlich abgehoben: kräftige Farbe, helle Schrift |
| Schiefer · Dezent | bläulich | kaum abgehoben, im hellen Erscheinungsbild dunkle Schrift |
| Graphit · Akzent | grau | deutlich abgehoben |
| Graphit · Dezent | grau | kaum abgehoben |

Die Farbe (Schiefer oder Graphit) färbt Buchungsliste, Seitenleiste, Infobereich und Kopfband gemeinsam (`AppSurfaceStyle`: Schiefer = `tinted`, Graphit = `neutral`; `HeaderBandScheme` leitet sich daraus ab). Akzent/Dezent steht in `HeaderBandEmphasis` (Schlüssel `headerStyle`). Es gibt keine eigene Kopfband-Farbe mehr; weitere Farben wären ein neuer Fall in `AppColorLook`.

Die Auswahl (`ColorLookChooser`) zeigt im Normalzustand nur den gewählten Farbstil als große Vorschau in der Breite einer Rasterkachel, rechtsbündig unter dem Knopf, mit dem Namen („Schiefer · Akzent“, Häkchen) darunter wie unter den Kacheln (VoiceOver: Beschriftung „Vorschau des Farbstils“, Wert ist der Name); beim Ausklappen springt nichts, denn der gewählte Stil steht im Raster in der letzten Spalte der ersten Zeile. „Andere Farbstile“ (Knopf mit Zustand „Eingeklappt“/„Ausgeklappt“ für VoiceOver) blendet die Farbstile als Kacheln in einem Raster (`LazyVGrid`) ein, solange die Zeile für mindestens zwei Spalten reicht (Mac, iPad; Mindestbreite 250 pt, wächst mit der Schriftgröße). Weitere Farbstile brechen in neue Zeilen um und scrollen nie seitwärts (`ColorLookChooser.columns/rows`, Test `testColourLookGridWrapsAndFallsBackToTheList`). Jede Kachel (`ColorLookPreview`) zeigt in den echten Farben (`HeaderBand.appearance`, `Theme.surfaces`) die Seitenleiste mit Auswahl, das Kopfband mit Kontoname und Betrag, ein Tagesband und zwei Buchungen mit Beträgen, in Hell/Dunkel und bei erhöhtem Kontrast. Ein Klick auf eine Kachel wählt nur den Stil, das Raster bleibt offen und seine Reihenfolge ändert sich dabei nicht, damit man Stile bequem durchprobieren kann; eingeklappt wird nur über den Knopf „Andere Farbstile“. Der Zustand wird nicht gespeichert, die Einstellungen öffnen immer eingeklappt. Die gewählte Kachel hat einen kräftigen Rahmen und ein Häkchen; jede Kachel ist ein Auswahlknopf (Tastatur, VoiceOver: Name und „Ausgewählt“). Auf dem iPhone und bei zu wenig Breite bleibt die Liste mit der einen Vorschau darunter (ohne Ausklappen). Der Farbstil steuert die Flächen von Buchungszeilen, Tagesbändern, Seitenleiste und Infobereich, die Auswahlfarbe sowie die Kopfbandfarbe (der Infobereich fehlt in der Vorschau, er hat auf dem Mac dieselbe Fläche wie die Zeilen); die Flächen unterscheiden sich nur im dunklen Erscheinungsbild, in Hell sind beide Farben gleich (`Theme.surfaces`).

Migration (`HeaderBandOptions.migrate`, einmalig, wiederholbar ohne Wirkung): Wer Neutral gespeichert und noch keinen Bandstil gewählt hat, bekommt Dezent (wie bisher). Eine gespeicherte frühere Kopfband-Farbe (`surfaceScheme`) wandert in die Farbe: Graphit wird Neutral, Schiefer wird Schiefer; der alte Schlüssel entfällt. Ein gespeicherter Bandstil bleibt. Wer zuvor Liste und Kopfband verschieden eingestellt hatte, sieht danach beides in einer Farbe. Dezent hebt sich messbar ab (Test `testSubduedBandStillSetsItselfApart`, mindestens 1,04:1 zu den Flächen ringsum, Füllwerte unverändert).

## Diagramm ein- und ausblenden

„Diagramm“ in der Symbolleiste (`chart.xyaxis.line`) steuert die Anzeige in allen Ansichten (`ViewLayout.compactHeaderKey`). In Ansichten ohne Diagramm, etwa „Geplant“, ist der Knopf ausgegraut (`AppModel.hasDiagram`). Auf dem Mac steht dieselbe Einstellung auch in [Ansicht anpassen](ANSICHTEN_UI.md). Dort bleibt sie immer schaltbar und gilt für alle Ansichten mit Diagramm. Ein zuvor am Diagramm eingeklapptes Diagramm bleibt nach dem Update ausgeblendet.

Ändert der Zeitraum nur das Diagramm, verschwindet seine Auswahl mit ihm. Ändert er Hauptzahl, Liste oder Kennzahlen, bleibt sie sichtbar.

## Prüfen

Die wichtigsten Demo-Ansichten öffnen auf dem Mac mit `GIROCRAB_NO_KEYCHAIN=1 swift run GiroCrabMac --demo-seed --view <alle|neu|vermoegen|geplant|lastschriften|abos|belege>`. Für iPhone und iPad sind die Navigations-UI-Tests in `docs/ui-screens.tsv` aufgeführt.
