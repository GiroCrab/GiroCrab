# Einstellungen

## Reiter auf Mac, iPhone und iPad

| Reiter | Einstellungen |
| --- | --- |
| Allgemein | Sprache, Buchungsverhalten, Auswertungen und Überweisungen. Auf dem Mac stehen hier auch Dock und Menüleiste, auf iPhone und iPad die Projektmitteilungen. |
| Darstellung | Zugang zu [Ansicht anpassen](ANSICHTEN_UI.md), Erscheinungsbild, Saldoverlauf, Logos und Privatmodus. |
| Banken | Bankzugänge, Zeitraum für den ersten Abruf und FinTS-Registrierung. |
| Händler | Händlererkennung und die Regeln für eigene und eingebaute Händler. |
| Sicherheit | Tresor, Sicherung und Synchronisierung. |
| Dokumente (Mac) | Kopien vorhandener Belege, Kontoauszüge und Postbox-Dokumente in einem Ordner sichern. |
| Analyse (Mac) | Zugriff lokaler Programme auf ausgewählte Daten einrichten. |
| Updates (Mac) | Projektmitteilungen und, wenn in der App-Version verfügbar, die Suche nach Software-Updates. |

Das Info-Symbol steht direkt hinter dem Namen der Einstellung. Auf dem Mac erscheint die Erklärung beim Darüberfahren. Per Tastatur oder Klick lässt sich der Hinweis öffnen, auf iPhone und iPad per Antippen. Warnungen und Fehlermeldungen stehen weiterhin direkt bei der betroffenen Einstellung.

## Analyse unter Windows

Im Dialog **Import, Export & Einstellungen** steuern Sie unter **Analyse**, welche Daten lokale Programme aus Ihrem entsperrten Tresor abrufen dürfen. Der Zugriff ist zunächst aus. In der Demo ist er gesperrt. Der Privatmodus blendet die Freigaben aus, lässt den Zugriff aber unverändert.

1. Schalten Sie den lokalen Zugriff ein. Wählen Sie Konten und zusätzliche Felder aus. Kategorien sind auch ohne freigegebenes Konto sichtbar. Neue Konten bleiben privat.
2. Erlauben Sie Änderungen nur bei Bedarf. Für Kategorien und Tags, Aufteilungen und das Anlegen von Regeln gibt es getrennte Schalter. Regeln benötigen die IBAN-Freigabe. Zahlungen sind ausgeschlossen.
3. Erzeugen Sie einen Schlüssel und kopieren Sie ihn vor dem Verlassen des Reiters. Wenn `girocrab-mcp.exe` neben der App liegt, können Sie auch die MCP-Konfiguration kopieren. Sie enthält den neuen Schlüssel im Klartext und später nur einen Platzhalter. Ein externes Programm kann die freigegebenen Daten an Cloud-Dienste senden.
4. **Verbindung testen** prüft die lokale Schnittstelle und, solange der neue Schlüssel vorliegt, auch den Schlüssel.

Beim Sperren des Tresors endet der Zugriff bis zum nächsten Entsperren. **Widerrufen** macht den Schlüssel ungültig. Schalten Sie den Zugriff vor einer Wiederherstellung aus. Beim erneuten Einschalten müssen Sie Konten und Schreibrechte neu freigeben und einen neuen Schlüssel erzeugen.

## Dock & Menüleiste auf dem Mac

Unter **Einstellungen › Allgemein › Dock & Menüleiste** lassen sich die beiden Schalter unabhängig setzen.

| Dock-Symbol behalten | Konten in der Menüleiste anzeigen | Nach Schließen des Fensters |
| --- | --- | --- |
| Aus | Aus | GiroCrab wird beendet. |
| Aus | An | GiroCrab läuft über das Menüleistensymbol weiter. Das Dock-Symbol verschwindet. |
| An | Aus | GiroCrab bleibt im Dock. Ein Klick auf das Dock-Symbol öffnet das Fenster wieder. |
| An | An | GiroCrab bleibt im Dock und in der Menüleiste. |

