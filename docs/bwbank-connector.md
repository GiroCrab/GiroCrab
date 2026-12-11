# BW-Bank-Kreditkarte (Kartenservice online)

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter BW-Bank. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with BW-Bank. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot – · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities – · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

Status: **Test gesucht** – aus der öffentlichen Web-App abgeleitet, noch nicht mit echtem Zugang geprüft
(#2084). `ConnectorKind::BwBankCard` (Schlüssel `bwbank`), direkter HTTP-Login in
`girocrab-core/src/connectors/bwbank.rs`, kein Browserfenster, keine TAN.

Für Kreditkarten der BW-Bank, die nur über den **Kartenservice online** (`https://kso.bw-bank.de`)
zugänglich sind, nicht über das Online-Banking. Wer die Karte im Online-Banking der BW-Bank sieht,
nutzt den FinTS-Zugang (BLZ 60050101): Er braucht Anmeldename, PIN und ein TAN-Verfahren und kann
die Karte über das FinTS-Kreditkartenverfahren abrufen.

## Zugang

* **Login:** 16-stellige Kreditkartennummer (Leerzeichen erlaubt), **PIN:** die fünfstellige PIN
  (Passwort) des Kartenservice.
* Ein Konto je Hauptkarte, Kontoart „Kreditkarte“, EUR, Referenz `bwbank-kso:<Kartennummer, wie das
  Portal sie zeigt>`. Umsätze von Partnerkarten (`unterkarten`) landen im Konto ihrer Hauptkarte.
* Verlangt das Portal eine neue PIN (Erst-PIN, Zwangs-PIN), bricht der Abruf mit einem Hinweis ab.

## Ablauf

Alle Anfragen gehen an `https://kso.bw-bank.de/ksoweb-server` mit dem Kopf `KSO-Mandant: ksobwb`,
ab der zweiten zusätzlich mit `KSO-Token`.

| Schritt | Anfrage | Auswertung |
|---|---|---|
| 1 | `POST /auth/token` mit `{}` | `token` |
| 2 | `GET /auth/pinName` | `pinNames[0]` = Name des PIN-Parameters |
| 3 | `POST /auth/login` mit `{"userId": <Kartennummer als Zahl>, "params": [<pinName>, <PIN>]}` | `kundenData.pinStatus` |
| 4 | `GET /kreditkarten/umsaetze/kartenliste` | `kreditkartenliste[]`: `id`, `kreditkartennummer`, `unterkarten[]` |
| 5 | `GET /kreditkarten/salden/anzeigen` | `kreditkartenSaldenliste[]`: `saldo`, `bezeichnung`, `karteninhaber` |
| 6 | `POST /kreditkarten/umsaetze/anzeigen` mit `{"id", "datumVon", "datumBis"}` (JJJJ-MM-TT), je Karte | `kreditkartenUmsatzliste[]`: `kaufdatum`, `buchungsTag`, `kreditkartennummer`, `verwendungszweck`, `betrag`, `betragWaehrung`; `weitereUmsaetzeVorhanden` |
| 7 | `POST /kreditkarten/umsaetze/blaettern` mit derselben Anfrage, solange `weitereUmsaetzeVorhanden` | wie 6 |
| 8 | `POST /auth/logout` mit `{"abmeldeGrund": "USER_LOGOUT"}` | – |

Fehler kommen als `{"messages": {"errors": [{"text"}]}}`; der Text wird angezeigt, bei der Anmeldung als
Anmeldefehler. HTTP 403 heißt „nicht angemeldet“.

## Regeln

* Buchungsdatum ist `buchungsTag`, Wertstellung `kaufdatum` (Belegdatum). `betrag` trägt das
  Vorzeichen wie der CSV-Export des Portals: Umsätze negativ, Gutschriften positiv.
* Gegenpartei und Verwendungszweck sind `verwendungszweck` (der Buchungstext des Portals).
* Die Buchungen haben keine ID; der Tresor bildet sie aus dem Inhalt und zählt gleiche Buchungen
  (zwei gleiche Käufe am selben Tag bleiben zwei Buchungen).
* Jede Karte wird einzeln abgefragt, auch Partnerkarten mit ihrer eigenen `id` (wie die Web-App, deren
  Kartenauswahl Haupt- und Partnerkarten listet). Nennt eine Buchung eine andere Karte desselben Zugangs,
  kommt sie aus deren Abfrage; so verdoppeln sich Partnerkarten-Umsätze nicht, falls das Portal sie auch
  unter der Hauptkarte listet. Bringt die Abfrage der Partnerkarte keine ihrer Buchungen, gelten die unter
  der Hauptkarte gelisteten.
* Weitere Teile der Liste holt `blaettern` mit derselben Anfrage, wie die Web-App; nach 100 Teilen bricht
  der Abruf mit einem Fehler ab statt mit einer unvollständigen Liste. Ein angekündigter Teil ohne Liste ist
  ebenfalls ein Fehler; nur die erste Antwort darf ohne Liste (= keine Umsätze) kommen.
* Lehnt das Portal das Startdatum ab (HTTP 4xx außer 401/403/429), versucht der erste vollständige Abruf
  eines Zugangs es noch einmal mit 90 Tagen und meldet das (`history::retry_since`).
* Ist die Saldenseite nicht lesbar, gilt der Saldo als unbekannt; die Umsätze werden trotzdem übernommen.
* Steht in der Kartenliste eine Karte ohne Nummer, wird sie übergangen und die Kontenliste gilt als
  unvollständig: Ein gespeichertes Konto, das fehlt, wird dann nicht als aufgelöst behandelt.
* PIN und Token gehen nur an `https://kso.bw-bank.de`; Weiterleitungen werden nicht verfolgt.
* Fehler bleiben auf eine Hauptkarte beschränkt: Schlägt ihre Abfrage fehl (auch eine abgebrochene oder
  unlesbare Antwort) oder ist eine Buchung ohne lesbares Buchungsdatum oder ohne lesbaren Betrag dabei,
  werden die Umsätze dieser Karte samt Partnerkarten nicht übernommen und eine Warnung nennt sie. Ihr Konto
  und ihr Saldo bleiben, die anderen Karten werden normal abgerufen. Anmelde- und Sitzungsfehler beenden den
  ganzen Abruf.

## Offene Punkte

* Mit echtem Zugang prüfen: Login, Datumsformat der Antworten, Vorzeichen von `saldo`, ob
  `kartenliste` und Saldenliste dieselben `id`s tragen, ob Partnerkarten-Umsätze unter der Hauptkarte
  erscheinen.
* Wie weit `datumVon` zurückreichen darf, ist unbekannt (der erste Abruf fragt zehn Jahre an, bei Ablehnung 90 Tage).
* Vorgemerkte Umsätze (`kreditkartenVormerkungenliste`) werden noch nicht übernommen.
* Die PAYBACK-Karte der BW-Bank läuft über denselben Dienst mit dem Mandanten `ksopb`; nicht angebunden.
