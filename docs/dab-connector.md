# DAB BNP Paribas (macOS, experimental)

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter DAB BNP Paribas. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with DAB BNP Paribas. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot ✓ · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities ✓ · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

## Deutsch

Der experimentelle DAB-Zugang ist auf macOS beschränkt. Der Import prüft je Konto die Währung, den Zeitraum und die Salden. Bei leeren Zeiträumen müssen Anfangs- und Endsaldo übereinstimmen. Fremdwährungskonten bleiben getrennt. Depotbestände brauchen eine eindeutige WKN und eine bestätigte Gesamtsumme in EUR. Bei EUR-Anleihen ist die Menge der Nominalwert. Maßgeblich ist der von der Bank gemeldete Bestandswert. Überweisungen werden nicht unterstützt.

## English

The experimental DAB connector is limited to macOS. Cash imports reconcile currency, dates and balances per account. Empty periods require equal opening and closing balances. Currency subaccounts remain separate. Holdings require unique WKN identifiers and a reconciled total in EUR. EUR bonds use face value as quantity and the bank's reported market value. Transfers are unavailable.
