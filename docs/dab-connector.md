# DAB BNP Paribas (macOS, experimental)

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter DAB BNP Paribas. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with DAB BNP Paribas. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot ✓ · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities ✓ · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

## Deutsch

Der experimentelle DAB-Zugang ist mit der Browser-Oberfläche auf macOS verfügbar. Der Import prüft je Konto die Währung, die Salden und das Enddatum. Buchungsdaten dürfen nicht nach dem Enddatum liegen; der Beginn des Zeitraums wird nicht geprüft. Bei leeren Zeiträumen müssen Anfangs- und Endsaldo übereinstimmen. Fremdwährungskonten bleiben getrennt. Depotbestände brauchen eindeutige WKN und eine bestätigte Gesamtsumme in EUR. Ein bestätigter leerer Bestand ist bei einer Gesamtsumme von null zulässig. Bei EUR-Anleihen ist die Menge der Nominalwert. Maßgeblich ist der von der Bank gemeldete Bestandswert. Überweisungen werden nicht unterstützt.

## English

The experimental DAB connector is available on macOS when the browser UI is included. Cash imports check currency, balances and closing date per account. Booking dates must not exceed the closing date; the start of the period is not checked. Empty periods require equal opening and closing balances. Currency subaccounts remain separate. Holdings require unique WKN identifiers and a reconciled total in EUR. A confirmed empty portfolio is accepted when the total is zero. EUR bonds use face value as quantity and the bank's reported market value. Transfers are unavailable.
