# Bitpanda-Anbindung

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter Bitpanda. Schnittstelle: offiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with Bitpanda. Interface: official. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot ✓ · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities ✓ · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

Status: **Test gesucht** – `ConnectorKind::Bitpanda` (Schlüssel `bitpanda`), offizielle Bitpanda Public API
in `girocrab-core/src/connectors/bitpanda.rs`, kein Browserfenster, keine TAN. Mit einem echten Konto
geprüft (Summe der Umsätze = Saldo des EUR-Guthabens). Andere Währungen, Metalle und Gebühren sind ungeprüft.

Doku der Schnittstelle: <https://docs.public.bitpanda.com> (jede Seite auch als `.md`). Die OpenAPI-Datei im
GitHub-Repo `bitpanda-labs/bitpanda-public-api` ist veraltet (Pfade ohne `/v1`, andere Parameter) und gilt nicht.

## Zugang

* **API-Schlüssel:** bei Bitpanda unter Kontoeinstellungen → API-Schlüssel anlegen, **nur mit den lesenden
  Bereichen** `balance` (Portfolio), `transaction` (Umsätze) und `trading` (Assets, Währungen), keine
  `-write`-Bereiche. Ein Schlüssel gilt höchstens ein Jahr; danach meldet der Abruf einen Anmeldefehler.
  Er steht im Passwortfeld (Tresor), der Name ist nur Anzeige.
* Basis `https://api.public.bitpanda.com/v1`, Kopfzeile `x-api-key`. Nur dieser Host bekommt den Schlüssel,
  Weiterleitungen werden nicht verfolgt.
* Ratenbegrenzung: 50 lesende Anfragen/s; ein Abruf braucht etwa sieben. Ein `429` wird abgewartet
  (`Retry-After`, höchstens 10 s) und bis zu dreimal wiederholt. Bleibt es dabei oder antwortet die API mit
  `5xx`, meldet der Abruf einen Netzwerkfehler („später erneut versuchen“); `401`/`403` einen Anmeldefehler.

## Konten

| Konto | Referenz | Kontoart | Inhalt |
|---|---|---|---|
| Bitpanda Depot | `bitpanda:depot` | Depot | eine Position je Asset mit Bestand > 0; Saldo = Summe der Marktwerte |
| Bitpanda Cash (EUR) | `bitpanda:fiat:EUR` | Girokonto (Verrechnungskonto) | Saldo und Umsätze des Fiat-Guthabens |
| Bitpanda Cash (USD …) | `bitpanda:fiat:<ISO>` | Girokonto | sobald dort Guthaben liegt; danach bleibt das Konto im Abruf, auch mit Saldo 0 |

## Ablauf

| Schritt | Anfrage | Auswertung |
|---|---|---|
| 1 | `GET /portfolio` | prüft den Schlüssel; Positionen (`asset_id`, `balance` = Stück, `currency_balance` = Marktwert in EUR, `average_buy_price`, `total_return`) und Fiat-Guthaben (`currency_id` ohne `asset_id`) |
| 2 | `GET /currencies` | Fiat-Währungen: UUID → ISO-Code |
| 3 | `GET /operations?currency_id=…&page_size=100` | je Fiat-Währung, neueste zuerst, Cursor-Paginierung (`next_cursor`, `has_next_page`) |
| 4 | `GET /assets?id=a,b,…` | Name, Symbol, ISIN, Typ der Assets (Blöcke zu 50) |

## Regeln

* **Depot:** Marktwert aus `currency_balance`, Kurs = Marktwert / Stück (so stimmt der Depotwert mit der App
  überein), Einstand = `average_buy_price`. Gewinn/Verlust aus `total_return`, nur bei Positionen mit
  Einstand (geschenkte Assets wie Rewards haben keinen). Krypto (`type` oder `group` nennt „crypto“,
  Groß-/Kleinschreibung egal) gilt als direkt
  gehaltene Kryptowährung, das Symbol steht im Feld WKN (daran erkennt GiroCrab die Münze); Metalle
  bekommen die Anlageklasse Rohstoffe. Wertpapiere tragen ihre ISIN.
