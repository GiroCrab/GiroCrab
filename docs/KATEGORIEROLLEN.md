# Wie zählt meine Buchung in den Auswertungen?

Du kaufst Kleidung für 90 €. Für einen Artikel, den du zurückschickst, bekommst du 30 € zurück.
Ordne beide Buchungen der Kategorie „Kleidung“ mit der Rolle **Konsum** zu.
Im selben Monat bleiben **60 € Ausgaben**. Die 30 € sind eine Erstattung.
Ohne Kategorie würden sie normalerweise als 30 € Einnahmen zählen.

Die **Kategorie** sagt, wofür das Geld war. Ihre **Rolle** bestimmt mit, wie
GiroCrab den Betrag in den Summen für Einnahmen und Ausgaben berücksichtigt.
Der Kontostand bleibt bei einer Änderung der Rolle gleich.

## Was bewirken die sechs Rollen?

| Rolle in Auswertungen | Beispiel | Geld geht ab | Geld kommt an |
| --- | --- | --- | --- |
| Konsum | Kleidung, Lebensmittel | Ausgaben steigen | Erstattung senkt die Ausgaben |
| Einkommen | Mieteinnahmen | Einnahmen sinken | Einnahmen steigen |
| Gehalt | Lohn, Rente | Einnahmen sinken | Einnahmen steigen, zählt auch als Gehalt |
| Investment | ETF-Sparplan | Kauf erhöht die Ausgaben | Verkaufserlös ändert keine der beiden Summen |
| Darlehen | Autokredit | Rate erhöht die Ausgaben | Kreditauszahlung ändert keine der beiden Summen |
| Neutral | Umbuchungen | Keine Änderung | Keine Änderung |

- **Mieteinnahmen.** Du erhältst 800 € und zahlst 50 € in derselben Kategorie
  zurück. GiroCrab zählt 750 € Einnahmen. Die 50 € erhöhen die Ausgaben nicht.
- **Gehalt.** Ein Eingang von 2.400 € zählt einmal als Einnahme und kann den
  Beginn des Zeitraums „Seit letztem Gehalt“ bestimmen.
- **Erstattung im Folgemonat.** Kauf im Mai und Retoure im Juni ergeben 90 €
  Ausgaben im Mai und 30 € weniger Ausgaben im Juni. Soll die Erstattung schon
  den Mai entlasten, [verknüpfe beide Buchungen](ERSTATTUNGEN_UI.md) und aktiviere
  auf dem Mac unter **Einstellungen › Allgemein › Auswertungen** die Option
  „Erstattungen mit der Ursprungsbuchung verrechnen“. Dafür müssen beide
  Buchungen auf Konten liegen, die in der Auswertung enthalten sind.

Bei einer aufgeteilten Buchung zählt jeder Teil mit seiner eigenen Kategorie.
Ein Filter für Geldeingänge zeigt auch Erstattungen, denn er prüft die Richtung
der Zahlung.

## Woher kommt die Rolle?

Öffne auf dem Mac **Kategorien bearbeiten …** oder unter Windows **Kategorien …**.
Wähle die Kategorie und prüfe **Rolle in Auswertungen**.

- **Selbst festgelegt.** Deine Wahl hat Vorrang vor automatischen Vorgaben.
  Verschiebst du die Kategorie, nimmt sie ihre feste Rolle mit.
- **Geerbt.** Bei „Wie übergeordnete Kategorie“ siehst du die aktuell wirksame
  Rolle. GiroCrab geht im Baum nach oben bis zur nächsten festgelegten Rolle.
  Fehlt sie im ganzen Zweig, gilt „Standard (Konsum)“. Verschiebst du etwa
  „Vermietung“ von „Einnahmen“ nach „Wohnen“, kann die geerbte Rolle von
  Einkommen zu Konsum wechseln.
- **Beim Update eines älteren Tresors.** GiroCrab übernimmt die bisherige
  Einordnung der eingebauten Kategorien und berücksichtigt dabei frühere
  Verschiebungen. „Umbuchungen“ erhält auch als Unterkategorie die Rolle Neutral.
- **Beim Import.** Übernommene Umbuchungskategorien erhalten die Rolle Neutral.
  Beim Datenbankimport gilt das auch für Kategorien, die in der Quelle von
  Diagrammen ausgeschlossen waren.

