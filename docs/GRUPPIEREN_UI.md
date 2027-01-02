# Buchungen gruppieren (Mac)

Über der Buchungsliste zeigt das Diagramm „Gruppen“, wohin das Geld geht: nach Kategorie, Empfänger oder Konto (`GroupChart.swift`). Ein Klick auf eine Gruppe öffnet sie, und die Liste darunter zeigt genau ihre Buchungen. iPhone und iPad folgen später.

## Aufbau

- **Reihenfolge:** Kopfband, Angaben zur Auswahl, Filter, Diagramm, Liste. Zeitraum und Filter ändern das Diagramm, deshalb stehen sie darüber.
- **Diagrammwahl (`BookingChartRow`):** „Kontostand“ (bei Kategorien „Verlauf“), „Gruppen“ und „Aus“. Listen ohne eigenen Saldo (Suche, „Ohne Kategorie“, mehrere Kategorien, Tags) haben nur „Gruppen“ und „Aus“. „Aus“ ist dieselbe Einstellung wie „Diagramm“ in der Symbolleiste. Was zum gewählten Diagramm gehört, steht in derselben Zeile: links, wonach es teilt (Gruppierung, Balkenbreite), rechts die Darstellung.
- **Gruppieren nach:** Kategorie, Empfänger (bei Einnahmen Auftraggeber) oder Konto. Das Menü bietet nur an, was die Buchungen noch teilt.
- **Darstellung:** Kacheln, Balken oder Kreis, gezeichnet wie die Zusammensetzung eines Depots (`CompositionDrawing`). Die Balken zeigen alle Gruppen, Kacheln und Kreis fassen die kleinsten zusammen.
- **Zeile über der Grafik:** Summe der Ausgaben oder Einnahmen (das Wort wechselt die Richtung), der Pfad zur geöffneten Gruppe und ein ⓘ, wenn etwas nicht mitzählt.

## Regeln

- Die Summe einer Gruppe ist die der Buchungen, die sich beim Klick zeigen. Beides rechnet der Kern mit derselben Regel (`aggregation.rs`, `kpi_side`). Wie jede Liste zeigt auch die einer Gruppe Buchungen, die in keiner Summe zählen: solche in einer anderen Währung und, wo nur die Konten der Gesamtsumme zählen, die der übrigen Konten. Erstattungen mindern die Ausgaben ihres Empfängers. Werden verknüpfte Erstattungen verrechnet, mindern sie auch dann die Summe, wenn sie auf einem anderen Konto als dem geöffneten eingingen und deshalb nicht in der Liste stehen.
- Sind in der Seitenleiste mehrere Kategorien gewählt, sind die Gruppen deren Hauptkategorien. Ohne „Unterkategorien“ bleibt eine davon offen, wird aber nicht weiter nach Kategorien geteilt. In einer geöffneten Gruppe steht im Kopfband keine Summe, denn der Titel nennt weiter alle. Das gilt auch für einen Tag aus der Seitenleiste.
- Kategorien führen zu ihren Unterkategorien, danach zu den Empfängern. Dort bleibt das Diagramm stehen und hebt die gewählte Gruppe hervor. Ein zweiter Klick lässt sie los, ein Klick daneben wechselt.
- Eine andere Gruppierung gilt für alle Gruppen derselben Art: in jeder Kategorie mit Unterkategorien, in jeder ohne, unter jedem Empfänger.
- Hat eine Auswahl nur Einnahmen, zeigt sie diese. Die nächste Auswahl zeigt wieder die gewünschte Richtung.
- ‹ › gehen auch durch geöffnete Gruppen. Ein anderer Eintrag der Seitenleiste beginnt wieder oben.
- Nach einem Neustart zeigt die Zeile wieder das zuletzt gewählte Diagramm und die gewählten Gruppierungen, aber keine geöffnete Gruppe. ‹ › ändern diese Wahl nicht.
- „Kontostand“ zeigt die ganze Liste. „Aus“ blendet nur das Diagramm aus: Eine geöffnete Gruppe engt die Liste weiter ein, und ihr Pfad bleibt sichtbar.
- Die Kennzahlen über der Liste zählen wie bei einer Kategorie die geöffnete Gruppe.
- Wo Liste und Export einen laufenden Saldo zeigen (bei Konten, nicht bei einer Kategorie in der Seitenleiste), ist es in einem geöffneten Konto dessen eigener, nicht der der ganzen Auswahl. Kategorien und Empfänger ändern den Saldo nicht, wie jeder andere Filter.
- Beträge verschiedener Währungen werden nicht summiert (#569). Umbuchungen und andere neutrale Buchungen zählen auf keiner Seite, das ⓘ nennt ihre Zahl.
- Eine eigene Farbe haben die 16 größten Gruppen, die übrigen und „Ohne Kategorie“ sind grau. Die Farbe geht von der Gruppe selbst aus (`DepotColors`), nicht von ihrem Rang. Träfen sich zwei bei derselben, weicht eine aus. Deshalb kann sich eine Farbe ändern, wenn eine andere Gruppe zu den 16 größten kommt oder herausfällt.
- Empfänger und Konten sind `.personal`, Kategorien `.labels`, Tags `.tagNames` (auch am Anfang des Pfads), Beträge `.amounts`.
