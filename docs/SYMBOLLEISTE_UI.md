# Symbolleiste anpassen (macOS)

Die Symbolleiste des macOS-Hauptfensters lässt sich unter Darstellung › **Ansicht anpassen …** im Reiter **Symbolleiste** neu anordnen. Das erste eingeblendete Element steht ganz links. Änderungen sind sofort sichtbar und bleiben beim Ansichtswechsel und nach einem Neustart gespeichert.

## Aufbau

- Navigation, Diagramm, Ansichtsfilter (Buchungen), Umschalter in Depot, Vermögen und Belegen, Buchungsart-Filter, Aktionssymbole und Suche haben jeweils eine Zeile. Mit dem Häkchen lässt sich ein Eintrag ein- oder ausblenden. Ziehen oder die Pfeile verschieben ihn. Ausgeblendete Einträge behalten ihre Position.
- **Zwischenraum hinzufügen** fügt einen festen oder flexiblen Zwischenraum ein. Jeder Zwischenraum lässt sich einzeln verschieben und entfernen.
- **Auf Standard zurücksetzen …** ist für alle Reiter gleich ([Ansicht anpassen](ANSICHTEN_UI.md)).
- **Symbolleiste anzeigen** und Darstellung › **Symbolleiste ausblenden/einblenden** (⌥⌘T) steuern die ganze Leiste unabhängig von den Einträgen.

Der Seitenleisten-Schalter, der [Umschalter der Ansicht](ANSICHTEN_UI.md) und der Knopf **Ansicht anpassen** sitzen fest neben den Fenstertasten, in derselben Zeile wie die übrigen Elemente. Die Symbolleiste beginnt am mittleren Bereich.

