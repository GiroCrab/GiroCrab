# Bitcoin.de-Anbindung

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter Bitcoin.de. Schnittstelle: offiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with Bitcoin.de. Interface: official. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze – · Salden ✓ · Depot ✓ · Depot-Aktivitäten ✓ · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions – · Balances ✓ · Securities ✓ · Securities activity ✓ · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

Status: **Test gesucht** (#4084) – `ConnectorKind::BitcoinDe` (Schlüssel `bitcoinde`), offizielle
Bitcoin.de Trading-API v4 in `girocrab-core/src/connectors/bitcoin_de.rs`, kein Browserfenster,
keine TAN.

Doku der Schnittstelle: <https://www.bitcoin.de/en/api/tapi/doc>

## Zugang

* **API-Schlüssel & API-Secret:** unter *mein Bitcoin.de → Trading-API*
  (<https://www.bitcoin.de/de/userprofile/tapi>) einen API-Schlüssel anlegen und **nur die
  lesenden Berechtigungen** aktivieren:
  * `showAccountInfo` *(erforderlich)* – Krypto-Bestände des Kontos
  * `showRates` *(empfohlen)* – gewichtete Euro-Kurse direkt von Bitcoin.de
  * `showAccountLedger` *(optional)* – Kontoauszug für Depot-Aktivitäten (Käufe, Verkäufe, Ein- und Auszahlungen)
  * Keine Handels- oder Auszahlungsrechte (`createOrder`, `executeTrade`, `createWithdrawal` usw.) vergeben.
* **Authentifizierung:** `X-API-KEY`, streng monoton steigendes `X-API-NONCE` (im Tresor-Zustand
  gespeichert) sowie `X-API-SIGNATURE` (HMAC-SHA256 über Methode, vollständige URI, API-Key, Nonce
  und den MD5-Hash des leeren POST-Bodys). Nur `https://api.bitcoin.de/v4` erhält diese Header;
  Weiterleitungen werden nicht verfolgt.
* **Credits & Ratenbegrenzung:** Bitcoin.de führt ein gemeinsames Credit-Kontingent pro Konto
  (regeneriert 1 Credit/s). Der Connector liest den Wert `credits` jeder Antwort, wartet bei
  knappem Kontingent proaktiv vor dem nächsten Aufruf und beachtet `Retry-After` bei HTTP 429.

## Konten

| Konto | Referenz | Kontoart | Inhalt |
|---|---|---|---|
| Bitcoin.de Depot | `bitcoinde:depot` | Depot | eine Position je Kryptowährung mit Bestand > 0; Saldo = Summe der Euro-Marktwerte |
| Bitcoin.de Cash (EUR) | `bitcoinde:fiat:EUR` | Girokonto | nur falls Bitcoin.de in `data.balances.eur` ein Euro-Guthaben meldet |

*Hinweis zur Kontozuordnung:* Ein Zugang entspricht einem Bitcoin.de-Konto (`bitcoinde:depot`,
analog zu Bitpanda), damit das Rotieren eines API-Schlüssels für dasselbe Konto das Depot
beibehält statt es doppelt anzulegen. Für ein zweites Bitcoin.de-Konto einen eigenen Zugang anlegen.

## Ablauf

| Schritt | Anfrage | Credits | Auswertung |
|---|---|---|---|
| 1 | `GET /v4/account` (`showAccountInfo`) | 2 | prüft Schlüssel & Secret; liest `data.balances.<coin>.total_amount` |
| 2 | `GET /v4/<coin>eur/rates` (`showRates`) | 3 / Coin | gewichteter Euro-Kurs (`rate_weighted`); falls nicht freigeschaltet oder kein EUR-Paar existiert, Rückfall auf GiroCrabs öffentlichen Euro-Kurs (überträgt nur das Kürzel, keine Kontodaten) |
| 3 | `GET /v4/<coin>/account/ledger` (`showAccountLedger`) | 3 / Seite | paginierte Depot-Aktivitäten (`account_ledger[]`, bis zu 50 Seiten je Währung und Abruf mit fortsetzbarem Cursor) ab dem Abrufstartdatum für alle gehaltenen und zuvor bekannten Währungen |

## Regeln

* **Depot & Krypto-Bewertung:** Alle gehaltenen Kryptowährungen werden als direkt gehaltene
  Kryptowährung (`direct_crypto`, Ticker im Feld WKN) gespeichert. Schlägt der Kursabruf für eine
  Position wegen eines Netzwerkfehlers fehl, bleibt der gespeicherte Depotstand unverändert (kein
  Überschreiben mit 0) und der Kontoauszug wird auf den nächsten Abruf verschoben.
* **Kontoauszug (`showAccountLedger`) & Fortsetzung:** Bitcoin.de listet im Kontoauszug erst
  Transaktionen bis zum Vortag; Buchungen von heute erscheinen beim nächsten Abruf
  (10-Tage-Überlappung). Alle von `/v4/account` gemeldeten Kryptowährungen (auch mit aktuellem
  Null-Bestand) bleiben dauerhaft für den Kontoauszug vorgemerkt, sodass auch historische
  Verkäufe, Abverkäufe auf 0, vorübergehende API-Fehler oder verzögerte Vortagesbuchungen
  erfasst werden. Lehnt Bitcoin.de ein zu weit zurückliegendes Startdatum ab (`Code 25`), versucht
  der Connector einmalig explizit 90 Tage mit Warnhinweis (nie stilles Zurückfallen auf den
  10-Tage-Standard). Überschreitet eine Währung 50 Seiten oder bricht mitten in der Paginierung ab,
  merkt sich der Connector den Seiten-Cursor verschlüsselt im Tresor und setzt beim nächsten Abruf
  dort fort. Ein Einzelabruf des EUR-Cash-Kontos lässt Depot-Vormerkungen und Cursor unberührt.
  Fehlt die Berechtigung `showAccountLedger`, werden dennoch alle Depotbestände abgerufen und ein
  Hinweis angezeigt.
* **Krypto-zu-Krypto-Trades:** Bei C2C-Paaren (z. B. `ethbtc`) bleibt die jeweilige Zielwährung
  erhalten und wird nicht mit Euro vermischt.
* **Abbruch:** Nach einem Abbruch durch den Nutzer geht keine weitere Anfrage an Bitcoin.de, auch
  nicht nach einer Credit- oder `429`-Pause. Der bis dahin verbrauchte Nonce-Stand bleibt erhalten,
  ohne ungespeicherte Seiten als abgeschlossen zu markieren.
