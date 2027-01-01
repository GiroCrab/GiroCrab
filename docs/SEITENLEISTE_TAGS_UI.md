# Tags in der Seitenleiste

Der Abschnitt „Tags“ steht unter den Kategorien (`TagsHeader` und `SidebarTagRow` in `SidebarView.swift`). Er zeigt jeden Tag mit seiner Farbe, seinem Namen und der Summe seiner Buchungen. Ein Klick öffnet die Buchungen.

- Er erscheint, sobald es Tags gibt, und ist anfangs zugeklappt. In [Ansicht anpassen](ANSICHTEN_UI.md#ansicht-anpassen) lässt er sich ausblenden.
- Es gibt ihn vorerst nur auf dem Mac. Auf iPhone und iPad bleibt der Tag-Filter über der Liste.
- Die Reihenfolge ist die aus „Tags verwalten“. Das Fenster öffnet der Knopf im Kopf des Abschnitts oder das Kontextmenü eines Tags.
- **Summe:** derselbe Zeitraum und dieselben Filter wie bei den Kategorien ohne eigene Filter, mit zwei Unterschieden: Sie folgt auch der Sicht („Alltag & Konsum“, „Sparpläne & Investitionen“), und der Tag-Filter ändert sie nicht. Eine Buchung mit zwei Tags zählt bei beiden. Von einer aufgeteilten Buchung zählen nur die Teile mit dem Tag. Die Summen liest `TagSumsLoader` im Hintergrund, und nur, solange der Abschnitt offen ist.
- **Andere Währungen** (Tags und Kategorien, `SidebarSumRow`): Sie zählen nicht mit (#569). Die Summe bleibt am rechten Rand, und die Zeile ist so hoch wie mit der Summe allein, auch wenn die Beträge erst später geladen sind. Die Reihenfolge ist immer die der Währungskürzel (CHF, GBP, USD).
  - **Summe neben dem Namen:** Die anderen Währungen stehen davor. Eine: „−35,60 $ · −64,10 €“, bei wenig Platz „$ · −64,10 €“. Zwei: „£ $ · −842,30 €“. Ab drei: die ersten beiden und Auslassungspunkte, „CHF £ … · −842,30 €“. Erst danach wird der Name gekürzt, nie die Summe.
  - **Summe unter dem Namen** (großzügige Darstellung): Die anderen Währungen stehen links in der Zeile der Summe, genau unter dem Anfang des Namens, mit Abstand statt Punkt. Reicht der Platz nicht für alle Beträge, stehen dort die Symbole, zuletzt nur die ersten beiden und Auslassungspunkte.
  - **Ohne Summe in der Hauptwährung** stehen die anderen Währungen allein: neben dem Namen am rechten Rand, unter dem Namen links.
  - Tooltip und VoiceOver nennen immer alle Beträge.
  - Auf iPhone und iPad gibt es keinen Tooltip, dort stehen sie bei den Kategorien als „Zusätzlich: …“ unter der Summe.
- **Buchungen eines Tags:** Es gelten die gemeinsamen Filter der Kategorien, eigene Filter zum Anheften gibt es nicht. „Summe im Zeitraum“ im Kopfband ist die der Liste (`BookingPage.net_cents`): ohne Suche und Tag-Filter dieselbe wie neben dem Namen. Das gilt auch in „Sparpläne & Investitionen“: Die monatliche Summe und das Dashboard aller Sparpläne entfallen bei einem Tag.
- **Tag abnehmen:** Die Buchung verlässt die Liste, bleibt aber im Infobereich, damit man ihr gleich einen anderen Tag geben kann. Eine andere Buchung wird nicht von selbst ausgewählt, sonst könnte sie als geprüft markiert werden. Wird der Tag mit einem anderen zusammengeführt, zeigt die Liste diesen.
- **Tag-Filter über der Liste:** Er bleibt und engt die Liste eines Tags weiter ein, auf Buchungen, die alle angehakten Tags tragen. Mit „Ohne Tag“ ist sie leer.
- **Diagramm:** Das Saldo-Diagramm entfällt, weil es nicht zu den Buchungen des Tags gehörte. Zur Wahl stehen „Gruppen“ und „Aus“ ([Gruppieren](GRUPPIEREN_UI.md)). Die Gruppen teilen nur die Buchungen des Tags, nach Kategorie, Empfänger oder Konto. In einer geöffneten Gruppe steht im Kopfband keine Summe, denn der Titel nennt weiter den ganzen Tag. Die Summe in der Seitenleiste ändert sie nicht. Wird der Tag gelöscht oder mit einem anderen zusammengeführt, schließt sich die Gruppe.
- Tag-Namen sind so vertraulich wie überall (`.sensitive(.tagNames)`), auch als Titel im Kopfband.
