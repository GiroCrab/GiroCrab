# App-Menü ⋯ (iPhone und iPad)

Das ⋯-Menü „Mehr“ enthält die Einträge der App und steht in jeder Navigationsleiste an derselben Stelle (#2094): in der Seitenleiste, in der Buchungsliste und in Vermögen, Belege & Postbox, Geplant, Lastschrifteinzug sowie Abos & Verträge.

## Einträge

| Eintrag | Aktion |
|---|---|
| Ausgeblendete Seite öffnen | nur in der Seitenleiste und nur, wenn dort die Zeile einer Seite fehlt: Untermenü mit diesen Seiten |
| Privatmodus | Schalter, wie unter macOS |
| Ansicht anpassen … | öffnet die Seite [Ansicht anpassen](ANSICHTEN_UI.md#iphone-und-ipad) als Blatt |
| Einstellungen | öffnet die Einstellungen als Blatt |
| Tresor sperren | nur mit eigenem Tresor |
| Zurück zum eigenen Tresor, Eigenes Konto anlegen, Demo-Daten-Vorschau starten | Wechsel zwischen Demo und eigenem Tresor, je nach Zustand |

In der Buchungsliste und im Vermögenskonto stehen darüber, durch eine Trennlinie abgesetzt, die Aktionen der Buchungen (Überweisen, Neue Buchung, Export, Drucken, Regeln). Sie gehören dort zur Ansicht und stehen nicht in den anderen Ansichten.

Auf dem iPad im Hochformat teilen sich Tabs und Knöpfe die Navigationsleiste. Unter 1000 pt Breite stehen „Überweisen“ und „Neue Buchung …“ deshalb nur im ⋯-Menü statt unter „Neu“, „Abrufen“ ebenso unter 800 pt oder neben dem Knopf „Informationen ausblenden“ (`toolbarActionSlots`). So bleibt „Mehr“ sichtbar und das System legt kein zweites ⋯-Menü („Weitere“) an.

Alle Einträge kommen aus einer Quelle (`AppMenuItems`), damit sie sich nicht auseinanderentwickeln.

## iPad

Die Menüleiste und die Tastatur bieten „Einstellungen …“ (⌘,), „Privatmodus“ (⇧⌘H) und „Tresor sperren“ (⌃⌘L), wie unter macOS. „Tresor sperren“ bleibt ohne eigenen Tresor sichtbar, ist dann aber deaktiviert.

## Seitenleiste

Das Symbol neben „Neue Gruppe“ (Ordner mit Zahnrad) öffnet „Gruppen bearbeiten“. Es ist nicht die Einstellungen-Schaltfläche und trägt deshalb kein reines Zahnrad.

## Darstellung und Prüfung

- Das Menü zeigt keine persönlichen Daten.
- Prüfen: `scripts/ui-nav-check.sh` (Test `SettingsReachabilityTests`), Anleitung im Kopf des Skripts.

Gestaltungsregeln stehen in [DESIGN.md](../DESIGN.md).
