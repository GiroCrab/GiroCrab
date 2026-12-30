# Stripe-Anbindung

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter Stripe. Schnittstelle: offiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with Stripe. Interface: official. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot – · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities – · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

Status: **Test gesucht** – `ConnectorKind::Stripe` (Schlüssel `stripe`), offizielle Stripe-API in
`girocrab-core/src/connectors/stripe.rs`, kein Browserfenster, keine TAN. Mit einem echten Konto in Euro
geprüft; andere Währungen sind nur durch Tests abgedeckt.

Doku der Schnittstelle: <https://docs.stripe.com/api>.

## Zugang

* **Eingeschränkter Schlüssel (`rk_…`)**, im Stripe-Dashboard unter Entwickler → API-Schlüssel anlegen, **nur mit
  Leserechten** für Guthaben und Guthaben-Transaktionen. Für die Namen der Zahlenden zusätzlich für Zahlungen; fehlt
  dieses Recht, kommen die Umsätze ohne Namen und mit einem Hinweis.
* Ein geheimer Schlüssel (`sk_…`) kann Geld bewegen und wird abgelehnt, bevor etwas gesendet wird. Schlüssel und
  Antworten aus dem Testmodus werden ebenfalls abgelehnt.
* Der Schlüssel steht im Passwortfeld (Tresor); am Namen erkennt GiroCrab den Zugang. Nur `https://api.stripe.com`
  bekommt den Schlüssel,
  Weiterleitungen werden nicht verfolgt. Aus Fehlermeldungen von Stripe werden Schlüsselteile entfernt.
* **Je Stripe-Konto ein eigener Zugang.** Einen Schlüssel nur durch einen neuen desselben Stripe-Kontos ersetzen: Die
  beiden abgefragten Antworten nennen das Konto nicht, der Schlüssel eines anderen Kontos würde dessen Umsätze unter
  die vorhandenen mischen.
* **Mehrere Stripe-Konten brauchen verschiedene Namen im Zugang.** GiroCrab erkennt einen Zugang an Anbieter und Name;
  ein zweiter mit demselben Namen gilt als derselbe, und die Umsätze beider Konten liefen zusammen.

## Ablauf

| Schritt | Anfrage | Auswertung |
|---|---|---|
| 1 | `GET /v1/balance` | prüft den Schlüssel; ein Konto je Währung (`stripe:<ISO>`), Saldo = `available` + `pending` |
| 2 | `GET /v1/balance_transactions` | seitenweise ab dem Startdatum, neueste zuerst |

## Regeln

* Je Vorgang eine Buchung über den Bruttobetrag und, wenn Stripe eine Gebühr nahm, eine zweite über die Gebühr
  (`stripe:<id>:fee`). `amount` − `fee` muss `net` ergeben, sonst bricht der Abruf ab und übernimmt nichts.
* Nur das Zahlungsguthaben zählt (`balance_type` leer oder `payments`), nicht Issuing und Reserven.
* Währungen ohne oder mit drei Nachkommastellen (JPY, KWD …) werden in Hundertstel umgerechnet.
* Eine Auszahlung aufs Bankkonto ist eine negative Buchung; auf dem Bankkonto erscheint sie als Eingang.
* `429` wird abgewartet (`Retry-After`, höchstens 10 s) und bis zu dreimal wiederholt.
