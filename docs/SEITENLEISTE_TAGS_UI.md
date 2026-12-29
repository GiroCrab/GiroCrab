# Tags in der Seitenleiste

Der Abschnitt „Tags“ steht unter den Kategorien (`TagsHeader` und `SidebarTagRow` in `SidebarView.swift`). Er zeigt jeden Tag mit seiner Farbe, seinem Namen und der Summe seiner Buchungen. Ein Klick öffnet die Buchungen.

- Er erscheint, sobald es Tags gibt, und ist anfangs zugeklappt. In [Ansicht anpassen](ANSICHTEN_UI.md#ansicht-anpassen) lässt er sich ausblenden.
- Die Reihenfolge ist die aus „Tags verwalten“. Das Fenster öffnet der Knopf im Kopf des Abschnitts oder das Kontextmenü eines Tags.
- **Summe:** dieselben Filter und derselbe Zeitraum wie bei den Kategorien ohne eigene Filter. Eine Buchung mit zwei Tags zählt bei beiden. Von einer aufgeteilten Buchung zählen nur die Teile mit dem Tag. Es zählen nur Beträge in der Hauptwährung wie im Tag-Filter. Die Summen liest `TagSumsLoader` im Hintergrund, und nur, solange der Abschnitt offen oder ein Tag gewählt ist.
- **Buchungen eines Tags:** Es gelten die gemeinsamen Filter der Kategorien, eigene Filter zum Anheften gibt es nicht. „Summe im Zeitraum“ im Kopfband ist die Summe neben dem Namen. Sie entfällt, wenn der Tag-Filter die Liste weiter einengt.
- **Tag-Filter über der Liste:** Er bleibt und engt die Liste eines Tags weiter ein, auf Buchungen, die alle angehakten Tags tragen.
- Das Saldo-Diagramm entfällt, weil es nicht zu den Buchungen des Tags gehörte.
- Tag-Namen sind so vertraulich wie überall (`.sensitive(.tagNames)`), auch als Titel im Kopfband.
