# Kategorien bearbeiten (GitHub #2596)

[Wie zählen meine Buchungen in den Auswertungen?](KATEGORIEROLLEN.md)
Die Anleitung erklärt die sechs Rollen, ihre Vererbung und wie du eine falsche Einordnung korrigierst.

Sheet **„Kategorien bearbeiten …“** (`CategoryManagerSheet` in `CategoryManager.swift`), gebaut wie „Kontogruppen
bearbeiten …“ (`GroupManagerSheet`). Änderungen gelten sofort, „Fertig“ schließt nur das Sheet.

## Erreichbar über
- Seitenleiste: Schaltfläche (Regler-Symbol) rechts im Kopf „Kategorien“,
- Menü Darstellung › „Kategorien bearbeiten …“,
- Befehlspalette › „Kategorien bearbeiten“,
- Demo/Screenshots: `--demo-seed --demo-settings categories`.

## Aufbau
- **macOS:** links die Liste (Baum, Unterkategorien eingerückt) mit Suchfeld oben und +/− darunter, rechts der
  Detaileditor. **iOS/iPadOS:** Liste mit Suche, ein Tipp schiebt den Detaileditor ein (wie bei den Gruppen); Löschen per Wischen.
- **Liste:** zeigt immer den ganzen Baum (nichts ist eingeklappt). Die Suche zeigt Treffer samt ihren übergeordneten
  Kategorien (`CategoryManagerList.rows`), also auch Kategorien tief in einem Zweig.
- **Ziehen (macOS):** Zeile auf den oberen/unteren Rand einer anderen Zeile legen = davor/danach (gleiche Ebene wie
  diese Zeile), in die Mitte = als letzte Unterkategorie hinein. Dieselben Regeln wie in der Seitenleiste (#977):
  nie in sich selbst oder in die eigenen Unterkategorien (`canDropCategory`), eine Unterkategorie ohne eigene
  Unterkategorien nimmt nichts „hinein“ (dann: danach). Während der Suche ist Ziehen aus, weil die Ablagestelle
  geraten wäre. Auf iOS ordnen „Nach oben/unten“ und „Übergeordnete Kategorie“ um.
- **Detaileditor:** Name (wirkt bei Return oder beim Verlassen des Feldes), Symbol & Farbe (derselbe
  `IconColorPopover` wie bei Gruppen), Übergeordnete Kategorie (ohne die Kategorie selbst und ihre Unterkategorien,
  `categoryMoveTargets`), Monatsbudget (leer = kein Budget; nur sichtbar, wenn Budgets angezeigt werden),
  Rolle in Auswertungen (Einträge vom Kern), Nach oben/unten, Duplizieren, Neue Unterkategorie, Löschen.
- **Neu angelegt (macOS):** Nach +, „Neue Unterkategorie“ und „Duplizieren“ steht der Fokus im Namen. Eine Kategorie, die
  der Abgleich bringt, wird nur ausgewählt; der Fokus bleibt, wo er ist.
- **Löschen** fragt wie die Seitenleiste nach (Unterkategorien und Regeln werden mit gelöscht, Buchungen bleiben).
- Die Kontextmenüs der Seitenleiste bleiben und rufen dieselben `AppModel`-Funktionen auf (`AppModel+Editing.swift`,
  `AppModel+CategoryDuplicate.swift`); Neuladen (`reloadCategories`, Rollen: Summen/Dashboard) geschieht dort.

## Datenschutz & Schrift
- Kategorienamen tragen `.sensitive(.labels)`, das Budget `.sensitive(.amounts)`; das Sheet wird mit
  `.capturableSheet` gezeigt und ist damit Teil von „Problem melden“.
- Text nutzt `.appFont`, Zeilenhöhe und Ablagezonen skalieren mit `textScale`.

## Andere Plattformen
Linux hat noch keinen gebündelten Kategorien-Editor. Android (`CategoryManagerDialog`) und Windows (Kategorien-Dialog
in `ui/main.slint`) haben bereits einen Kategorien-Dialog; Parität mit dem neuen Editor per Folge-Issue
(`girocrab-ui-parity`).
