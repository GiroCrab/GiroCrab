# Volkswagen-Bank-Anbindung

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter Volkswagen Bank. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with Volkswagen Bank. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot – · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach ✓
> Features: Transactions ✓ · Balances ✓ · Securities – · Securities activity – · Transfers – · Standing orders – · PDF/post box ✓
<!-- sync:connector-note:end -->

Status: **mit echten Konten im Einsatz (pushTAN)** – `ConnectorKind::VolkswagenBank` (Schlüssel
`volkswagenbank`), Modul `girocrab-core/src/connectors/volkswagen_bank.rs`. Grundlage ist ein
Browser-Mitschnitt (HAR) von zwei pushTAN-Anmeldungen. Mehrere Nutzer rufen damit Tagesgeld,
Festgeld und Sparbrief ab (#42, #1081) und laden Kontoauszüge (#2474, #2758). photoTAN wird nicht
unterstützt.

Portal: `https://banking.volkswagenbank.de/#/login` (React-Single-Page-App) über die JSON-API
`https://services.banking.volkswagenbank.de`. Kein PSD2- und kein FinTS-Zugang belegt.

## Ablauf (nach Mitschnitt)

| Schritt | Aufruf | Ergebnis |
|---|---|---|
| 1 | `POST AuthenticationService/authentication/check` `{UserName, Password}` | `Status: SecondFactorAuthenticationRequired`, Header `X-CHALLENGES` (`PhotoTan`, `PushTan`), `X-REQUEST-KEY` |
| 2 | `POST TransactionAuthorizationService/pushtan/transaction/authorize` `{RequestKey, WaitForUserInteraction:false}` | `AuthorizationPending` |
| 3 | `POST …/pushtan/transaction/checkstate` `{RequestKey}` (alle paar Sekunden) | `AuthorizationPending`, dann `TransactionConfirmed` |
| 4 | `POST AuthenticationService/authentication/execute` (Header `X-REQUEST-KEY`, leerer Body) | `Status: Success` |
| 5 | `GET AccountListService/accountlist` | Konten mit IBAN, Kontonummer, Saldo, `Features.CashFlow` |
| 6 | `POST CashFlowService/cashflow/list/get` `{accountNumber, dateFrom, dateTo}` (Tage wie im Mitschnitt als `YYYY-MM-DDZ`, z. B. `2026-10-23Z` für den 23.10.) | `CashflowList` mit `CreditAmount`/`DebitAmount`, `PaymentNotes`, `ReferenceAccount` |

## Kontoauszüge (PDF)

Abruf je Konto über „Dokumente / Kontoauszüge“ → „Kontoauszüge abrufen“ (bis zu zehn Jahre zurück,
in Jahresschritten; endet beim ersten leeren älteren Jahr) oder automatisch beim Sync (letztes Jahr;
nach dem Wiedereinschalten des Dokumentabrufs bis zum Tag des Abschaltens, höchstens zehn Jahre,
ebenfalls mit Ende beim ersten leeren älteren Jahr).

| Aufruf | Beleg |
|---|---|
| `GET MailboxService/archivedocumentinfos?AccountStatementsFrom&AccountStatementsTo&GetOnlyAccountStatements=true` → `ArchiveDocumentInfos` mit `Id`, `RelatedAccountNumber`, `CreationDate` | aus dem Portal-JavaScript, Antwort nicht mitgeschnitten; Abruf mit echten Konten bestätigt |
| `POST MailboxService/archivedocuments` `{DocumentIds, FileName, SetReadFlag}` → ZIP mit `Kontoauszug-<Id>.pdf` | Mitschnitt (zwei Ids) |

- `RelatedAccountNumber` kann auch nur die letzten zehn Stellen der `AccountNumber` aus der
  Kontoliste sein (Vergleich im Portal-JavaScript).
- Jede Id wird einzeln geladen; bereits geladene werden übersprungen. Ein in der App gelöschter
  Auszug wird beim nächsten Abruf wieder geladen (#3020).
- Abweichend vom Portal wird `SetReadFlag: false` gesendet, damit der Abruf nichts als gelesen markiert (Wirkung im Portal noch nicht geprüft).

## Sitzung und Daten

- Jede Antwort enthält einen neuen Header `Authorization: bearer …`; der jeweils neueste wird beim
  nächsten Aufruf zurückgeschickt. Der Mitschnitt zeigt keine Anfrage-Header mit Zugangsdaten; dass
  das Zurücksenden als `Authorization` stimmt, bestätigen die Abrufe mit echten Konten.
- Datumswerte sind UTC und bezeichnen einen Berliner Kalendertag (`2026-10-22T22:00:00Z` = 23.10.);
  der Connector rechnet nach Europe/Berlin um (Sommerzeit inklusive).
- Beträge sind Dezimalstrings, die ungenutzte Seite (Soll/Haben) ist leer. Soll wird negativ.
- Der Connector wählt pushTAN, sobald `X-CHALLENGES.PushTan` vorhanden ist. Ohne pushTAN meldet er,
  dass photoTAN nicht unterstützt wird. Beim zweiten Mitschnitt verlangte die Bank den zweiten
  Faktor erneut (kein „bekanntes Gerät“), deshalb wird für die Anmeldung kein Zustand gespeichert.
- Wird die pushTAN in der App der Bank abgelehnt, endet der Abruf ohne Daten. Bleibt sie
  unbeantwortet, wartet die Anfrage bis zum Abbrechen (beides mit echtem Konto geprüft, #1081).
- Kontoarten: `CallMoneyAccount` (Tagesgeld) und `SavingAccount` (Sparbrief) → Sparkonto. Weitere
  Kategorien sind erraten (Giro, Kreditkarte, Darlehen) und fallen sonst auf Sparkonto zurück.
- `external_id` bleibt leer (Inhalts-ID aus `store_fetch`), weil `DocumentNumber` nicht je Buchung
  eindeutig sein muss.
- Ein zu weit zurückliegendes `dateFrom` lehnt die Bank mit HTTP 400 ab („The DateFrom is too far in
  the past“, #1081). Der Connector fragt dann einmal mit 90 Tagen nach, auch im normalen Abruf, und
  warnt, wenn dadurch ältere Umsätze fehlen können.

## Offen

- [ ] Abmelden: Der Connector meldet sich nach dem Abruf nicht ab (`HttpPortal` hat kein `logout`).
      Ein Vorschlag auf Grundlage eines Mitschnitts liegt als Patch in #42, ist aber nicht im Code.
- [ ] Statuswerte bei falschen Zugangsdaten sowie abgelehnter oder abgelaufener pushTAN mitschneiden
      (belegt sind nur `AuthorizationPending` und `TransactionConfirmed`; alles andere gilt als
      Ablehnung)
- [ ] Weitere Kontoarten (Girokonto, Kreditkarte, Darlehen), Konten ohne `CashFlow`
- [ ] Kontoauszüge: prüfen, ob sie nach dem Abruf im Portal ungelesen bleiben (`SetReadFlag: false`)
- [ ] Nach Abschluss des Audits (#1081): `Status` in `BANK_MATRIX` prüfen (derzeit `Limited`) und die
      README-Matrix per `scripts/sync-docs-and-website.sh` aktualisieren

## Mitschnitt (HAR) für Fehlerfälle und Abmeldung

Im Browser (Entwicklertools → Netzwerk, „Log beibehalten“) aufzeichnen und vor dem Teilen
schwärzen: Passwort, Benutzername, Cookies/Tokens (`Authorization`, `Set-Cookie`), IBANs,
Kontonummern (auch die Werte von `RelatedAccountNumber` und die Kontonummer vorn in den `Id`s der
Kontoauszugsliste), Namen, Beträge. Endpunkte, Feldnamen, Methoden, Statuscodes und Header-*Namen* müssen bleiben. Beim
Schwärzen darauf achten, dass das JSON gültig bleibt (ein Wert wie `\"Balance\":\"1.00\"` darf keine
Anführungszeichen verlieren).

1. Falsches Passwort, in der App abgelehnte und abgelaufene pushTAN (je ein Mitschnitt).
2. Abmelden.
3. Die Kontoauszugsliste öffnen (Antwort von `archivedocumentinfos`, geschwärzt).
