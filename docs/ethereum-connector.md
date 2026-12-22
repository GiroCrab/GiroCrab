# Ethereum-Adressen

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter Ethereum. Schnittstelle: offiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with Ethereum. Interface: official. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze – · Salden ✓ · Depot ✓ · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions – · Balances ✓ · Securities ✓ · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

Status: **verifiziert mit echten Adressen** (Dezember 2026, drei Adressen, ETH-Menge stimmt exakt mit der
Wallet überein) – `ConnectorKind::Ethereum` (Schlüssel `ethereum`), `girocrab-core/src/connectors/ethereum.rs`.

Nur lesen: GiroCrab fragt das ETH-Guthaben öffentlicher Adressen bei einem Ethereum-Knoten ab. Damit lässt
sich nichts ausgeben; private Schlüssel oder Wiederherstellungswörter werden nie gebraucht und abgewiesen.

## Zugang

* **Login:** eine oder mehrere öffentliche Adressen (`0x` + 40 Hex-Zeichen), getrennt durch Komma,
  Semikolon oder Zeilenumbruch; höchstens 50. Groß- und Kleinschreibung ist egal (die EIP-55-Prüfsumme
  wird nicht geprüft), doppelte Adressen zählen einmal. **Kein Passwort.**
* Je Adresse ein Depot „Ethereum 0x1234…abcd“ mit der Position „Ethereum“ (Kürzel `ETH`, als direkt
  gehaltene Kryptowährung markiert). Eine leere Adresse liefert ein Depot ohne Position.
* Kontoreferenz `ethereum-<16 Hex-Zeichen>` aus SHA-256 der Adresse: Die Adresse selbst steht nicht in der Referenz.

## Ablauf

| Schritt | Anfrage | Auswertung |
|---|---|---|
| 1 | `GET https://api.coinbase.com/v2/prices/ETH-EUR/spot` | Euro-Kurs über die Kursquelle für Krypto-Bestände; die Anfrage nennt nur das Kürzel. |
| 2 | JSON-RPC `eth_chainId` | Muss `0x1` (Mainnet) sein, sonst Abbruch. |
| 3 | JSON-RPC `eth_getBalance(<Adresse>, "latest")` je Adresse | Guthaben in Wei → ETH. |

* Server: `https://ethereum-rpc.publicnode.com`, oder ein eigener Knoten in der Einstellung
  `ethereum.rpc_url` (http nur im eigenen Netz, ohne Zugangsdaten, Abfrage oder Fragment in der Adresse).
  Dieser Server sieht die Adressen.
* 250 ms zwischen zwei Anfragen; auf HTTP 429 bis zu drei weitere Versuche nach 2, 5 und 10 Sekunden.
* Scheitert eine Adresse, scheitert der ganze Abruf: Ein Teilergebnis würde die fehlenden Depots leer aussehen lassen.

## Grenzen

* Keine Umsätze: Ein Knoten führt keinen Index nach Adressen.
* Keine Token (ERC-20) und keine Layer-2-Netze.
* Kein Kurs → kein Abruf; der bisherige Bestand bleibt.
