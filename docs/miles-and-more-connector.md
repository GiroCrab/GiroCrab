# Miles & More Kreditkarte (Deutsche Bank) – FinTS connector notes

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter Deutsche Bank / Miles & More. Schnittstelle: offiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with Deutsche Bank / Miles & More. Interface: official. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot – · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities – · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

Living document. Update the **Status** table and the **Change log** whenever work
on this connector advances.

The Miles & More credit cards have been issued by Deutsche Bank since October 2025.
The bank serves them over FinTS 3.0 PIN/TAN under a bank code of their own. GiroCrab
reaches them through the generic FinTS connector; there is no dedicated `ConnectorKind`.

Everything in the Status table marked ✅ was verified with a real card on 2026-11-15.

## Status

| Scope | State |
| --- | --- |
| Login (two-step, TAN medium name) | ✅ |
| Card account discovery (no IBAN, no SEPA account list) | ✅ |
| Card bookings and balance (HKKKU) | ✅ 90 days without approval; two years with approval in the app |
| Approval in the banking app for requests beyond 90 days (decoupled) | ✅ works; the corrected wait for a pending approval is covered by a unit test, not yet re-run against the bank |
| Bank directory entry, search words, add-form hints, colour/monogram | ✅ |
| Automatic `SO:` prefix for the TAN medium | ⬜ implemented, never triggered (this bank takes the plain name) |
| Card balance request (HKKKS) | ⬜ not used; the balance comes with the bookings |
| Statement PDFs / mailbox | ❌ not offered over FinTS for this bank code |
| Pending (not yet booked) card payments | ⬜ unknown; only what HKKKU returns is stored |

## Access data

