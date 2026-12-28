# Buchungsinspektor

Der Inspektor zeigt die Details der ausgewählten Buchung. Auf dem Mac und in breiten iOS-Fenstern steht er rechts neben der Buchungsliste. In schmalen iOS-Fenstern öffnet er sich als Sheet mit Buchungstitel und „Fertig“. Bei Bedienungshilfen-Schriftgrößen öffnet sich das Sheet in voller Höhe.

## Aufbau

Im macOS-Standardlayout folgen auf den Buchungskopf die kompakte Händler-Historie, Tags und das Kategorieraster. Bei langen Buchungstexten wächst der Buchungskopf und die Infospalte scrollt als Ganzes. Der Kategorievorschlag steht direkt unter der Auswahl. Kennzahlen zum einzelnen Konto und Wertpapierangaben stehen bei Bedarf unter dem Kategorieabschnitt. In einer selbst angepassten Reihenfolge enthält die Händler-Historie alle Details.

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

Bei einer gebuchten Advanzia-Zahlung kann der Inspektor „Angaben aus Vormerkung übernehmen …“ anzeigen. Die Aktion verlangt eine Bestätigung und ist nur für eine passende, zuvor ausgeblendete Vormerkung verfügbar.

Der Detailgrad hat zwei Stufen. Auf iPhone und iPad schreiben ein kleiner Schiebeschalter ohne Text links in der Leiste am Kopf des Inspektors (aus = Einfach, an = Erweitert; Tooltip und Bedienungshilfe „Detailgrad“) und „Detailgrad“ in Einstellungen › Allgemein in dieselbe Einstellung. Auf dem Mac heißt sie „Ausführliche Infospalte“ und steht nur in [Ansicht anpassen](ANSICHTEN_UI.md) › Infospalte. Die Leiste mit „Anpassen“ steht dort nur über der ausführlichen Infospalte, über der kurzen bleibt kein Platz frei. „Erweitert“ zeigt alle Abschnitte und „Anpassen“. „Einfach“ (`InspectorSimple.swift`) zeigt den Kopf mit Händler, Betrag, Datum · Konto und Verwendungszweck, darunter „Aufteilen …“ und „Regel erstellen“, dann einzeilige Label/Wert-Zeilen: „Geprüft“ als Schalter, Kategorie, Tags, Wiederkehrend, Belege, „Bei <Händler> bisher“ und Bankdaten. Ein Klick klappt die Zeile mit ihrem Abschnitt darunter auf; die Notiz steht am Ende. Der Stift am Händlernamen öffnet die Textkorrektur. „Belege“ zeigt höchstens drei Dateinamen als Links (weitere als „+ n weitere“); ein Klick öffnet die Datei in der Vorschau des Systems, ohne eingebettete Vorschau. Hinzufügen und Löschen gibt es nur in „Erweitert“. Nur bei geteilten Buchungen kommt die Zeile „Aufgeteilt in n Teile“ dazu, nur bei Amazon-Bestellungen die Zeile „Artikel“. Erstattungen, Gehalt / Rente und die Anpassung gibt es nur in „Erweitert“. Fehlt ein gespeicherter Detailgrad, legt ihn der Start einmalig fest (`InspectorDetail.migrate`): „Einfach“ ohne, „Erweitert“ mit vorhandenem Tresor. Auf dem Mac gehört der Detailgrad außerdem zur [Ansicht](ANSICHTEN_UI.md), die ihre eigene Vorgabe mitbringt: Die Ansicht „Einfach“ beginnt mit der kurzen, „Erweitert“ mit der ausführlichen Infospalte. Danach lässt er sich in jeder Ansicht für sich ändern. Zum Prüfen: `--demo-inspector-detail simple|advanced`. Anregung für die Zeilen: Entwurf „Version 2 der Mac-Oberfläche“ von Justus1994 (Diskussion #1866, Punkt 8); Umsetzung eigenständig.

Mit „Anpassen“ lassen sich Abschnitte verschieben, aus- und einblenden und auf die Standardreihenfolge zurücksetzen. Die Einstellung gilt pro Gerät. Bei Mehrfachauswahl zeigt der Inspektor Anzahl, Summen je Währung und Sammelaktionen.

Auf dem Mac öffnet ein Klick auf die Kategorie in der Buchungszeile eine scrollbare Liste mit Haupt- und Unterkategorien. Das Suchfeld darüber hat sofort den Fokus und findet zuweisbare Kategorien über einen zusammenhängenden Teil ihres Pfads, ohne Groß-/Kleinschreibung und Akzente. Die Reihenfolge bleibt die der Liste. Markiert ist die erste Kategorie, deren eigener Name mit dem Text beginnt, sonst der erste Treffer. `↑`/`↓` bewegen die Markierung, `↩` weist die markierte Kategorie zu, `esc` leert erst das Feld und schließt dann. Gehört die angeklickte Buchung zur Mehrfachauswahl, gilt die Änderung für alle ausgewählten Buchungen. „Ohne Kategorie“ entfernt die Zuordnung. In der Kompaktansicht öffnet der Klick auf die Kategorie die Auswahl und lässt die Zeilendetails in ihrem aktuellen Zustand.

## Darstellung und Prüfung

- Jeder Abschnitt steht in einer abgerundeten Gruppe (`.inspectorGroup()`, `InspectorGroups.swift`): auf dem Mac wie in den Systemeinstellungen auf einer leicht abgedunkelten Grundfläche, auf iPhone und iPad mit den Farben gruppierter Listen. Im Anpassen-Modus bleiben die Abschnitte flach, damit sie nicht doppelt gerahmt sind. Hervorhebungen kennzeichnen eine Auswahl oder einen Vorschlag.
- Der Buchungskopf zeigt Händler, Betrag, Datum und Flussart. Konto, Zahlungsart, Gegenkonto und Verwendungszweck stehen darunter als Label/Wert-Zeilen. „Geprüft“ ist ein Schalter, „Aufteilen …“ und „Regel erstellen“ behalten ihre Symbole. Auf dem Mac haben Kopf und Zeilen im Standardlayout eine Mindesthöhe (330 pt, mindestens 300 pt × Schriftfaktor), damit die Abschnitte darunter beim Wechsel der Buchung in der Regel nicht springen (#492). Was nicht hineinpasst, macht den Bereich höher: Er hat keinen eigenen Scrollbereich, die Infospalte scrollt als Ganzes (#4156). „Geprüft“ und die Aktionen stehen direkt darunter.
- Händler-Historie (Buchungen, Summe, Ø Betrag, Zeitraum, Anlage, ISIN, WKN) und aufgeklappte Rohdaten stehen wie der Buchungskopf als Label/Wert-Zeilen (`InspectorValueRow`); lange Rohtexte stehen unter ihrem Label. Mehrere Belege trennt eine Haarlinie. Das Notizfeld hat eine eigene, etwas abgesetzte Fläche, damit es sich von der Gruppe abhebt.
- Bei „Belege & Abrechnungen“ auf dem Mac markiert ein Klick die Zeile passend zum Kopfband mit einem Streifen links. Ein zweiter Klick hebt die Auswahl auf. Der erweiterte Inspektor zeigt die Vorschau des ausgewählten Belegs, ohne Auswahl die des ersten. Bei verlinkten Belegen entfällt die Vorschau. Die Zeile zeigt den Host anstelle der Dateigröße.
- IBANs sind gleichbreit gesetzt. Bei einem eigenen Gegenkonto bleibt dessen Name proportional gesetzt.
- Händlername, Kontoname, IBAN, Zweck, Notiz und Beträge sind sensibel. Auch der Sheet-Titel wird bei der Schwärzung berücksichtigt.
- Änderungen mit Demo-Daten auf dem Mac und iPhone prüfen. Dazu gehören Hell- und Dunkelmodus, ein schmales Fenster, große Schrift und „Problem melden“ mit Schwärzung.

Gestaltungsregeln stehen in [DESIGN.md](../DESIGN.md). Offene Befunde und Prüfschritte stehen im [UI-Audit des Buchungsinspektors](ui-audits/buchungen.md#buchungsinspektor).
