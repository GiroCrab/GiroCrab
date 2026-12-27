# Ansicht anpassen (macOS)

Was das Hauptfenster zeigt, steht an einer Stelle: im Fenster **Ansicht anpassen** (`ViewCustomizeWindow.swift`), nach Bereichen in fünf festen Reitern. Das Fenster schwebt über dem Hauptfenster, jede Änderung ist dort sofort zu sehen.

| Reiter | Werte |
| --- | --- |
| Seitenleiste | Bereiche, „Konten anzeigen“, Dichte, „Archivierte Konten anzeigen“ |
| Symbolleiste | ein- oder ausgeblendet, Elemente, Reihenfolge ([Regeln](SYMBOLLEISTE_UI.md)) |
| Kopfleiste | Kontoinformationen, Elemente, Reihenfolge ([Regeln](SYMBOLLEISTE_UI.md#kopfleiste-der-buchungsliste)) |
| Buchungsliste | Diagramm, Auswertungen, Budgets; Buchungsdichte, „Mehr Abstand zwischen den Zeilen“, Kategorie in Buchungen, Saldo |
| Infospalte | ein- oder ausgeblendet, „Ausführliche Infospalte“, Abschnitte |

- Es öffnet über **Darstellung › Ansicht anpassen …**, den Knopf neben „+“ in der Fußzeile der Seitenleiste, einen Rechtsklick auf freie Flächen der Seitenleiste, auf die Symbolleiste oder die Kopfleiste, die Zeile oben in **Einstellungen › Darstellung** und ⌘K. Dort hat jede Einstellung aus dem [Verzeichnis](#verzeichnis-viewoptionswift) einen Eintrag, etwa „Saldo anzeigen“, und führt zum richtigen Reiter. Die Häkchen der Seitenleiste und die Elemente von Symbol- und Kopfleiste stehen je hinter einem gemeinsamen Eintrag; „Archivierte Konten anzeigen“ hat keinen.
- Ohne genannten Bereich öffnet es in Buchungslisten beim Reiter **Buchungsliste**, sonst bei **Seitenleiste**.
- Reiter, die auf der geöffneten Seite nichts bewirken, sind blass. Ein Satz darin nennt den Grund oder das Wenige, was wirkt.
- Die Abschnitte der Infospalte ordnet man in der Infospalte selbst; **Abschnitte ordnen …** startet das für eine einzelne ausgewählte Buchung.

## Was wohin gehört

| Frage | Ort |
| --- | --- |
| Was wird gezeigt? | Ansicht anpassen |
| Wie sieht es aus (Farben, Schrift, Logos)? | Einstellungen › Darstellung |
| Was mache ich mit diesem Eintrag? | Rechtsklick |

Einen zweiten Ort haben nur Dinge, die man oft oder direkt am Objekt umschaltet: Symbolleiste (⌥⌘T) und Informationen (⌥⌘I) im Menü **Darstellung**, Diagramm und Informationen in der Symbolleiste, „Ausführliche Infospalte“ im Kopf der Infospalte, Gruppierung und Archiv neben „Konten“. Die Diagrammart wechselt man am Diagramm, „Transparenz reduzieren“ in den Einstellungen.

**Auf Standard zurücksetzen …** fragt, ob nur der offene Reiter oder alle auf ihren Anfang zurückgehen. Auswahl, Filter, archivierte Konten, Farben und Schriftgröße bleiben. „Ausführliche Infospalte“ geht dabei aus, wie bei einer neuen Installation. Ohne Zurücksetzen behält jeder seine Einstellung.

iPhone und iPad haben das Fenster nicht. Dort stehen die Werte in den Einstellungen und im Menü [Seitenleiste anpassen](EINSTELLUNGEN_UI.md#seitenleiste-auf-iphone-und-ipad).

## Verzeichnis (`ViewOption.swift`)

Je Option ein Eintrag: Speicherschlüssel, Reiter, Seiten, auf denen sie wirkt, Name und Vorgabe. Daraus entstehen die blassen Reiter, das Zurücksetzen und die Einträge in ⌘K. Eine neue Einstellung, die nur die Anzeige betrifft, kommt dort hinein und als Zeile in ihren Reiter. Hält die App ihren Wert im Speicher, liest `AppModel.restoreViewStandard()` ihn neu. Die Bildschirme lesen ihren Wert wie gewohnt selbst; `ViewOptionTests` vergleicht ihre Vorgaben mit dem Verzeichnis.

Prüfen: `--demo-seed --demo-sheet customize:<sidebar|toolbar|header|list|inspector> --screenshot <png> --screenshot-window customize`, auch mit `--text-size larger`.
