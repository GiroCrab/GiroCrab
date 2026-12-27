# DAB BNP Paribas (macOS, experimental)

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter DAB BNP Paribas. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with DAB BNP Paribas. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot ✓ · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities ✓ · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

## Deutsch

Der experimentelle DAB-Zugang ist auf macOS verfügbar. Der Import von Verrechnungskonten prüft je Konto die Währung, die Salden und das Enddatum. Buchungsdaten dürfen nicht nach dem Enddatum liegen; der Beginn des Zeitraums wird nicht geprüft. Bei leeren Zeiträumen müssen Anfangs- und Endsaldo übereinstimmen. Fremdwährungskonten bleiben getrennt. Depotbestände brauchen eindeutige WKN, positive Mengen, nichtnegative Bestandswerte und eine bestätigte Gesamtsumme in EUR. Ein bestätigter leerer Bestand ist bei einer Gesamtsumme von null zulässig. Bei EUR-Anleihen ist die Menge der Nominalwert. Maßgeblich ist der von der Bank gemeldete Bestandswert. Überweisungen werden nicht unterstützt.

Beim Datenbankimport werden DAB-Zugänge nicht automatisch anhand importierter Benutzernamen eingerichtet oder zugeordnet. Ein DAB-Zugang lässt sich manuell anlegen; der Abruf kann eindeutig passende importierte Konten übernehmen. Passen mehrere aktive Konten, wird der betroffene Abruf ohne Änderung der Konten abgelehnt. Gelöschte Konten zählen dabei nicht als aktive Kandidaten; ihre Löschmarkierungen bleiben erhalten. Der bestehende FinTS-Zugang bleibt davon unberührt. Vergib für jeden Bankzugang eine eigene, eindeutige Bezeichnung auch auf mehreren Macs. Melde dich manuell nur mit dem Bankzugang an, den du in GiroCrab ausgewählt hast; der Browser stellt keine verlässliche Bank-Benutzerkennung zur Prüfung bereit. Daher wird der ausgewählte Zugang vor einem manuellen Abruf ausdrücklich bestätigt. Unabhängig eingerichtete DAB-Zugänge werden beim Tresorabgleich nicht allein aufgrund gleicher Bezeichnungen zusammengeführt.

Suche nach DAB, DABBDEMMXXX oder 70120400. „Alle synchronisieren“ ruft Konten für die letzten 30 Tage und die vollständigen Depots ab. „Auswahl synchronisieren“ übernimmt nur die geöffnete Übersicht im angezeigten Zeitraum. Im Sammelabruf bleibt eine einzelne Auswahl ein Teilabruf. Der gesamte Zugang gilt erst als aktuell, wenn alle bekannten aktiven Konten erfolgreich erfasst sind. Der Zeitraum wird nicht automatisch bis heute verlängert; wähle für den aktuellen Saldo heute als Enddatum. Bereits abgeschlossene Importe bleiben beim Abbruch erhalten.

Beim optionalen Schnellabruf speichert GiroCrab Zugangsnummer und Identifier nach erfolgreicher Anmeldung im lokalen macOS-Schlüsselbund. Vor einem automatischen Versuch sperrt GiroCrab die Wiederverwendung bis zur bestätigten Anmeldung. Bei Fehler oder Abbruch gib die Daten erneut ein oder melde dich manuell an. Über „Gespeicherte Anmeldung löschen“ entfernst du den Eintrag. Lösche die gespeicherte Anmeldung vor einem Wechsel zu einer Version ohne DAB-Unterstützung: diese älteren Versionen können DAB-Schlüsselbundeinträge nicht entfernen.

Scanne den QR-Code mit SecurePlus und bestätige die TAN im Originalformular der Bank. GiroCrab liest weder den QR-Code noch die TAN aus. Bei unklarer Zuordnung öffnest du die vollständige Bankseite. Nach fünf Minuten endet die Wartezeit.

## English

The experimental DAB connector is available on macOS. Cash imports check currency, balances and closing date per account. Booking dates must not exceed the closing date; the start of the period is not checked. Empty periods require equal opening and closing balances. Currency subaccounts remain separate. Holdings require unique WKN identifiers, positive quantities, nonnegative market values and a reconciled total in EUR. A confirmed empty portfolio is accepted when the total is zero. EUR bonds use face value as quantity and the bank's reported market value. Transfers are unavailable.

Database imports do not automatically set up or associate DAB connections using imported usernames. Set up the DAB connection manually; a fetch can adopt unambiguously matching imported accounts. If several active accounts match, the affected fetch is rejected without changing the accounts. Deleted accounts do not count as active candidates; their deletion markers are preserved. The existing FinTS access is unaffected. Use a distinct label for each bank login, including across Macs. When signing in manually, use only the bank login selected in GiroCrab; the browser provides no reliable bank principal identifier to verify. Manual fetching therefore requires explicit confirmation of the selected login. Independently created DAB connections are not merged during vault sync solely because their labels match.

Search for DAB, DABBDEMMXXX or 70120400. Batch sync imports 30 days of transactions and complete portfolios. Selected sync imports only the displayed period, without extending it to today. In a multi-login batch, a selected sync does not complete the entire login. The login is considered current only after all known active accounts have been captured successfully. Select today as the end date to import the current balance. Cancelling leaves completed imports intact.

Optional quick sync stores the access number and identifier in the local macOS Keychain after successful sign-in. Before sending stored credentials, GiroCrab blocks automatic reuse until sign-in is confirmed. After failure or cancellation, enter the credentials again or sign in manually. You can delete the saved login. Delete it before returning to a version without DAB support: older versions cannot remove DAB Keychain entries.

Scan the QR code with SecurePlus and confirm the TAN in the bank’s original form. GiroCrab reads neither the QR code nor the TAN. If the controls are ambiguous, open the full bank page. The wait ends after five minutes.
