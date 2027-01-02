# DAB BNP Paribas (macOS, experimental)

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter DAB BNP Paribas. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with DAB BNP Paribas. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot ✓ · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities ✓ · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

## Deutsch

Unter macOS einen DAB-Zugang mit einer eindeutigen Bezeichnung anlegen (keine Zugangsdaten). Den Zugang abrufen, im eingebetteten Bankfenster von Hand anmelden und die SecurePlus-Freigabe dort bestätigen. Gewünschtes Konto oder Depot öffnen und „Auswahl synchronisieren“ bestätigen. Das Fenster speichert weder Zugangsdaten noch eine Sitzung. Nur die bestätigte Auswahl wird übernommen; der gesamte Zugang gilt nicht als vollständig aktualisiert. Sammelabruf, Schnellabruf und Dokumente sind hier noch nicht verfügbar. Der Import von Verrechnungskonten prüft je Konto die Währung, die Salden und das Enddatum. Buchungsdaten dürfen nicht nach dem Enddatum liegen; der Beginn des Zeitraums wird nicht geprüft. Bei leeren Zeiträumen müssen Anfangs- und Endsaldo übereinstimmen. Fremdwährungskonten bleiben getrennt. Depotbestände brauchen eindeutige WKN, positive Mengen, nichtnegative Bestandswerte und eine bestätigte Gesamtsumme in EUR. Ein bestätigter leerer Bestand ist bei einer Gesamtsumme von null zulässig. Bei EUR-Anleihen ist die Menge der Nominalwert. Maßgeblich ist der von der Bank gemeldete Bestandswert. Überweisungen werden nicht unterstützt.

Beim Datenbankimport werden DAB-Zugänge nicht automatisch anhand importierter Benutzernamen eingerichtet oder zugeordnet. Unter macOS lässt sich ein DAB-Zugang manuell anlegen; der Abruf kann eindeutig passende importierte Konten übernehmen. Passen mehrere aktive Konten, wird der betroffene Abruf ohne Änderung der Konten abgelehnt. Gelöschte Konten zählen dabei nicht als aktive Kandidaten; ihre Löschmarkierungen bleiben erhalten. Der bestehende FinTS-Zugang bleibt davon unberührt.

## English

On macOS add a DAB connection with a unique label (not credentials). Open its sync window, sign in manually and approve SecurePlus on the bank page. Open the desired account or portfolio and confirm “Sync selection”. The window stores neither credentials nor a session. Only the confirmed selection is imported; this does not mark the entire connection as fully synced. Batch sync, quick sync and documents are not available yet. Cash imports check currency, balances and closing date per account. Booking dates must not exceed the closing date; the start of the period is not checked. Empty periods require equal opening and closing balances. Currency subaccounts remain separate. Holdings require unique WKN identifiers, positive quantities, nonnegative market values and a reconciled total in EUR. A confirmed empty portfolio is accepted when the total is zero. EUR bonds use face value as quantity and the bank's reported market value. Transfers are unavailable.

Database imports do not automatically set up or associate DAB connections using imported usernames. On macOS, set up its connection manually; a fetch can adopt unambiguously matching imported accounts. If several active accounts match, the affected fetch is rejected without changing the accounts. Deleted accounts do not count as active candidates; their deletion markers are preserved. The existing FinTS access is unaffected.


## Demo-Screenshot / demo screenshot (macOS)

`cd GiroCrabApp && swift run GiroCrabMac --demo-seed --demo-sheet dab-manual --screenshot /tmp/dab-manual.png`

Die Screenshot-Seite ist rein synthetisch und kontaktiert keine Bank. Sie schreibt keine Buchungen.
The screenshot page is purely synthetic: no bank contact and no imports.
