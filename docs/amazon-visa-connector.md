# Amazon-Visa-Anbindung (OpenBank-Portal)

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter Amazon Visa. Schnittstelle: offiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with Amazon Visa. Interface: official. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot – · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities – · Securities activity – · Transfers – · Standing orders – · PDF/post box –
>
> Die Übersicht gilt für Enable Banking (PSD2). Das Kundenportal ruft PDF-Kontoauszüge ab.
> This summary covers Enable Banking (PSD2). The customer portal fetches PDF statements.
<!-- sync:connector-note:end -->

Status: **Verified** – `ConnectorKind::AmazonVisa` (Schlüssel `amazonvisa`).
In der [Bankenmatrix](connectors.md) als **EnableBanking, offiziell, Verified**
geführt — das ist die Klassifizierung, nicht der Standardweg: Der Abruf läuft
standardmäßig über das Kundenportal, den Abruf der Kontoauszugs-PDFs hat
[#1925](https://github.com/GiroCrab/GiroCrab/pull/1925) ergänzt. Der
EnableBanking-Weg (laufende Umsätze) ist optional und setzt einen ausdrücklichen
Opt-in voraus: eine eigene EnableBanking-Anwendung mit Signatur-Schlüssel, mit
der jede API-Anfrage signiert wird. Anmeldung im
Browserfenster, Auswertung der Abrechnungsliste in
`girocrab-core/src/importers/portal_statements.rs`, Portal-Logik in
`GiroCrabApp/Sources/GiroCrabUI/PortalUI.swift`.
Issues: [#1500](https://github.com/GiroCrab/GiroCrab/issues/1500) (Implementierung),
[#1924](https://github.com/GiroCrab/GiroCrab/pull/1924) (Speicherung der Anmeldedaten),
[#1925](https://github.com/GiroCrab/GiroCrab/pull/1925) (PDF-Abruf).

Die Amazon-Visa-Karte wird von OpenBank herausgegeben. Das Kundenportal liegt unter
`https://kunden.openbankpay.com` (Login über
`https://kunden.openbankpay.com/amazon/login`). Der Connector liest dieselben
JSON-Antworten, die das Portal selbst lädt. Unten stehen nur Pfade, Feldnamen und
Regeln, keine echten Werte.

## Zugang

* Die Anmeldung (Benutzername, Passwort, gegebenenfalls zweiter Faktor) läuft im
  eingebetteten Browser. Der Benutzername ist der Login der Verbindung. Mit dem
  Schalter „Anmeldedaten im Tresor speichern“ in den Einstellungen der
  Verbindung (jederzeit änderbar) legt GiroCrab zusätzlich das Passwort (PIN)
  verschlüsselt im Tresor ab; im Klartext werden Zugangsdaten nie gespeichert.
* Nach dem Login zeigt die SPA die Abrechnungsliste unter der Route
  `/amazon/card-settings/card-statements`.

## Authentifizierung der Portal-API

* Alle Portal-Anfragen laufen im angemeldeten WebView: Die
  JavaScript-Fetches nutzen `credentials: 'include'` und damit die
  Session-Cookies des Portals.
* Der Dokument-Request (`mb-api-documents/…`) authentifiziert sich **nicht**
  über Session-Cookies, sondern über den Custom-Header `accesstoken`
  (live-geprüft am echten Portal: ohne den Header bleibt der Abruf leer). Sein
  Wert liest das Abruf-Skript zur Laufzeit aus dem Cookie `accessToken` der
  angemeldeten Portalseite.
* Vor jedem einzelnen Download prüft die App, dass die Portalseite noch auf
  dem Host steht, auf dem der Abruf begonnen hat, und nicht auf der
  Login-Seite; sonst bricht der Abruf ab. Das Skript für direkte PDF-Links
  prüft zusätzlich `location.host` und den Host des Links gegen diesen Host.
  Das Skript für den `documentId`-Abruf fragt den API-Host der
  Abrechnungsliste (nur HTTPS) und lädt nur eine `https:`-`documentUri`.
  Cookie- und Header-Werte werden nie geloggt oder gespeichert.

## Kartensaldo und Kreditrahmen

Die aktuelle Kartenübersicht enthält `currentBalance` (gebuchter Saldo),
`currentAmountAuthorized` (Verbraucht, einschließlich
Autorisierungen), `availableAmount` (Verfügbar) und `limit` (Kreditkartenlimit)
im selben Objekt. Die Zuordnung wurde im Portal geprüft. Verbraucht entspricht
dort Kreditkartenlimit minus Verfügbar. Der gebuchte Saldo enthält die noch
nicht gebuchten Autorisierungen nicht.

Der Portal-Import übernimmt den gebuchten Saldo aus dieser gemeinsamen Position,
auch wenn er null ist. Vom Portal stammt dabei nur der Betrag, nicht das
Vorzeichen: Ein offener Betrag kann dort negativ oder positiv ankommen
([#3916](https://github.com/GiroCrab/GiroCrab/issues/3916)). Verbraucht
minus Vormerkungen ergibt den offenen Betrag oder, negativ, das Guthaben. Dabei
zählen nur die Vormerkungen der zuletzt geladenen Umsatzliste mit allen ihren
Seiten, nicht die früherer Seitenaufrufe. Ist nicht eindeutig, ob eine Antwort
die Liste fortsetzt oder neu beginnt, gilt der Saldo nur dann als Guthaben, wenn
beide Lesarten dazu führen. Passt weder der offene Betrag noch das Guthaben zum
Saldo, etwa weil Vormerkungen fehlen, gilt er nur dann als Guthaben (positiv),
wenn kein Kreditrahmen verbraucht ist. In allen anderen Fällen, auch bei fehlenden Werten, gilt er als offener Betrag und wird
negativ gespeichert. Weichen Verbraucht und Kreditkartenlimit minus Verfügbar
voneinander ab, zählt der höhere Wert. Ein echtes Guthaben bei höheren, aber
nicht vollständig gelieferten Vormerkungen erscheint damit bis zu einem späteren
Abruf als Schuld. Umgekehrt erscheint eine Schuld als Guthaben, wenn eine höhere
vorgemerkte Erstattung den Verbrauch auf null oder darunter senkt, das Portal sie
aber nicht als Vormerkung liefert.

Kreditrahmen und verfügbare Beträge werden in den bereits vorhandenen Feldern `credit_limit_cents` und `available_credit_cents` gespeichert.
Die bestehende Kartenanzeige kann den von der Bank gemeldeten verfügbaren Betrag anzeigen.
Historische Abrechnungen (`composeData`), lose Saldenfelder und andere
Zyklusbeträge gelten nicht als aktuelle Kartenposition. Unter mehreren
Antworten zählt die letzte lesbare Position; fehlt der Saldo, bleibt ein
bereits bestätigter Banksaldo erhalten.

In den Umsätzen bedeutet `transactionStatusCode=AUTHORIZED` eine Vormerkung
und `LIQUIDATED` eine gebuchte Transaktion. Eine aus einer älteren Version
fälschlich als gebucht übernommene, weiterhin autorisierte Transaktion wird bei identischer Bank-ID, Konto-, Datums-,
Betrags- und Währungszuordnung als Vormerkung übernommen. Unter der alten
Buchungs-ID bleibt ein reversibler Löschmarker für den Geräteabgleich bestehen.
Nur vereinbare Nutzerbearbeitungen werden übernommen; widersprüchliche
Bearbeitungen und Verknüpfungen schützen die Kopie. Verspätet synchronisierte
Bearbeitungen der alten ID verbleiben zunächst auf dem Löschmarker und werden
bei einem weiteren passenden Abruf nur dann auf die Vormerkung übernommen,
wenn sie mit ihr vereinbar sind.
Wird dieselbe Bank-ID später tatsächlich gebucht, wird die Vormerkung erst
nach Speicherung der Buchung und innerhalb derselben Transaktion abgeglichen.
Abweichende Bankbeträge und Buchungsdaten sind zulässig, soweit keine
manuellen Änderungen oder betroffenen Verknüpfungen entgegenstehen.
Tags der Vormerkung werden nach der Regelauswertung mit den Tags der
gebuchten Transaktion vereinigt. Wurden die Tags der gebuchten Transaktion
bewusst vollständig entfernt, bleibt sie ohne Tags.
Vormerkungen mit anderer oder fehlender Bank-ID werden nicht anhand eines
ähnlichen Betrags automatisch gelöscht.

Auch ein Abruf nur mit Vormerkungen oder nur mit einer gültigen Kartenposition
ist zulässig. Fehlt die Position, entscheidet die Speicherung je aufgelöstem
Konto: Ein bestätigter Bankwert einschließlich Nullsaldo und verfügbarer
Kreditbetrag bleiben bestehen; andernfalls wird der Saldo aus gebuchten
Umsätzen (und gegebenenfalls dem Startsaldo) berechnet, ohne Vormerkungen.
Beträge in unterstützten deutschen Zahlenformaten sind zulässig.
Bei mehreren Karten werden Antworten ohne sichere Kartenzuordnung nicht
einer beliebigen Karte zugeschlagen. Sind keine eindeutig zugeordneten Antworten
vorhanden, meldet der Abruf die unklare Kartenzuordnung und übernimmt weder
Umsätze noch Salden; auch ein zusätzliches Konto wird nicht angelegt.
Innerhalb einer Karte gilt die Reihenfolge des Abrufs für die zuletzt gültige
Position.

## Abrechnungsliste

* Die SPA lädt die Kontoauszugs-Liste von der Portal-API. Jeder Eintrag enthält
  das Abrechnungs-Datum und die `documentId` des zugehörigen PDFs.
* Ein Listeneintrag ohne nutzbares Schlussdatum zählt als Fehlschlag
  (`rejected`) — ob er seinen PDF-Link oder eine `documentId` ohne Datum trägt;
  undatierte sichtbare Links ebenso. Das gilt auch für direkte Listenelemente
  unter einer datierten Umschlag-Liste, solange diese keine eigene Abrechnung
  liefert; eine `documentId` tiefer innerhalb eines datierten Eintrags gehört —
  wie PDF-Links — zu dessen Datum.
* Datei-Objekte (z. B. im `files`-Array) sind keine Anhänge mehr: Ohne eigenes
  erkanntes Schlussdatum gehören sie zum umgebenden Eintrag (bloße Metadaten
  wie `created` zählen nicht als Schlussdatum), mit eigenem erkannten
  Schlussdatum werden sie ein eigener Eintrag mit diesem Datum.

## PDF-Abruf (zweistufig)

Der erste Schritt läuft als JavaScript im WebView der angemeldeten
Portalseite; das Ergebnis geht als Base64/JSON an die App:

1. `GET {api-host}/mb-api-documents/v2/documents/{documentId}/versions/{version}`
   mit dem Header `accesstoken` (Wert aus dem Cookie `accessToken`) und **ohne
   Cookies** (`credentials: 'omit'` — ein credentialed Request scheitert an der
   Wildcard-CORS-Antwort des API-Servers) → die Antwort enthält das Feld
   `documentUri`.
2. Die `documentUri` ist eine **selbst-authentifizierende, kurzlebige
   S3-Signed-URL** (Parameter `X-Amz-Security-Token` u. a., Host
   `*.s3.eu-west-1.amazonaws.com`). Sie authentifiziert sich selbst — die App
   lädt sie nativ (URLSession), nicht per In-Page-Fetch (kein CORS auf S3).
   Die URL wird nie geloggt oder gespeichert; die App prüft den `%PDF`-Kopf.

Daneben können sichtbare PDF-Links der Seite (gleicher Host) direkt im WebView
geladen werden (`credentials: 'include'`, Base64, `%PDF`-Prüfung); Einträge
ohne nutzbares Schlussdatum gelten als Fehlschlag.

## Konsequenzen für die Speicherung

* Die Signed-URLs sind nicht persistent speicherbar: Sie rotieren und laufen ab.
  Der Abruf erfolgt daher immer frisch über `documentId` → `documentUri` → Download.
* Das Portal-Passwort (PIN) wird nur im Tresor gespeichert, wenn der Schalter
  „Anmeldedaten im Tresor speichern“ in den Einstellungen der Verbindung
  eingeschaltet ist; der Benutzername ist der Login der Verbindung. Im
  Klartext werden Zugangsdaten nie abgelegt, Signed-URLs nie gespeichert.
* Die Session-Cookies des Portals bleiben im Standard-Datenspeicher des WebView
  (persistenter `WKWebsiteDataStore`) über App-Neustarts erhalten — daher
  klappt der erneute Abruf ohne neue Anmeldung. Das Abmelden im Connector
  (`clearPortalSession`) entfernt sie. Nur die abgerufenen PDF-Abrechnungen
  landen wie andere Belege in der Belege-Verwaltung.
