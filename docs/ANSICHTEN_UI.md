# Ansichten (macOS)

Die Mac-App hat zwei gespeicherte Ansichten. **Einfach** zeigt weniger Knöpfe und Bereiche, **Erweitert** ist der volle Umfang. Neue Installationen beginnen in „Einfach“, ebenso nach „App zurücksetzen“. Wer GiroCrab schon benutzt hat, auch nur mit Demo-Daten, behält nach dem Update die gewählte Ansicht und alle Einstellungen; wer noch keine gewählt hat, bleibt in „Erweitert“. Umschalten ändert nur, was zu sehen ist: Auswahl, Zeitraum, Filter und Daten bleiben gleich, also auch die Liste.

- Der Schalter in der Titelleiste (`ViewModeSwitch.swift`) steht über der Seitenleiste und nennt die aktive Ansicht. Ein Klick wechselt sofort, ohne Menü. Rechts daneben öffnet ein Knopf [Ansicht anpassen](#ansicht-anpassen). Beide bleiben bei ausgeblendeter Seiten- oder Symbolleiste stehen. Sie passen gerade in die schmalste Seitenleiste (240 pt mal Schriftgröße); breiter dürfen sie nicht werden.
- Umschalten geht auch über **Darstellung** (⌥⌘E), ⌘K und den Schalter oben in **Ansicht anpassen**. Menü und Schalter wechseln nicht, solange ein Dialog an einem Fenster hängt.
- Zu einer Ansicht gehört alles aus dem [Verzeichnis](#verzeichnis-viewoptionswift). Alles andere gilt für beide: Farben, Schriftgröße, Logos, Privatmodus und alles, was Listen oder Summen ändert, etwa „Archivierte Konten anzeigen“.
- **Einfach** beginnt so: Seitenleiste ohne Zahlungen, Dokumente und die Knöpfe bei „Konten“; Symbolleiste mit Navigation, Umschaltern, Überweisen, Abrufen, Informationen und Suche; Kopfleiste mit Zeitraum, Eingänge / Ausgänge und Filter, ohne Kontoinhaber; Buchungen kompakt mit mehr Abstand; Auswertungen und „Ausführliche Infospalte“ aus; „Kategorien“, „Zusammensetzung“ und die Tabelle der Ausschüttungen zugeklappt. Ausgeblendetes bleibt über Menüs und ⌘K erreichbar.
- Jede Ansicht merkt sich, ob diese drei Abschnitte und „Tags“ in der Seitenleiste auf- oder zugeklappt sind. Auf- und zugeklappt wird an der Überschrift, „Auf Standard zurücksetzen“ gilt auch dafür (Reiter **Seitenleiste** für „Kategorien“ und „Tags“, sonst **Buchungsliste**). Ist „Zusammensetzung“ zugeklappt, während ihr Filter wirkt, bleibt „Alle anzeigen“ stehen.
- In „Einfach“ klappt die gewählte Buchung einer kompakten Liste nicht auf, solange die Infospalte daneben steht. Bei „Neue Umsätze“ bieten Kopfleiste und Filtermenü nur Konten und Betrag an. Die übrigen Filter wirken dort nicht, und der Knopf des Menüs zeigt sie auch nicht als aktiv. „Ohne Kategorie“ endet in der Kopfleiste mit **✕**.
- Eine laufende Kontensuche behält beim Umschalten ihr Feld, bis sie leer ist.
- iPhone und iPad haben nur eine Ansicht.

## Ansicht anpassen

Was die aktive Ansicht zeigt, steht an einer Stelle: im Fenster **Ansicht anpassen** (`ViewCustomizeWindow.swift`), nach Bereichen in fünf festen Reitern. Das Fenster schwebt über dem Hauptfenster, jede Änderung ist dort sofort zu sehen.

| Reiter | Werte |
| --- | --- |
| Seitenleiste | Bereiche, „Konten anzeigen“, Dichte, „Archivierte Konten anzeigen“ |
| Symbolleiste | ein- oder ausgeblendet, Elemente, Reihenfolge ([Regeln](SYMBOLLEISTE_UI.md)) |
| Kopfleiste | Kontoinformationen, Elemente, Reihenfolge ([Regeln](SYMBOLLEISTE_UI.md#kopfleiste-der-buchungsliste)) |
| Buchungsliste | Diagramm, Auswertungen, Budgets; Buchungsdichte, „Mehr Abstand zwischen den Zeilen“, Kategorie in Buchungen, „Detailansicht bei Buchungsauswahl“, Saldo |
| Infospalte | ein- oder ausgeblendet, „Ausführliche Infospalte“, Abschnitte |

- Es öffnet über **Darstellung › Ansicht anpassen …**, den Knopf neben dem Schalter in der Titelleiste, einen Rechtsklick auf freie Flächen der Seitenleiste, auf die Symbolleiste oder die Kopfleiste, die Zeile oben in **Einstellungen › Darstellung** und ⌘K. Dort hat jede benannte Einstellung aus dem [Verzeichnis](#verzeichnis-viewoptionswift) einen Eintrag, etwa „Saldo anzeigen“, und führt zum richtigen Reiter. Die Häkchen der Seitenleiste und die Elemente von Symbol- und Kopfleiste stehen je hinter einem gemeinsamen Eintrag; „Archivierte Konten anzeigen“ hat keinen.
- Ohne genannten Bereich öffnet es in Buchungslisten beim Reiter **Buchungsliste**, sonst bei **Seitenleiste**.
- Reiter, die auf der geöffneten Seite nichts bewirken, sind blass. Ein Satz darin nennt den Grund oder das Wenige, was wirkt.
- Die Abschnitte der Infospalte ordnet man in der Infospalte selbst; **Abschnitte ordnen …** startet das für eine einzelne ausgewählte Buchung.

## Was wohin gehört

| Frage | Ort |
| --- | --- |
| Was wird gezeigt? | Ansicht anpassen |
| Wie sieht es aus (Farben, Schrift, Logos)? | Einstellungen › Darstellung |
| Was mache ich mit diesem Eintrag? | Rechtsklick |

Einen zweiten Ort haben nur Dinge, die man oft oder direkt am Objekt umschaltet: Symbolleiste (⌥⌘T) und Informationen (⌥⌘I) im Menü **Darstellung**, Diagramm und Informationen in der Symbolleiste, Gruppierung und Archiv neben „Konten“. Die Diagrammart wechselt man am Diagramm, „Transparenz reduzieren“ in den Einstellungen.

**Auf Standard zurücksetzen …** fragt, ob nur der offene Reiter oder alle auf ihren Anfang zurückgehen. Es gilt nur für die aktive Ansicht. Die andere, Auswahl, Filter, archivierte Konten, Farben und Schriftgröße bleiben. „Ausführliche Infospalte“ ist danach in „Erweitert“ an und in „Einfach“ aus. Ohne Zurücksetzen bleibt diese Einstellung, wie sie gespeichert ist.

### iPhone und iPad

Dort ist **Ansicht anpassen** eine Seite (`ViewCustomizePage.swift`) statt eines Fensters mit Reitern. Sie öffnet als Blatt über **⋯ › Ansicht anpassen …** und steht oben in **Einstellungen › Darstellung**.

| Abschnitt | Werte |
| --- | --- |
| Über der Liste | Diagramm, Auswertungen, Budgets |
| Kontokopf (eigene Seite) | Bankname, IBAN, Kontoinhaber, Abrufzeit, Kontonotiz |
| Kopfleiste (eigene Seite) | Schaltflächen über den Buchungen: ein- oder ausgeblendet, Reihenfolge ([Regeln](SYMBOLLEISTE_UI.md#iphone-und-ipad)) |
| In der Liste | Buchungsdichte, Kategorie in Buchungen, Saldo |
| Einzelne Buchung | „Ausführliche Buchungsdetails“ (auf dem Mac „Ausführliche Infospalte“) |
| Seitenleiste (eigene Seite) | Bereiche, „Konten anzeigen“, Dichte, „Archivierte Konten anzeigen“ |

Die Schlüssel sind dieselben wie auf dem Mac, die Werte gelten je Gerät. Der Knopf [Seitenleiste anpassen](EINSTELLUNGEN_UI.md#seitenleiste-auf-iphone-und-ipad) öffnet die Seite „Seitenleiste“ direkt. Schnell umschalten lassen sich weiter das Diagramm in der Navigationsleiste sowie Kontenansicht und archivierte Konten an der Überschrift „Konten“. Zwei Ansichten und eine anpassbare Symbolleiste gibt es dort nicht. Prüfen: `--demo-seed --demo-sheet customize`.

## Verzeichnis (`ViewOption.swift`)

Je Option ein Eintrag: Speicherschlüssel, Reiter, Seiten, auf denen sie wirkt, Name und Vorgabe. Zugeklappte Abschnitte haben keinen Namen und damit keinen Eintrag in ⌘K. Daraus entstehen die blassen Reiter, das Zurücksetzen und die Einträge in ⌘K. Eine neue Einstellung, die nur die Anzeige betrifft, kommt dort hinein und als Zeile in ihren Reiter. Hält die App ihren Wert im Speicher, liest `AppModel.reloadViewSet()` ihn neu. Die Bildschirme lesen ihren Wert wie gewohnt selbst; `ViewOptionTests` vergleicht ihre Vorgaben mit dem Verzeichnis.

Weicht „Einfach“ ab, steht die Vorgabe in `simple`. Für das Verzeichnis gilt die Vorlage einer Ansicht (`ViewMode.template`), nicht die Ansicht selbst. Den Namen einer Ansicht liefert nur `ViewMode.title`, Sätze setzen ihn ein.

## Speichern (`ViewMode.swift`)

Die gewohnten Schlüssel enthalten immer die aktive Ansicht. Beim Umschalten sichert `ViewSets` ihre Werte unter dem Namen der Ansicht (`view.sets`) und schreibt die der anderen hinein; `view.active` nennt die aktive. Eine ältere App-Version zeigt damit die zuletzt aktive Ansicht. Fehlt in einem gespeicherten Satz `view.sections`, stammt er aus der Zeit, als beide Ansichten die Klappzustände teilten. Beim ersten Umschalten auf ihn bleibt der zuletzt sichtbare Klappzustand stehen, erst danach merkt sich jede Ansicht ihren eigenen. `view.switchingTo` steht nur während des Wechsels, damit der nächste Start einen abgebrochenen Wechsel zu Ende führt.

Als neu gilt, wer weder gespeicherte App-Einstellungen noch einen Tresor hat (`ViewSets.isNewInstallation`). Geprüft wird das beim Start, bevor die App etwas schreibt: Jeder Start hinterlässt Einstellungen, also ist nur der erste neu.

Prüfen: `--demo-seed --demo-sheet customize:<sidebar|toolbar|header|list|inspector> --screenshot <png> --screenshot-window customize`, auch mit `--text-size larger`. `--demo-view-mode simple|advanced` startet in dieser Ansicht, `--demo-new-user` wie eine neue Installation.
