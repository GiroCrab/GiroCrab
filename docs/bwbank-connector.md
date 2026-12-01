# BW-Bank-Kreditkarte (Kartenservice online)

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter BW-Bank. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with BW-Bank. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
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

Fehler kommen als `{"messages": {"errors": [{"text"}]}}`; der Text wird angezeigt. HTTP 403 heißt
„nicht angemeldet“.

## Regeln

* Buchungsdatum ist `buchungsTag`, Wertstellung `kaufdatum` (Belegdatum). `betrag` trägt das
  Vorzeichen wie der CSV-Export des Portals: Umsätze negativ, Gutschriften positiv.
* Gegenpartei und Verwendungszweck sind `verwendungszweck` (der Buchungstext des Portals).
* Die Buchungen haben keine ID; der Tresor bildet sie aus dem Inhalt und zählt gleiche Buchungen
  (zwei gleiche Käufe am selben Tag bleiben zwei Buchungen).
* Jede Karte wird einzeln abgefragt. Nennt eine Buchung eine andere Karte desselben Zugangs, bleibt sie
  deren Abfrage überlassen; so verdoppeln sich Partnerkarten-Umsätze nicht, falls das Portal sie auch
  unter der Hauptkarte listet.
* Ist die Saldenseite nicht lesbar, gilt der Saldo als unbekannt; die Umsätze werden trotzdem übernommen.
* PIN und Token gehen nur an `https://kso.bw-bank.de`; Weiterleitungen werden nicht verfolgt.
* Eine Buchung ohne lesbares Buchungsdatum oder ohne lesbaren Betrag verwirft den ganzen Abruf.

## Offene Punkte

* Mit echtem Zugang prüfen: Login, Datumsformat der Antworten, Vorzeichen von `saldo`, ob
  `kartenliste` und Saldenliste dieselben `id`s tragen, ob Partnerkarten-Umsätze unter der Hauptkarte
  erscheinen.
* Wie weit `datumVon` zurückreichen darf, ist unbekannt (eingestellt: 730 Tage).
* Vorgemerkte Umsätze (`kreditkartenVormerkungenliste`) werden noch nicht übernommen.
* Die PAYBACK-Karte der BW-Bank läuft über denselben Dienst mit dem Mandanten `ksopb`; nicht angebunden.
