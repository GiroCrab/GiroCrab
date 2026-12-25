# LBS Süd (Online-Vertragsauskunft)

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter LBS Süd. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with LBS Süd. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot – · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities – · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

Status: **Test gesucht** – `ConnectorKind::LbsSued` (Schlüssel `lbssued`), direkter HTTP-Login in
`girocrab-core/src/connectors/lbs_sued.rs`, kein Browserfenster, keine TAN.

Für Bausparverträge und Darlehen der LBS Süd (Baden-Württemberg, Bayern, Rheinland-Pfalz). Die LBS
bietet keine API und kein FinTS. Der Connector liest die HTML-Seiten der Online-Vertragsauskunft
(`https://kundenservice.lbs.de/lbs-sued/guiServlet`) und sendet dieselben Formulare wie der Browser.
Die anderen Landesbausparkassen haben eigene Portale und sind nicht angebunden.

## Zugang

* **Online-Identifikation** und **PIN** der LBS. Jede Person hat einen eigenen Zugang mit ihren Verträgen.
* Eine abgelehnte Anmeldung wird nicht wiederholt, weil Fehlversuche den Zugang sperren können.

## Ablauf

| Schritt | Anfrage | Auswertung |
|---|---|---|
| 1 | `GET guiServlet` | Anmeldeformular mit `REQ_ID` und `CSRF_TOKEN` |
| 2 | `POST` `IN_ID`, `IN_PIN` | Übersicht: je Vertrag Auswahlfeld `REQ_BO_ID`, Nummer, Bausparsumme, Kontostand, Kontoart, Tarif |
| 3 | `POST` `REQ_BO_ID`, `REQ_ID.BSVUMS` | Umsätze des Vertrags: Buchungsdatum, Wertstellung, Betrag, Buchungstext |
| 4 | `GET ?REQ_ID=BSVUEB&CSRF_TOKEN=…` | zurück zur Übersicht, vor jedem weiteren Vertrag; das Token steht im Link der letzten Seite |
| 5 | `GET ?REQ_ID=LOGOFF&CSRF_TOKEN=…` | Abmeldung |

## Regeln

* **Konten:** eines je Vertrag, Kennung `lbs-sued-<Vertragsnummer>`. Kontoart „Darlehen“ → Darlehen, sonst Bausparen.
* **Kein Kontostand**: Der Saldo gilt als unbekannt, nicht als 0; der gespeicherte bleibt. Ein neu angelegtes Konto bleibt ohne bekannten Saldo (Anzeige „—“), bis die Übersicht einen Kontostand meldet.
* **Darlehen:** Der Kontostand kann um etwa eine Monatszinsrate höher sein als die Summe der Buchungen.
* **Umsätze:** Das Portal zeigt die Historie auf einer Seite. Eine Buchungs-ID gibt es nicht, der Tresor bildet sie aus dem Inhalt. Der Buchungstext steht wie bei importierten Umsätzen als Name, damit importierte Buchungen erkannt werden.
* Nennt eine Umsatzseite nicht die Nummer des abgefragten Vertrags, wird sie verworfen.
* Nicht abgerufen: Vertragsdetails, Dokumente.