* **Umsätze:** je Operation die Summe aller Fiat-Transaktionen der Währung über alle Wallets
  (`flow` INCOMING/OUTGOING, `asset_amount` immer positiv). Fusion bucht zwischen `shared-default` und
  `advanced-trading` um: Reservierung und Freigabe ergeben 0 und entfallen, der Kauf ergibt den echten Betrag.
* **Status:** Nur Transaktionen mit `status` = `BOOKED_BALANCE_CHANGED` zählen; stornierte, abgelehnte und
  erstattete (`CANCELLED`, `REJECTED`, `REFUNDED`, …) haben den Saldo nicht verändert und entfallen. Eine
  Transaktion ohne `status` zählt.
* **Altdatensätze:** Transaktionen mit `asset_balance_after` = `"-1"` sind Duplikate echter Einzahlungen aus
  Bitpandas Altsystem und werden übersprungen; mit ihnen ginge die Summe nicht mit dem Saldo auf.
* **Buchungstag:** `credited_at` ist UTC und wird in den Tag der Ortszeit umgerechnet.
* **Buchungs-ID:** `bitpanda:<operation_id>`.
* **Text:** Gegenpartei „Bitpanda“, Buchungstext die Art („Einzahlung“, „Kauf“, „Dividende“ …), Zweck bei
  Käufen und Verkäufen „Kauf 0.00504485 BTC zu 97634.15 EUR, Gebühr 4.98 EUR“ (Menge vom Asset, Kurs und
  Gebühr aus `trade` der Fiat-Seite).
* **Abrufzeitraum:** Jeder Abruf liest die ganze Historie (wenige Seiten zu 100 Operationen); bereits
  gespeicherte Buchungen erkennt GiroCrab an der Buchungs-ID. Ein Startdatum oder der letzte Abruf schneiden
  nichts ab: sonst fehlten ältere Einzahlungen, die Summe der Umsätze ginge nicht mit dem Saldo auf, und ein
  späterer Abruf holte das Fehlende nie nach. Nach 200 Seiten (20 000 Operationen je Währung) bricht der
  Abruf mit einer Meldung ab, statt endlos zu blättern.
* **Unvollständige Daten** (Operation ohne ID, Transaktion ohne Betrag, Richtung oder Datum, Antwort ohne
  Liste, eine angekündigte weitere Seite ohne Cursor) verwerfen den ganzen Abruf.
* **Ausfall eines Teils:** Antwortet die API für ein Fiat-Guthaben nicht (Netzwerkfehler, `5xx`, `429` nach
  allen Wiederholungen), bleibt dieses Konto mit seinem gespeicherten Stand stehen; Depot und die übrigen
  Guthaben werden gespeichert, der Abruf meldet einen Hinweis. Fehlen zu einer Depotposition die Stammdaten
  aus `/assets`, bleibt ebenso das Depot mit seinem gespeicherten Stand stehen.
* **Abbruch:** Nach einem Abbruch durch den Nutzer geht keine weitere Anfrage an Bitpanda, auch keine
  Wiederholung nach einem `429`.

## Datenbankimport aus einem anderen Finanzprogramm

* Ein importierter Zugang mit dem Namen „Bitpanda“ wird diesem Connector zugeordnet.
* Der Import legt „Bitpanda Cash (EUR)“ wegen des Wortes „Cash“ als Bargeld an. Ein Bitpanda-Fiat-Konto
  übernimmt deshalb ein importiertes Konto der Kontoart Girokonto **oder** Bargeld; die Währung entscheidet.
  Die Kontoart des übernommenen Kontos bleibt, wie sie ist.

## Lokaler Test

```sh
read -s BITPANDA_API_KEY
export BITPANDA_API_KEY
cargo run -q -p girocrab-core --example bitpanda_api
```

Gibt Konten, Positionen und Buchungen aus und vergleicht je Fiat-Konto die Summe der Buchungen mit dem Saldo.

## Offene Punkte

* Wertpapierumsätze (Käufe, Verkäufe, Dividenden als eigene Einträge des Depots) werden nicht geliefert,
  nur die Geldseite auf dem Fiat-Konto.
* Ob `asset_amount` bei Gebühren brutto oder netto ist, ist unbekannt (`fee_amount` war bisher immer 0);
  eine Gebühr steht nur im Verwendungszweck.
* Krypto-Ein- und Auszahlungen (Wallet-Transfers) erscheinen nur über den Bestand, nicht als Umsatz.
