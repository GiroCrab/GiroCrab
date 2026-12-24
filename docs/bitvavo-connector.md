# 💱 Bitvavo in GiroCrab

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter Bitvavo. Schnittstelle: offiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with Bitvavo. Interface: official. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot ✓ · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities ✓ · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

GiroCrab ruft dein Bitvavo-Konto über die [offizielle REST-API](https://docs.bitvavo.com/docs/rest-api/introduction/) mit Leserechten ab.

## ✨ Funktionsumfang

- **EUR-Verrechnungskonto** – aktueller EUR-Saldo und Buchungen mit EUR-Auswirkung, etwa Käufe, Verkäufe, Ein- und Auszahlungen.
- **Krypto-Depot** – aktuelle Bestände mit den verfügbaren EUR-Kursen von Bitvavo.

## 🔑 API-Schlüssel erstellen

Du brauchst ein Bitvavo-Konto mit aktivierter Zwei-Faktor-Authentifizierung.

1. Melde dich auf der Bitvavo-Website an und öffne **Einstellungen → API**.
2. Wähle **Neuen API-Key hinzufügen**.
3. Aktiviere ausschließlich die **Leseberechtigung** und bestätige die Erstellung.
4. Halte den API-Schlüssel und das API-Geheimnis für die Einrichtung bereit. Das Geheimnis wird dir nur einmal angezeigt.

[Anleitung im Bitvavo-Hilfezentrum](https://support.bitvavo.com/hc/de/articles/4405059841809-Was-sind-API-Schl%C3%BCssel-und-wie-erstelle-ich-sie)

## ⚙️ Zugang in GiroCrab einrichten

1. Öffne **Bank hinzufügen**, suche nach **Bitvavo** und wähle den Eintrag aus.
2. Trage unter **API-Schlüssel** den Schlüssel von Bitvavo ein und füge den Zugang hinzu.
3. Gib beim Abruf das **API-Geheimnis** ein. Nach dem Abruf findest du das Verrechnungskonto unter **Bitvavo EUR** und das Depot unter **Bitvavo**.

Die Einrichtung ist unter macOS, iOS und Linux verfügbar. Die Banksuche unter Windows und Android bietet Bitvavo derzeit nicht an.

### API-Schlüssel wechseln

Öffne den bestehenden Bankzugang nur dann zum Schlüsselwechsel, wenn der neue Schlüssel zum selben Bitvavo-Konto gehört. Für ein anderes Bitvavo-Konto lege einen neuen Zugang an. GiroCrab kann anhand der abgerufenen Daten nicht erkennen, ob beide Schlüssel zum selben Konto gehören.

1. Trage den neuen API-Schlüssel ein und bestätige, dass er zum selben Konto gehört.
2. Wenn du **API-Geheimnis im Tresor speichern** aktivierst, gib das neue Geheimnis ein. Andernfalls entfernt GiroCrab beim Wechsel das bisherige Geheimnis und fragt beim nächsten Abruf danach.
3. Speichere den Zugang. GiroCrab speichert den Schlüssel, die Entscheidung zum Geheimnis und den gewählten Abrufzeitraum gemeinsam. Ist der Schlüssel bereits vergeben oder scheitert eine dieser Änderungen, bleiben die bisherigen Zugangsdaten und der vorgemerkte Zeitraum erhalten. Den automatischen Abrufplan speichert GiroCrab anschließend separat.

Wenn du den Zugang nur umbenennst, bleibt das gespeicherte Geheimnis erhalten. Übernimmt ein zweites Gerät beim Tresorabgleich einen geänderten Schlüssel, entfernt es das dort gespeicherte alte Geheimnis. Gib das neue Geheimnis auf diesem Gerät beim nächsten Abruf ein.

War beim Schlüsselwechsel noch ein Anmelde- oder Bearbeitungsfenster offen, verwirft GiroCrab die veraltete Eingabe. Das gilt auch, wenn du den Zugang gelöscht und mit demselben Schlüssel wieder angelegt hast. Öffne den Zugang erneut und prüfe den aktuellen Schlüssel.

## 📊 Was du siehst

### EUR-Verrechnungskonto

Der Saldo kommt direkt von Bitvavo und umfasst auch EUR-Guthaben, das in offenen Aufträgen gebunden ist. GiroCrab übernimmt Buchungen aus dem gewählten Abrufzeitraum, wenn sich der EUR-Bestand dadurch ändert. GiroCrab berechnet den Buchungsbetrag aus den empfangenen EUR abzüglich der gesendeten EUR und der separat gemeldeten EUR-Gebühr. Die Rechnung verwendet die ursprünglichen Beträge. Erst das Ergebnis und die Anzeige der EUR-Gebühr werden jeweils für sich auf Cent gerundet. Gebühren in Coins bleiben in der jeweiligen Einheit.

| Buchung | Betrag | Beispiel für den Buchungstext |
| --- | ---: | --- |
| Kauf BTC | −100,25 EUR | 0,001 BTC · Kurs: 100000,00 EUR · Gebühr: 0,25 EUR |
| Verkauf ETH | +1250,00 EUR | 0,5 ETH · Kurs: 2500,00 EUR · Gebühr: 0,001 ETH |
| Einzahlung | +500,00 EUR | 500,00 EUR |

GiroCrab zeigt Menge, Kurs und Gebühr an, soweit sie aus dem Geschäft hervorgehen. Falls Bitvavo bei einem EUR-Geschäft keinen Kurs meldet, kann GiroCrab ihn aus dem EUR-Betrag des Geschäfts und der gehandelten Menge berechnen.

### Krypto-Depot

- **Menge** – verfügbarer Bestand und Bestand in offenen Aufträgen aus der [Saldoabfrage](https://docs.bitvavo.com/docs/rest-api/get-account-balance/) zuzüglich der separat gemeldeten [Fixed-Staking-Bestände](https://docs.bitvavo.com/docs/rest-api/get-staking-balance/).
- **EUR-Kurs** – Preis des letzten Handels im jeweiligen Bitvavo-EUR-Markt, zum Beispiel `BTC-EUR`.
- **Positionswert** – Menge mal ungerundeter EUR-Kurs, anschließend auf Cent gerundet. Bei positivem Positionswert und einem Stückkurs, der auf null Cent gerundet würde, zeigt die Depotansicht „< 0,01 €“.

Fehlt einer Position der EUR-Kurs, bleibt ihre Menge sichtbar. Der Wertverlauf erhält für diese Position weder einen Nullwert noch einen Verkauf. Bei einem Kurs und Positionswert von jeweils null Cent zeigt die Depotansicht nur die Menge. Das kann auch bei sehr kleinen Restbeständen vorkommen. In diesem Fall zeigt GiroCrab trotz eines hinterlegten Kaufpreises keinen Gewinn oder Verlust an. Im CSV-Export bleiben fehlende Werte und nicht in Cent darstellbare Stückkurse leer. Ein positiver Positionswert bleibt erhalten.

GiroCrab weist auf die unvollständige Bewertung hin und behält einen bereits gespeicherten Depot-Gesamtwert bei. Fehlt schon beim ersten Abruf ein Kurs, zeigen Seitenleiste und Depotkopf einen Strich. Der Verlauf des Gesamtwerts beginnt mit der ersten vollständigen Bewertung. Falls die Staking- oder die gesamte Kursabfrage ausfällt, bleibt der letzte Depotstand erhalten. Erreicht die öffentliche Kursabfrage ihr Anfragelimit, ruft GiroCrab die EUR-Buchungen weiterhin ab.

## 🗓️ Ältere Buchungen abrufen

Wähle beim Bitvavo-Zugang unter **Umsätze → Beim nächsten Abruf** den gewünschten Zeitraum. GiroCrab übernimmt aus diesem Zeitraum nur Buchungen, die den EUR-Bestand verändern. Reine Krypto-Buchungen wie eine in Coins ausgezahlte Staking-Prämie erscheinen daher nicht auf dem EUR-Verrechnungskonto. Der aktuelle EUR-Saldo kommt unabhängig davon direkt von Bitvavo.

GiroCrab überspringt fehlerhafte Einträge, etwa einen Betrag ohne Währung, und zeigt ihre Anzahl an. Die übrigen Buchungen werden übernommen. Wenn Buchungen fehlen, kannst du den Zeitraum erneut anfordern.

Erscheint dieselbe Buchung auf mehreren Seiten, übernimmt GiroCrab sie nur einmal. Liefert Bitvavo widersprüchliche Angaben zur selben Transaktions-ID oder fehlt eine Seite, übernimmt GiroCrab aus diesem Abruf keine EUR-Buchungen. Der vorgemerkte Zeitraum bleibt für den nächsten Abruf erhalten. Das gilt auch, wenn du das EUR-Konto während des Abrufs abwählst. Sobald du es wieder aktivierst, lässt sich der vorgemerkte Zeitraum erneut abrufen.

Wenn du während eines laufenden Abrufs denselben Zeitraum abbestellst und erneut vormerkst, bleibt die neue Anforderung erhalten. Löschst du den Zugang und legst ihn neu an, übernimmt GiroCrab keine Ergebnisse aus dem noch laufenden Abruf des alten Zugangs.

## 💬 Rückmeldungen

Ein Abruf über die Bitvavo-API wurde mit einem echten Konto erprobt. Rückmeldungen zur Anbindung sind in [Issue #2671](https://github.com/GiroCrab/GiroCrab/issues/2671) willkommen.
