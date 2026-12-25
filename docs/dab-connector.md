# DAB BNP Paribas (macOS, experimental)

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter DAB BNP Paribas. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with DAB BNP Paribas. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot ✓ · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach ✓
> Features: Transactions ✓ · Balances ✓ · Securities ✓ · Securities activity – · Transfers – · Standing orders – · PDF/post box ✓
<!-- sync:connector-note:end -->

## Deutsch

Der experimentelle DAB-Zugang ist auf macOS verfügbar. Bei Kontoumsätzen prüft der Import je Konto die Währung, die Salden und das Enddatum. Buchungsdaten dürfen nicht nach dem Enddatum liegen; der Beginn des Zeitraums wird nicht geprüft. Bei leeren Zeiträumen müssen Anfangs- und Endsaldo übereinstimmen. Fremdwährungskonten bleiben getrennt. Depotbestände brauchen eindeutige WKN und eine bestätigte Gesamtsumme in EUR. Ein bestätigter leerer Bestand ist bei einer Gesamtsumme von null zulässig. Bei EUR-Anleihen ist die Menge der Nominalwert. Maßgeblich ist der von der Bank gemeldete Bestandswert. Überweisungen werden nicht unterstützt.

Suche nach DAB, DABBDEMMXXX oder 70120400. „Alle synchronisieren“ ruft Konten für die letzten 30 Tage und die vollständigen Depots ab. „Auswahl synchronisieren“ übernimmt nur die geöffnete Übersicht im angezeigten Zeitraum. Im Sammelabruf bleibt eine einzelne Auswahl ein Teilabruf. Der gesamte Zugang gilt erst als aktuell, wenn alle bekannten aktiven Konten erfolgreich erfasst sind. Der Zeitraum wird nicht automatisch bis heute verlängert; wähle für den aktuellen Saldo heute als Enddatum. Bereits abgeschlossene Importe bleiben beim Abbruch erhalten.

Beim optionalen Schnellabruf speichert GiroCrab Zugangsnummer und Identifier nach erfolgreicher Anmeldung im lokalen macOS-Schlüsselbund. Vor einem automatischen Versuch sperrt GiroCrab die Wiederverwendung bis zur bestätigten Anmeldung. Bei Fehler oder Abbruch gib die Daten erneut ein oder melde dich manuell an. Über „Gespeicherte Anmeldung löschen“ entfernst du den Eintrag. Lösche die gespeicherte Anmeldung vor einem Wechsel zu einer Version ohne DAB-Unterstützung: diese älteren Versionen können DAB-Schlüsselbundeinträge nicht entfernen.

Scanne den QR-Code mit SecurePlus und bestätige die TAN im Originalformular der Bank. GiroCrab liest weder den QR-Code noch die TAN aus. Bei unklarer Zuordnung öffnest du die vollständige Bankseite. Nach fünf Minuten endet die Wartezeit.

### Postmanager

Der optionale Sammelabruf öffnet ungelesene PDFs nacheinander mit den aktuellen Suchfiltern. Das kann sie bei der DAB als gelesen markieren. Der voreingestellte Filter überspringt Ex-ante-Kostenausweise vor dem Öffnen. Manuell geöffnete PDFs kannst du separat speichern lassen. Der Schnellabruf merkt sich die Dokumentauswahl im Schlüsselbund, auch nach Änderungen beim nächsten erfolgreichen Start eines Sammelabrufs.

GiroCrab prüft die Originaldatei und überspringt bekannte Dokumente. Haben mehrere Währungskonten dieselbe Nummer, bleibt das PDF im Tresor ohne Kontozuordnung. Bei unbekannter Nummer oder gleicher Nummer für Konto und Depot bricht die Zuordnung ab. Prüfe nach einem abgebrochenen Download auch die gelesenen Dokumente.

## English

The experimental DAB connector is available on macOS. Cash imports check currency, balances and closing date per account. Booking dates must not exceed the closing date; the start of the period is not checked. Empty periods require equal opening and closing balances. Currency subaccounts remain separate. Holdings require unique WKN identifiers and a reconciled total in EUR. A confirmed empty portfolio is accepted when the total is zero. EUR bonds use face value as quantity and the bank's reported market value. Transfers are unavailable.

Search for DAB, DABBDEMMXXX or 70120400. Batch sync imports 30 days of transactions and complete portfolios. Selected sync imports only the displayed period, without extending it to today. In a multi-login batch, a selected sync does not complete the entire login. The login is considered current only after all known active accounts have been captured successfully. Select today as the end date to import the current balance. Cancelling leaves completed imports intact.

Optional quick sync stores the access number and identifier in the local macOS Keychain after successful sign-in. Before sending stored credentials, GiroCrab blocks automatic reuse until sign-in is confirmed. After failure or cancellation, enter the credentials again or sign in manually. You can delete the saved login. Delete it before returning to a version without DAB support: older versions cannot remove DAB Keychain entries.

Scan the QR code with SecurePlus and confirm the TAN in the bank’s original form. GiroCrab reads neither the QR code nor the TAN. If the controls are ambiguous, open the full bank page. The wait ends after five minutes.

### Postmanager

Optional PDF capture runs only on opening a document and uses the original HTTPS response via WKDownload. GiroCrab attempts to remove the private temporary directory after reading the validated PDF or cancelling the download; removal can fail. The preview and vault import use the same bytes. The separate opt-in batch opens unread documents sequentially after portfolio sync, within the current Postmanager filters. It activates the unique visible “Dokumente suchen” button once and waits for updated results before checking the list. It attempts the All page-size option when pagination is detected. A numeric row ID, matching title, date, exact account reference and unread status are checked before activating the title. The default batch filter skips titles beginning with Kostenausweis - ex ante before opening them. This preserves the bank read status and does not delete any files. Users can disable the filter. Known bank document IDs are skipped. A failed transfer stops the document loop because opening may already have changed read status. For a number shared by distinct cash currencies, the PDF is saved without an account assignment. Unknown numbers and cash/portfolio collisions are rejected. Quick sync stores document preferences in Keychain, including changes when starting another batch after sign-in. Byte-identical documents are skipped. Opening a document can change its read status at the bank.
