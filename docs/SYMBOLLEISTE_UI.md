# Symbolleiste anpassen (macOS)

Die Symbolleiste des Hauptfensters zeigt den Ansichtsfilter und den Buchungsart-Filter in der Mitte und darum eine linke und eine rechte Gruppe von Symbolen. Die rechte Gruppe steht neben der Suche. GiroCrab speichert die Anordnung selbst (`ToolbarLayout`, #2049). Die Systemanpassung von macOS wird nicht verwendet.

## Aufbau

Ansicht › „Symbolleiste anpassen …“ öffnet ein Sheet über dem Hauptfenster. Es zeigt eine Liste, die der Symbolleiste entspricht. Jede Änderung gilt sofort und wird gespeichert.

Über der Liste stehen die Häkchen „Ansichtsfilter in der Mitte anzeigen“ und „Buchungsart-Filter in der Mitte anzeigen“ (Alle Umsätze | Eingänge | Ausgänge, #2558). Beide Filter stehen in der Leiste immer in der Mitte und sind deshalb keine Zeilen der Liste. Standardmäßig sind beide sichtbar. Der Buchungsart-Filter steht auch in der Kopfleiste der Buchungsliste.

| Zeile | Inhalt und Aktionen |
|---|---|
| Symbole | Häkchen, Symbol und Name wie in der Leiste. Ein Symbol ohne Häkchen bleibt an seiner Stelle in der Liste, erscheint aber nicht in der Leiste. Symbol und Name sind dann in der sekundären Textfarbe gesetzt (mindestens 4,5:1). |
| Flexibler Zwischenraum | Trennzeile ohne Häkchen. Symbole darüber stehen nach den Filtern in der Mitte, Symbole darunter neben der Suche. Sind beide Filter ausgeblendet, beginnen die Symbole am linken Rand. |

Jede Zeile lässt sich ziehen. Ohne Ziehen geht es über das Kontextmenü der Zeile: „Nach oben“, „Nach unten“ und bei Symbolen „Neben die Suche“ oder „Nach links“, je nach Seite. Was nichts bewirkt, ist deaktiviert. VoiceOver bietet dieselben Befehle als Aktionen der Zeile an.

Unter der Liste stehen ein Hinweis zum Sortieren, „Standard wiederherstellen“ (nur wenn etwas geändert ist) und „Fertig“ (Return). Die Höhe reicht für alle Zeilen ohne Scrollen.

Ausgeblendete Symbole stehen beim nächsten Öffnen am Ende der Liste.

Vor macOS 26 gibt es keinen flexiblen Zwischenraum in der Leiste. Die Liste zeigt dort keine Trennzeile und keinen Seitenwechsel, alle Symbole mit Häkchen bilden eine Gruppe.

Ansicht › „Symbolleiste ausblenden/einblenden“ (⌥⌘T) blendet die Leiste aus und ein. Der Zustand wird mit der Anordnung gespeichert und gilt auch nach einem Neustart. Bearbeiten im Sheet und „Standard wiederherstellen“ ändern ihn nicht.

## Vor, Zurück und Kopfbereich

Links in der Symbolleiste stehen ‹ › und daneben der Schalter „Kopfbereich“. Beide gehören nicht zur anpassbaren Anordnung: Sie haben feste Plätze und erscheinen nicht im Sheet. Mit „Symbolleiste ausblenden“ verschwinden sie mit der Leiste; Menü und Kurzbefehle bleiben.

**‹ ›** (Ansicht › „Zurück“ ⌘[ und „Vor“ ⌘], auf deutscher Tastatur setzt macOS die passenden Tasten ein) wechseln zwischen besuchten Ansichten: Einträge der Seitenleiste (Konten, Gruppen, Kategorien, „Neue Umsätze“, Geplant, Lastschriften, Abos, Belege, Vermögen), dazu die Reiter eines Depots und von „Vermögen“. Filter, Suche, Zeitraum und Scrollposition werden nicht gemerkt. Ohne Ziel ist der Knopf deaktiviert. Ansichten, die es nicht mehr gibt (gelöschtes Konto, Kategorie oder Gruppe), werden übersprungen. Der Verlauf liegt nur im Speicher (höchstens 100 Schritte) und beginnt nach Sperren oder Tresorwechsel neu.

**Kopfbereich** ist dieselbe Einstellung wie Ansicht › „Kopfbereich minimieren“: an zeigt den Kopfbereich ganz auf dem farbigen Kopfband, aus die einzeilige Fassung: Name und Wert in einer Zeile, ohne Kopfband auf dem neutralen Seitengrund (hell wie dunkel). Filterzeile und Analysekarten der Buchungsliste gehören nicht zum Band und sehen in beiden Stellungen gleich aus (`BUCHUNGSLISTE_UI.md`). Aktiv ist der Schalter nur, wo die Ansicht einen solchen Kopfbereich hat: Buchungsliste, Depot (nicht im Reiter „Ausschüttungen“) und Sachwerte.

Auf dem iPad stehen dieselben Knöpfe links in der Leiste der Hauptspalte, wenn diese Spalte mindestens 520 pt breit ist (mal Schriftgröße), etwa im Querformat oder ohne Infospalte; schmaler würden sie „Abrufen“ und „Mehr“ verdrängen. Das iPhone behält das Zurück des Systems.

## Darstellung und Prüfung

- Symbole und Namen sind dieselben wie in der Symbolleiste. Das Sheet zeigt keine persönlichen Daten.
- Prüfen: `--demo-seed --demo-sheet toolbar --screenshot <png>`, auch mit `--text-size larger`.

Gestaltungsregeln stehen in [DESIGN.md](../DESIGN.md).

## Kopfleiste der Buchungsliste

**Ansicht › Kopfleiste anpassen …** steht direkt unter **Symbolleiste anpassen …** und öffnet ein frei verschiebbares Fenster. Änderungen erscheinen sofort in der Buchungsliste. Unter **Schaltflächen** lassen sich die Elemente der unteren Zeile ein- und ausblenden und mit den Pfeilen sortieren. Das erste eingeblendete Element erscheint in der Kopfleiste ganz links. **Trennbalken hinzufügen** fügt einen eigenen Eintrag ein. Jeder Balken lässt sich einzeln verschieben oder entfernen. Die Symbole für Dokumente, Analyse, Kategoriesummen und **Aktualisieren** zeigen beim Überfahren mit der Maus ihre Beschriftung. **Aktualisieren** und **Konten › Ausgewähltes Konto abrufen** (⇧⌘R) rufen ausschließlich das ausgewählte Konto ab. **Ausgewähltes Konto abrufen** steht auch in der Befehlspalette (⌘K), wenn das ausgewählte Konto den Abruf unterstützt. Ein Advanzia-Zugang mit genau einer zugeordneten Kreditkarte nutzt dafür seinen Kartenauthentifizierungsablauf. Für Sammelansichten und Zugänge ohne Einzelabruf bleibt die Aktion deaktiviert. Nach einem Abrufwegwechsel steht der Einzelabruf wieder zur Verfügung, sobald ein vollständiger Abruf die Kontozuordnung übernommen hat. ⌘R ruft wie bisher alle Konten ab.

Unter **Kontoinformationen** lassen sich **Bankname**, **IBAN / Kontonummer**, **Kontoinhaber**, **Kontonotiz** und **Abrufzeit** einzeln ein- und ausblenden. Der Kontotitel bleibt sichtbar. Der Kontoinhaber erscheint auch im minimierten Kopf, sofern in den Kontoeinstellungen ein Name hinterlegt ist. Senkrechte Balken trennen die eingeblendeten Angaben in derselben Zeile. Bei weniger Platz entfallen die Angaben samt Trennbalken von rechts nach links. Über einen Rechtsklick auf Kontotitel, Bankname oder IBAN lässt sich die Bankverbindung kopieren. Die Uhr zeigt Datum und Uhrzeit des letzten Einzel- oder Verbindungsabrufs, je nachdem, welcher neuer ist. Bei einem noch nie abgerufenen Online-Konto steht neben der Uhr „Noch nie“. **Verfügbarer Kartenbetrag** lässt sich auch im minimierten Kopf anzeigen. Die Position lässt sich zwischen rechts beim Kontostand (Standard) und unter dem Kontostand wählen. Die Anzeige verwendet den Betrag der Bank, sofern vorhanden. Einen aus Kreditrahmen und gebuchtem Saldo ermittelten Betrag kennzeichnet GiroCrab als berechnet.

Wenn die Suche eine Eingabe interpretiert hat, erscheint im Suchfeld die Aktion **Wörtlich suchen**. Sie behält die Eingabe bei und verwirft die Interpretation. Das **×** leert das Suchfeld. Ein weiterer Klick auf **Ungeprüft** hebt diesen Filter auf.