| Field | Value |
| --- | --- |
| Bank code (BLZ) | `50070439` – used by the bank only for these cards |
| FinTS address | `https://fints.miles-and-more-kreditkarte.com/` (the cards' own address) |
| Login name | the Deutsche Bank ID of the card login |
| PIN | the password of that login |
| TAN method | approval in the bank's security app (decoupled) |
| TAN medium | **required**: the device name shown in the security app's device management |

Until 2026-12 GiroCrab used the bank's general address `https://fints.deutsche-bank.de/`
(pinned in `tools/gen-fints-directory`, `PINNED`). Some card logins get no list of
allowed TAN methods there (behaviour 6). The directory row now keeps the source
dataset's address, and a login still stored with the general one moves on its next
fetch (`RETIRED_URLS` in `fints_directory.rs`) and synchronises again: the customer
system ID came from the old address.

## What the bank sends

Bank parameters (same for every customer of this bank code):

- Card bookings `HKKKU` version 1 and card balance `HKKKS` version 1 are offered.
  `HIKKUS`: storage period 775 days, no "maximum entries", date range allowed, account
  identification required.
- Normal statements (`HKKAZ` 5/6, `HKCAZ` 1) and balances (`HKSAL` 5/6) are advertised
  too, but not allowed for the card account.
- No electronic statement request (`HKEKA`) at all.

User parameters of a card-only customer: two accounts without IBAN.

| Account type (Kontoart) | Allowed business transactions | Used by GiroCrab |
| --- | --- | --- |
| 50 (credit card) | `HKKKU`, `HKKKS` and administrative ones | yes |
| 1 | administrative ones only | no (nothing to fetch) |

The SEPA account list (`HKSPA`) is empty ("keine Einträge").

## Protocol behaviour found

Behaviours 1–5 were found at the bank's general address (2026-11-15). At the card address
(#3412, 2026-12-19) the synchronisation also brings `3920`, `HKTAB` in it fails with
`9210 Kundensystem-ID ungültig`, and a pending approval answers `3956`.

1. **TAN medium name is mandatory.** Without it the two-step dialog initialisation is
   rejected with `9210 Name des TAN-Medium erforderlich`.
2. **The medium list cannot be fetched first.** The synchronisation dialog answers
   `3075` (strong authentication required) and is closed by the bank; `HKTAB` in it
   fails with `9800`. A one-step dialog that announces `HKTAN` is rejected with
   `9200`. The user therefore has to enter the device name. GiroCrab no longer sends
   `HKTAB` in the synchronisation dialog (#3412); another client gets the list in a
   two-step dialog of its own that announces `HKTAB` with the medium `noname`.
3. **No strong authentication for 90 days.** Login and a 90-day `HKKKU` answer `3076`.
4. **Beyond 90 days: decoupled approval.** `HKKKU` answers `3955`. While the approval
   is outstanding, the status request (`HKTAN` process S) answers with warnings only
   (`3060`, no success code) – not with the usual `3956`. After the approval it answers
   `0010`/`0020` together with the data.
5. **`9210` is a generic code at this bank.** Besides the missing TAN medium it is also
   used for "no data for this order reference".
6. **At the general address not every login gets a list of allowed TAN methods.** Some
   answer both dialog initialisations with `3075` and `HITANS` (902/903 photoTAN, 920/921
   BestSign) but without `3920`. Signed one-step, every order is then rejected with
   `9960 Kein aktives TAN Verfahren ermittelt` (#1023). Only BestSign takes a TAN medium
   name (`HITANS`: required = 2). Signed two-step with 921 the bank accepts the login
   (`3076`) but still rejects `HKSPA` and `HKKKU` with `9960`. At the
   card address the same login gets `3920` (920, 921) in the synchronisation and fetches
   with BestSign approval; `HITANS` lists only 920 and 921 there.

## Implementation

| Part | Where |
| --- | --- |
| `HIKKU` parser (bookings, balance), unit tests on invented data | `girocrab-core/src/connectors/fints/kku.rs` |
| `HKKKU` request, paging, storage-period limit, `HIKKUS` flags | `statements_card`, `card_since` in `fints/statements.rs`; `learn_bpd` in `fints/bpd.rs` |
| Card accounts count as usable; stored as credit card | `account_list` in `fints/accounts.rs`, fetch loop in `fints/mod.rs` |
| Pending approval: success code required, timeout is an error | `approval_pending`, `request` in `fints/dialog.rs` |
| `9210` without a TAN medium: message telling the user what to enter | `open_dialog` in `fints/dialog.rs` |
| `SO:` prefix tried once if the plain medium name is rejected | `open_dialog`, `has_so_prefix` in `fints/dialog.rs` |
| TAN medium editable on an existing connection | `ConnectionsUI.swift` |
| Directory row, search words | `data/fints_directory.tsv`, `bank_directory.rs` |
| Logins with the general address: move to the card address, synchronise again | `RETIRED_URLS` in `fints_directory.rs`, `forget_system_ids` in `fints/mod.rs`, `begin_sync` in `persist.rs` |
| Add-form hints, required TAN medium, colour and monogram | `FinTsAddForm.swift`, `Formatting.swift` |
| First-fetch period (90 days / 1 year / 2 years / Maximum) in the settings | `SettingsView.swift` (core setting `sync.days_back`) |
| Bank matrix row | `catalog.rs` (`BANK_MATRIX`), README regenerated with `scripts/sync_docs.py` |
| Database import: card logins filed under a pseudo bank code get this bank code, a FinTS login named after the card, card numbers decide between several cards | `is_deutsche_bank_card_login`, `SrcBank::card_only`, `adopt_account`, `find_existing_accounts` in `importers/moneymoney_db.rs` |

### `HIKKU` version 1 as parsed

Card number, account id, balance (`C|D : amount : currency : date`), last statement
date, next statement date, then one data element group per booking with 25 components:
card number, receipt date, booking date, statement date, value date, original amount /
currency / credit-debit mark, exchange rate, booked amount / currency / credit-debit
mark, eight description lines, country, merchant name, terminal, billed flag, booking
reference. `D` is negative. Original amount and rate are empty for payments in the
account currency; for foreign-currency payments they are appended to the purpose.

The layout was implemented from publicly available descriptions of the business
transaction, not from the official specification text. It matched the bank's answers
in the live test: every booking group returned was parsed (63 of 63 and 162 of 162).

## Known limitations

- History: at most what the bank keeps (775 days; the card request is cut to that period).
  A new login fetches the period of the setting "Zeitraum beim ersten Abruf" once (default
  "Maximum", beyond 90 days with an approval in the app), also for accounts that already
  have bookings; later fetches go on from each account's newest booking.
- Statement PDFs and the mailbox are not available over FinTS for this bank code. They
  would need a separate web-portal connector; its feasibility has not been looked at.
- The booking reference of `HIKKU` is not used as de-duplication key yet; bookings are
  de-duplicated by content like other FinTS bookings.
- A connection created before the bank code was in the directory keeps its placeholder
  name ("FinTS-Bank 50070439") until it is renamed or added again.

## Open questions

| # | Question | How to answer |
| --- | --- | --- |
| 1 | Does the corrected approval wait behave correctly when the user confirms late? | fetch beyond 90 days and confirm after 10–20 s |
| 2 | Do other banks of the same group accept the TAN medium only with the `SO:` prefix? | live test with such a bank |
| 3 | Are pending card payments part of `HIKKU`, and how are they marked? | compare with the card's app shortly after a payment |
| 4 | Do customers with a current account at the bank see the card under their branch bank code as well? | live test with such a customer |

## Change log

- 2026-11-15 – First live test and implementation: TAN medium handling, `HKKKU`
  support, directory entry and UI hints, first-fetch period setting, approval wait fix.
- 2026-11-18 – Database import (#1017): card logins stored under the pseudo bank code
  "Miles & More Credit Card" are connected through this bank code; logins of the former
  issuer keep no connector. Several cards on one login are matched by card number on
  the first fetch.
- 2026-12-18 – Logins without `3920` (#1023): the two-step function comes from `HITANS`
  when the bank answers `3075`; with a TAN medium entered, BestSign (921 with approval
  in the app) instead of one-step. Live with one such login: the login is accepted,
  `HKSPA`/`HKKKU` still answer `9960`. The TAN methods learned by a fetch that then
  fails are kept, so the user can choose another one (e.g. 920) before the next.
- 2026-12-19 – FinTS address (#1023): the card address instead of the bank's general one.
  Live with the login from 2026-12-18: `3920` in the synchronisation, bookings older than
  90 days after BestSign approval. Logins with the general address move to it.
- 2026-12-20 – The two-step function from `HITANS` without `3920` (2026-12-18) is removed
  again: at the card address the bank sends `3920`, and `HITANS` lists the bank's methods,
  not the ones it allows the user.