Über **Rechtsklick auf das Menüleistensymbol › GiroCrab beenden** lässt sich GiroCrab auch bei geschlossenem Fenster beenden.

## Seitenleiste auf dem Mac

Was die Seitenleiste zeigt, steht im Fenster [Ansicht anpassen](ANSICHTEN_UI.md) im Reiter **Seitenleiste** (`SidebarParts.swift`): sieben Häkchen, die Kontenansicht, die Dichte (Kompakt oder Großzügig) und „Archivierte Konten anzeigen“. In „Erweitert“ sind zu Beginn alle Häkchen an, in „Einfach“ fehlen Zahlungen, Dokumente und die Knöpfe bei „Konten“. Die Konten selbst bleiben immer sichtbar.

| Häkchen | Blendet aus |
| --- | --- |
| Neue Umsätze | „Neue Umsätze“ samt Zähler. Die Zähler an den Konten und am Dock-Symbol bleiben. |
| Vermögen | „Vermögen“ |
| Knöpfe und Suche bei „Konten“ | Kontenansicht, Archiv, „Neue Gruppe“, „Gruppen bearbeiten“ und das Suchfeld |
| Zahlungen | „Geplant“, „Lastschrifteinzug“, „Abos & Verträge“ |
| Dokumente | „Belege & Postbox“ |
| Kategorien | „Ohne Kategorie“ und alle Kategorien |
| Tags | Die [Tags](SEITENLEISTE_TAGS_UI.md) samt Überschrift |

Ein Rechtsklick auf freie Fläche, Überschriften, Fußzeile und Zeilen ohne eigenes Menü („Vermögen“, „Geplant“, „Lastschrifteinzug“, „Abos & Verträge“) bietet **Ansicht anpassen …** an und öffnet denselben Reiter.

Ausblenden ändert nur die Seitenleiste: Auswahl und Filter bleiben, ein eingegebener Suchtext wird geleert. Die Seiten bleiben über die Befehlspalette (⌘K) erreichbar. GiroCrab startet immer mit „Alle Konten“.

### Seitenleiste auf iPhone und iPad

Auf iPhone und iPad sitzt der Knopf **Seitenleiste anpassen** rechts in der Fußzeile. Er öffnet [Ansicht anpassen](ANSICHTEN_UI.md#iphone-und-ipad) › **Seitenleiste** mit denselben Schaltern außer „Tags“, der Kontenansicht, der Dichte und, sobald es archivierte Konten gibt, „Archivierte Konten anzeigen“. War die Seitenleiste als Blatt offen, steht sie nach „Fertig“ wieder da. Fehlt die Zeile einer Seite, bietet das Menü ⋯ der Seitenleiste **Ausgeblendete Seite öffnen** an, denn dort gibt es keine Befehlspalette. Die Reiter im Hochformat bleiben unverändert. Die Auswahl gilt je Gerät und wird nicht abgeglichen.

## Bankabruf und Dokumente

**Banken › Erster Abruf** bestimmt, wie weit GiroCrab beim ersten Abruf eines neuen Bankzugangs zurückgeht. Die Bank kann den Zeitraum begrenzen.

Den gesonderten Schalter **Kontoauszüge automatisch beim Sync abrufen** findet man bei unterstützten Konten unter **Konto auswählen › Dokumente**. Dafür muss im Bankzugang **Dokumente abrufen** aktiviert sein. Die Einstellungen unter **Dokumente** betreffen den Ordner für lokale Kopien. Die Kopien sind unverschlüsselt, auch in iCloud Drive.

## Demo-Aufnahmen

Die beiden Vergleiche zeigen den unveränderten Hauptbranch und den überarbeiteten Entwurf mit Demo-Daten. Beide Aufnahmen öffnen **Allgemein**.

- [Reiterleiste vorher und nachher](screenshots/settings-tabs-before-after.png)
- [Allgemein vorher und nachher](screenshots/settings-general-before-after.png)
