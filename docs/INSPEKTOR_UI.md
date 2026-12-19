# Buchungsinspektor

Der Inspektor zeigt die Details der ausgewählten Buchung. Auf dem Mac und in breiten iOS-Fenstern steht er rechts neben der Buchungsliste. In schmalen iOS-Fenstern öffnet er sich als Sheet mit Buchungstitel und „Fertig“. Bei Bedienungshilfen-Schriftgrößen öffnet sich das Sheet in voller Höhe.

## Aufbau

Im macOS-Standardlayout folgen auf den Buchungskopf die kompakte Händler-Historie, Tags und das Kategorieraster. Lange Buchungstexte lassen sich im Buchungskopf scrollen. Der Kategorievorschlag steht direkt unter der Auswahl. Kennzahlen zum einzelnen Konto und Wertpapierangaben stehen bei Bedarf unter dem Kategorieabschnitt. In einer selbst angepassten Reihenfolge enthält die Händler-Historie alle Details.

| Abschnitt | Inhalt und Aktionen |
|---|---|
| Buchung | Händler, Konto, Zahlungsart, Gegenkonto, Betrag, Datum und Verwendungszweck. Der Stift neben dem Händlernamen öffnet den Editor für Gegenpartei und Verwendungszweck. „Geprüft“ ändert den Prüfstatus. |
| Notiz | Freitext zur Buchung. Das Feld speichert beim Verlassen den Entwurf für die Buchung, in der er begonnen wurde. |
| Tags | Zugewiesene Tags, Eingabefeld und Vorschläge zum Hinzufügen. |
| Gehalt / Rente | Einordnung von Zuflüssen als Gehalt oder Rente. |
| Wiederkehrend | Erkannte Serie oder Aktion zum Markieren der Buchung als wiederkehrend. |
| Kategorie | Aktuelle Kategorie als Zeile mit Symbol, Vorschlag aus der Historie, Suchfeld mit Trefferliste (Symbol, Name, übergeordneter Zweig; höchstens 8 Treffer), hinter „Alle Kategorien“ das Raster bis zur Unterkategorie, Splitbuchung und Regel. Ein Treffer mit Unterkategorien klappt das Raster an seinem Zweig auf. Auf dem Mac öffnen `C` und `R` aus der Buchungsliste die Kategorieauswahl und den Regeleditor. |
| Belege & Abrechnungen | Verknüpfte Dokumente und Aktionen zur Zuordnung. |
| Händler-Historie | Anzahl, Beträge und Zeitraum bisheriger Buchungen beim Händler. |
| SEPA & Bank-Rohdaten | Aufklappbare Originalangaben der Bank. |

Mit „Anpassen“ lassen sich Abschnitte verschieben, aus- und einblenden und auf die Standardreihenfolge zurücksetzen. Die Einstellung gilt pro Gerät. Bei Mehrfachauswahl zeigt der Inspektor Anzahl, Summen je Währung und Sammelaktionen.

Auf dem Mac öffnet ein Klick auf die Kategorie in der Buchungszeile eine scrollbare Liste mit Haupt- und Unterkategorien. Gehört die angeklickte Buchung zur Mehrfachauswahl, gilt die Änderung für alle ausgewählten Buchungen. „Ohne Kategorie“ entfernt die Zuordnung. In der Kompaktansicht öffnet der Klick auf die Kategorie die Auswahl und lässt die Zeilendetails in ihrem aktuellen Zustand.

## Darstellung und Prüfung

- Jeder Abschnitt steht in einer abgerundeten Gruppe (`.inspectorGroup()`, `InspectorGroups.swift`): auf dem Mac wie in den Systemeinstellungen auf einer leicht abgedunkelten Grundfläche, auf iPhone und iPad mit den Farben gruppierter Listen. Im Anpassen-Modus bleiben die Abschnitte flach, damit sie nicht doppelt gerahmt sind. Hervorhebungen kennzeichnen eine Auswahl oder einen Vorschlag.
- Der Buchungskopf zeigt Händler, Betrag, Datum und Flussart. Konto, Zahlungsart, Gegenkonto und Verwendungszweck stehen darunter als Label/Wert-Zeilen. „Geprüft“ ist ein Schalter, „Aufteilen …“ und „Regel erstellen“ behalten ihre Symbole. Auf dem Mac haben Kopf und Zeilen eine feste Höhe (300 pt × Schriftfaktor) und scrollen bei langen Texten darin, damit die Abschnitte darunter beim Wechsel der Buchung nicht springen; „Geprüft“ und die Aktionen stehen darunter.
- Händler-Historie (Buchungen, Summe, Ø Betrag, Zeitraum, Anlage, ISIN, WKN) und aufgeklappte Rohdaten stehen wie der Buchungskopf als Label/Wert-Zeilen (`InspectorValueRow`); lange Rohtexte stehen unter ihrem Label. Mehrere Belege trennt eine Haarlinie. Das Notizfeld hat eine eigene, etwas abgesetzte Fläche, damit es sich von der Gruppe abhebt.
- IBANs sind gleichbreit gesetzt. Bei einem eigenen Gegenkonto bleibt dessen Name proportional gesetzt.
- Händlername, Kontoname, IBAN, Zweck, Notiz und Beträge sind sensibel. Auch der Sheet-Titel wird bei der Schwärzung berücksichtigt.
- Änderungen mit Demo-Daten auf dem Mac und iPhone prüfen. Dazu gehören Hell- und Dunkelmodus, ein schmales Fenster, große Schrift und „Problem melden“ mit Schwärzung.

Gestaltungsregeln stehen in [DESIGN.md](../DESIGN.md). Offene Befunde und Prüfschritte stehen im [UI-Audit des Buchungsinspektors](ui-audits/buchungen.md#buchungsinspektor).