Beim Update und bei neu importierten Kategorien prüft GiroCrab außerdem, ob
eine Kategorie mit dem Standard Konsum bisher mehr eingenommen als ausgegeben
hat. Dann kann sie automatisch **Einkommen** erhalten. Der Überschuss muss in
jeder verwendeten Währung vorliegen. Das muss auch für jede Unterkategorie
gelten, die die Rolle erbt und eigene Buchungen hat. Unterkategorien mit
eigener Rolle bleiben außen vor.
Eine selbst gewählte Rolle wird dabei nicht überschrieben.

Eine Kategorie mit dem Standard Konsum erhält dabei automatisch **Investment**, wenn
bisher alle ihre Buchungen als Geldanlage zählten, etwa „Geldanlage“ mit lauter
Sparplänen. „Wertpapierverkäufe“ sowie „Wertpapieranlage“ und „ETF-Sparpläne“ unter
„Sparen & Anlegen“ oder „Sparen & Investieren“ erkennt GiroCrab am Namen. Hast du selbst
eine Rolle oder „Wie übergeordnete Kategorie“ gewählt, bleibt es dabei.

Enthält eine Kategorie auch andere Buchungen, zum Beispiel Gebühren, behält sie ihre
bisherige Rolle. Ist das Konsum, zählen auch die Sparpläne darin als Konsum, ebenso in
vergangenen Monaten. Gib ihr die Rolle Investment, wenn du das nicht möchtest. Hast du für eine
Unterkategorie „Wie übergeordnete Kategorie“ gewählt, übernimmt sie auch die neue Rolle.

## Wie entscheidet GiroCrab?

Prüfe diese Fälle in der angegebenen Reihenfolge. Der erste Treffer zählt.

1. **Mit einem Darlehen verknüpft?** Die Buchung zählt zum Darlehen. Ist dieses
   in der Ansicht ausgeblendet, erscheint die Zahlung dort als Umbuchung.
2. **Kategorie vergeben?** Ihre Rolle entscheidet, siehe Tabelle oben. Es ist egal, ob
   du die Kategorie gewählt hast oder ob sie aus einer Regel oder einem Import stammt.
   Buchungstext, Händler, Kontoart und eigene IBANs ändern daran nichts.
3. **Keine Kategorie?** Dann sucht GiroCrab nach Hinweisen in der Buchung.

```mermaid
flowchart TD
    A{"Kategorie vergeben?"} -->|Ja| D["Rolle der Kategorie<br/>siehe Tabelle"]
    A -->|Nein| L("Geldanlage erkannt?")
    L -->|Ja| M["Investment"]
    L -->|Nein| E("Eigene Gegenkonto-IBAN<br/>oder passendes Buchungspaar?")
    E -->|Ja| F["Umbuchung"]
    E -->|Nein| G("Darlehen erkannt?")
    G -->|Ja| J["Darlehen"]
    G -->|Nein| H("Hinweis auf Umbuchung<br/>im Text und kein Gehalt?")
    H -->|Ja| K["Umbuchung"]
    H -->|Nein| I["Eingang = Einnahme<br/>Abgang = Ausgabe"]
```

**Ohne Kategorie** erkennt GiroCrab eine Geldanlage zum Beispiel an einem ETF als
Händler oder an „Sparplan“ und „Wertpapierkauf“ im Text, ein Darlehen an einem
Darlehenskonto oder an Wörtern wie „Kreditrate“.

**Beispiel.** Im Verwendungszweck deines Einkaufs steht „Sparplan“. Ohne Kategorie zählt
er als Investment. Ordnest du ihn „Lebensmittel“ mit der Rolle Konsum zu, zählt er als Konsum.

## Woran erkenne ich eine Umbuchung?

Öffne die Buchung im Konto. In den **Buchungsdetails** steht der Grund für
eine erkannte Umbuchung. Die Liste **„Ohne Kategorie“** lässt solche Buchungen
aus, auch wenn das Kategoriefeld leer ist. Sie gelten bereits als eingeordnet.

**Ohne Kategorie** prüft GiroCrab die folgenden Hinweise auf Umbuchungen.

**Zwischen eigenen Bankkonten.** Du überweist 200 € vom Girokonto aufs
Tagesgeldkonto. Für den Abgang prüft GiroCrab, ob die IBAN der Gegenseite zu
einem deiner Konten gehört. Für den Eingang prüft es die andere Richtung.
Hinterlege deshalb beide IBANs. Fehlt die Gegenkonto-IBAN, können auch
„Umbuchung“, „Übertrag“ oder „eigenes Konto“ im Text genügen. Gleicher Betrag
und passendes Datum allein verbinden zwei gewöhnliche Bankkonten nicht.