Im Standard stehen flexible Zwischenräume auf beiden Seiten der Filter. Bei ausreichend Platz liegt die Mitte des Filterblocks in der Mitte der Symbolleiste. Wird es eng, gibt zuerst das Suchfeld Breite ab (bis hin zu einem Knopf). Reicht das nicht, werden die Segment-Umschalter zu Aufklappmenüs, danach wandern die Knöpfe in das Menü „Weitere Aktionen“. Die Leiste bleibt einzeilig, weil die Titelleiste nicht mitwächst (#4159). ⌘F setzt den Fokus in das Suchfeld oder öffnet die Suche unter der Symbolleiste, wenn dort kein Feld steht.

## Was wirkt, bleibt zu sehen

Ein ausgeblendetes Element erscheint an seinem Platz, solange es etwas bewirkt, und verschwindet danach wieder (`ControlsInEffect.swift`). Das gilt für gesetzte Filter der Kopfleiste, eine offene Analyse, den Ansichtsfilter außerhalb von „Alle Buchungen“, die Umschalter von Depot, Vermögen und Belegen außerhalb der ersten Ansicht, eine Suche und den Privatmodus. Wer nichts ausgeblendet hat, bemerkt davon nichts.

Ist die ganze Symbolleiste ausgeblendet, gilt das nur für die Suche: Ihr Feld steht dann über der Liste, solange ein Suchtext wirkt. Ansichtsfilter, Umschalter und Privatmodus zeigen sich erst mit der Leiste wieder.

Tags, Konten, Betrag und „Ohne Kategorie“ stehen im Menü **Filter** unter **Weitere Filter**, solange ihr eigener Knopf ausgeblendet ist. Ist auch **Filter** ausgeblendet, lassen sie sich erst nach dem Wiedereinblenden setzen; ein bereits gesetzter Filter bleibt auch dann zu sehen.

## Vor, Zurück und Diagramm

Beim Überfahren der Symbole mit der Maus erscheint der Funktionshinweis auch bei deaktivierten Schaltflächen.

**‹ ›** (Ansicht › „Zurück“ ⌘[ und „Vor“ ⌘], auf deutscher Tastatur setzt macOS die passenden Tasten ein) wechseln zwischen besuchten Ansichten: Einträge der Seitenleiste (Konten, Gruppen, Kategorien, „Neue Umsätze“, Geplant, Lastschriften, Abos, Belege, Vermögen), dazu die Reiter eines Depots und von „Vermögen“. Filter, Suche, Zeitraum und Scrollposition werden nicht gemerkt; nur ein Sprung aus einer Ausschüttung merkt sich deren Jahr und Monat. Ohne Ziel ist der Knopf deaktiviert. Ansichten, die es nicht mehr gibt (gelöschtes Konto, Kategorie oder Gruppe), werden übersprungen. Der Verlauf liegt nur im Speicher (höchstens 100 Schritte) und beginnt nach Sperren oder Tresorwechsel neu.

**Diagramm** blendet das Diagramm unter dem Kopfband samt Diagrammbedienelementen ein oder aus. Kopfband und Filter bleiben sichtbar. In Ansichten ohne Kopfdiagramm ist der Schalter ausgegraut (`KOPFBAND_UI.md`). Auf dem Mac entspricht er „Diagramm“ in [Ansicht anpassen](ANSICHTEN_UI.md).

Auf iPhone und iPad steht „Diagramm“ in der Leiste der Hauptspalte. Das iPhone behält das Zurück des Systems. Das iPad zeigt ‹ › zusätzlich ab einer Spaltenbreite von 520 pt (mal Schriftgröße), etwa im Querformat oder ohne Infospalte.

## Darstellung und Prüfung

- Symbole und Namen sind dieselben wie in der Symbolleiste. Das Fenster zeigt keine persönlichen Daten.
- Prüfen: `--demo-seed --demo-sheet customize:toolbar --screenshot <png> --screenshot-window customize`, auch mit `--text-size larger`.

Gestaltungsregeln stehen in [DESIGN.md](../DESIGN.md).

## Kopfleiste der Buchungsliste

Der Reiter **Kopfleiste** in **Ansicht anpassen** ordnet die Leiste über den Buchungen. Änderungen erscheinen sofort in der Buchungsliste. Unter **Schaltflächen** lassen sich die Elemente der unteren Zeile ein- und ausblenden und mit den Pfeilen sortieren. Das erste eingeblendete Element erscheint in der Kopfleiste ganz links. **Trennbalken hinzufügen** fügt einen eigenen Eintrag ein. Jeder Balken lässt sich einzeln verschieben oder entfernen. **Eingänge / Ausgänge** ist zu Beginn aus. Eingeschaltet ersetzt es den Buchungsart-Filter der Symbolleiste und die Buchungsart im Menü **Filter**, damit nichts doppelt steht. Die Symbole für Dokumente, Analyse, Kategoriesummen und **Aktualisieren** zeigen beim Überfahren mit der Maus ihre Beschriftung. **Aktualisieren** und **Konten › Ausgewähltes Konto abrufen** (⇧⌘R) rufen ausschließlich das ausgewählte Konto ab; ein Depot von Trade Republic bringt die Buchungen seines Verrechnungskontos mit. **Ausgewähltes Konto abrufen** steht auch in der Befehlspalette (⌘K), wenn das ausgewählte Konto den Abruf unterstützt. Ein Advanzia-Zugang mit genau einer zugeordneten Kreditkarte nutzt dafür seinen Kartenauthentifizierungsablauf. Sind mit ⌘/⇧-Klick mehrere Konten ausgewählt, heißt der Befehl **Ausgewählte Konten abrufen** und ruft jeden beteiligten Bankzugang einmal vollständig ab, auch über das Kontextmenü eines der Konten. Zugänge mit Browser-Anmeldung bleiben dabei wie beim Abruf einer Gruppe außen vor. Für andere Sammelansichten und Zugänge ohne Einzelabruf bleibt die Aktion deaktiviert. Nach einem Abrufwegwechsel steht der Einzelabruf wieder zur Verfügung, sobald ein vollständiger Abruf die Kontozuordnung übernommen hat. ⌘R ruft wie bisher alle Konten ab.

Unter **Kontoinformationen** lassen sich **Bankname**, **IBAN / Kontonummer**, **Kontoinhaber**, **Kontonotiz** und **Abrufzeit** einzeln ein- und ausblenden. Der Kontotitel bleibt sichtbar. Der Kontoinhaber erscheint auch im minimierten Kopf, sofern in den Kontoeinstellungen ein Name hinterlegt ist. Senkrechte Balken trennen die eingeblendeten Angaben in derselben Zeile. Bei weniger Platz entfallen die Angaben samt Trennbalken von rechts nach links. Über einen Rechtsklick auf Kontotitel, Bankname oder IBAN lässt sich die Bankverbindung kopieren. Die Uhr am Ende der Zeile zeigt Datum und Uhrzeit des letzten Einzel- oder Verbindungsabrufs, je nachdem, welcher neuer ist. Bei einem noch nie abgerufenen Online-Konto steht neben der Uhr „Noch nie“. **Bankname**, **IBAN / Kontonummer** (dort die Depotnummer) und **Kontoinhaber** gelten auch für Depots. Der Schalter **Abrufzeit** gilt auch für Depots, Gruppen, „Alle Konten“ und das Fenster der Menüleiste ([Regeln](KOPFBAND_UI.md#inhalt)). **Verfügbarer Kartenbetrag** lässt sich unabhängig vom Diagramm anzeigen. Die Position lässt sich zwischen **Im Kopfband** (Standard) und **Unter dem Kopfband** wählen. Die Anzeige verwendet den Betrag der Bank, sofern vorhanden. Einen aus Kreditrahmen und gebuchtem Saldo ermittelten Betrag kennzeichnet GiroCrab als berechnet.

Wenn die Suche eine Eingabe interpretiert hat, erscheint im Suchfeld die Aktion **Wörtlich suchen**. Sie behält die Eingabe bei und verwirft die Interpretation. Das **×** leert das Suchfeld. Ein weiterer Klick auf **Ungeprüft** hebt diesen Filter auf.

### iPhone und iPad

**Ansicht anpassen › Kopfleiste** (`ViewCustomizePage.swift`) blendet die Schaltflächen über den Buchungen ein und aus (#4126). Sortiert wird am Griff oder mit den VoiceOver-Aktionen **Nach oben** und **Nach unten**. Ab Werk sind alle sichtbar. Ein gesetzter Filter bleibt zu sehen, solange er wirkt: an seiner eigenen Schaltfläche, „Neu“ an **Filter**.

Ohne Menüleiste ist das Menü **Filter** der einzige Weg zu Ausgeblendetem. Es bleibt deshalb immer sichtbar und führt unter **Weitere Filter** auch Zeitraum, Kategoriesummen, Dokumente und Analyse auf, sofern sie auf der Seite etwas bewirken. „Ungeprüft“ entspricht dort **Status › Neu**. Die erkannte Suche und **Filter zurücksetzen** erscheinen von selbst und stehen nicht in der Liste. Trennbalken gibt es nicht.