**Zwischen Bank und PayPal.** Eine Aufladung von 50 € kann GiroCrab als
Umbuchung auf beiden Konten erkennen, wenn alle folgenden Punkte passen.

- Das PayPal-Konto ist als Zahlungsdienst ohne IBAN geführt. Beide Buchungen
  sind ohne Kategorie.
- Die Beträge sind gleich hoch mit entgegengesetzten Vorzeichen, etwa −50 €
  und +50 €, und haben dieselbe Währung. Die Buchungstage liegen höchstens
  drei Tage auseinander.
- Bei der Bank steht „PayPal“ **oder** beim Zahlungsdienst zum Beispiel
  „Bankeinzug“, „Aufladung“ oder „Auszahlung“ in Gegenpartei oder Verwendungszweck.
- Für jede Seite kommt nach Betrag und Datum genau eine Gegenbuchung infrage.
  Siehst du zur Gutschrift von 50 € zwei Abbuchungen über je 50 € ohne Kategorie
  auf dem Bankkonto, bildet GiroCrab kein Paar. Das gilt auch, wenn nur bei
  einer der beiden „PayPal“ steht.
- Auf dem PayPal-Konto selbst gibt es innerhalb von drei Tagen vor oder nach
  der Buchung keine Gegenbuchung über denselben Betrag.

Bei einem **Einkauf** stehen auf dem PayPal-Konto oft +50 € vom Bankkonto und
−50 € für den Händler. Liegen diese Buchungen höchstens drei Tage auseinander,
bildet GiroCrab für die Aufladung kein Umbuchungspaar. Bucht der Händler erst
vier Tage später ab, kann die Aufladung als Umbuchung zählen. Der Einkauf
bleibt als Ausgabe sichtbar.

**Kreditkartenabrechnung.** Für den Ausgleich der Karte kann GiroCrab eine
eindeutige Belastung auf dem zahlenden Konto mit der gleich hohen Gutschrift
auf der Karte verbinden. Beide Buchungen müssen dieselbe Währung haben, ohne
Kategorie sein und höchstens sieben Tage auseinanderliegen. Der Text auf der
Karte muss auf eine Abrechnung hinweisen. Auch „Kreditkartenabrechnung“ allein
kann als Texthinweis eine Umbuchung auslösen.

## Was kann ich korrigieren?

| Beobachtung | Was du prüfen oder ändern kannst |
| --- | --- |
| Eine einzelne Buchung zählt falsch. | Prüfe zuerst ihre Kategorie. Eine Änderung der Rolle betrifft auch frühere Buchungen der Kategorie und alle Unterkategorien, die die Rolle erben. |
| Ein Sparplan zählt als Konsum. | Gib seiner Kategorie die Rolle Investment. |
| Eine Kreditauszahlung oder der Eingang einer Rate auf dem Darlehenskonto senkt die Ausgaben, ohne mit dem Darlehen verknüpft zu sein. | Ordne den Eingang einer Kategorie mit der Rolle Neutral zu. In einer Konsumkategorie zählt jeder Eingang als Erstattung. |
| Eine Erstattung erhöht die Einnahmen. | Gib ihr dieselbe Konsumkategorie wie dem Einkauf. |
| Ein eigener Übertrag zählt als Ausgabe. | Prüfe beide IBANs und entferne eine unpassende Kategorie für die automatische Erkennung. Alternativ wähle für beide Seiten eine Kategorie mit der Rolle Neutral. |
| Eine echte Zahlung zählt als Umbuchung. | Lies den Grund in den Buchungsdetails. Bei einem irreführenden Text wähle eine passende Kategorie mit der Rolle Konsum oder Einkommen. |
| Eine Kreditrate fehlt beim Darlehen. | Verknüpfe die Buchung über „Darlehen zuordnen“ mit dem passenden Darlehen. Prüfe, ob es in der Ansicht sichtbar ist. |
| Ein Eingang startet irrtümlich die Gehaltsperiode. | Wähle auf dem Mac „Gehalt / Rente“ → „Nein“, unter Windows „Wiederkehrend …“ → „Buchung“ → „Ist kein Gehalt“. Der Eingang in einer Gehaltskategorie bleibt eine Einnahme. |
