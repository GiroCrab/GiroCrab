# Bank data fixtures

Standard cases and anonymised booking patterns of real banks as regression tests
([ADR 0009](../../../docs/adr/0009-bank-data-fixtures.md); plan and open steps in #3042).
The runner (`src/connectors/tests/bankdata.rs`) replays every case through
`store_fetch` into a new vault (see "Starting state") and compares the vault after each fetch
with `expected.json`.

```
standard/<area>/<case>/        standard cases derived from use cases, fetch sequences, edge cases
<bank>/<case>/                 anonymised patterns from real fetches

<...>/<case>/case.json         connector, description, fetches in order
<...>/<case>/expected.json     golden file: accounts and bookings after each fetch
```

Run: `cargo test -p girocrab-core --lib bankdata`.
After an intended change: `BANKDATA_UPDATE=1 cargo test -p girocrab-core --lib bankdata`,
then a reviewer of that bank checks the diff of `expected.json`.

## Format of `case.json`

The format is the runner's own, not `FetchResult`: it names only what a
connector delivers. `connector`, `description` and `fetches` of a case are
required; every field of a fetch, account and transaction is optional, empty is
the default. Unknown fields are rejected. Amounts are cents with a sign
(outgoing is negative), dates `YYYY-MM-DD`. The structs are at the top of
`bankdata.rs`.

- **Case:** `connector`, `description`, `fetches` (in the order they run), and
  optionally `start_accounts`: accounts already in the vault before the first
  fetch, on the case's connection, e.g. from an import (#3304). Each has
  `external_ref` (as stored, e.g. `moneymoney-db:1`), `name`, `kind`, `iban`,
  `account_number`, `currency` (empty = `EUR`) and `balance_cents`.
- **Fetch:**
  - `accounts` and `transactions`.
  - `accounts_complete`: the list holds every account the bank grants access to;
    the login's other accounts are marked as revoked, but only if `accounts` is
    not empty. `expected.json` has no field for the revoked state, so a case
    cannot check it yet.
  - `mt940_accounts`: accounts (by `external_ref`) whose bookings came via MT940
    instead of camt in this fetch.
  - `balances_unknown`: accounts whose balance could not be read; the stored
    balance stays.
  - `hold_prefix`: id prefix of the holds this fetch lists completely; stored
    ones missing from it are removed. `holds_incomplete`: accounts whose list of
    holds is not complete although `hold_prefix` is set.
  - `splits`: bookings the user splits after this fetch. Each has the stored
    `external_id` (unique in the case) and its `parts` with `category` (path of a
    starter category, e.g. `Lebensmittel › Supermarkt`; empty = none) and
    `amount_cents`. `expected.json` lists the `parts` of a split booking.
- **Account:** `external_ref` (stable id at the bank), `name`, `owner`, `iban`,
  `account_number`, `currency`, `kind` (e.g. `checking`), `balance_cents`,
  `balance_date`.
- **Transaction:** `account_ref` (the `external_ref` of its account),
  `external_id` (the bank's id; empty = the core derives a content id),
  `booking_date`, `value_date`, `amount_cents`, `currency`, `counterparty`,
  `counterparty_iban`, `purpose`, `booking_text`, `purpose_code`, `gvc`,
  `end_to_end_id`, `mandate_id`, `creditor_id`.

A field the runner does not know yet is added to the runner together with the
first case that needs it, and described here.

## Starting state and environment

`case.json` holds only the input. The rest is fixed by the runner (`run()` in
`bankdata.rs`) and is the same for every case:

- **Vault:** a new vault with the current schema, the starter categories and
  rules (`seed_starter_categories`, as the apps create them when a new vault
  is first opened) and one bank connection of the case's `connector` (empty
  name, login `login`). No accounts or bookings, except the case's
  `start_accounts`.
- **Built-in defaults:** whatever a new vault brings, e.g. the bundled merchant
  table and default settings. A change to them shows up as a diff in
  `expected.json`; the reviewer checks whether it is intended.
- **Clock:** not fixed. `store_fetch` reads the real date and time
  (`dates::today()`, `dates::now_ms()`) and the system time zone.
  `expected.json` leaves out timestamps, so the current cases do not depend on
  the clock. Cases whose result depends on today's date (bookings dated in the
  future, the open balance of a card, holds across the date) cannot be added
  yet.
- **Not supported yet:** other parts of a vault prepared before the first fetch
  (own rules, settings, bookings from an earlier import). Only accounts can be
  given (`start_accounts`).

## Adding a case

1. Create `<bank>/<case>/case.json`. `connector` is the connector id
   (`fints`, `comdirect`, `ayvens`, …), `description` says what the case shows
   and where it comes from (issue, access path). Unknown fields are rejected.
   `store_fetch` has paths of its own for some connectors, so a case always
   names one. A standard case uses `fints`, unless it protects such a path:
   then it uses that connector and says so in `description`.
2. Run with `BANKDATA_UPDATE=1`. This records what the code does, not what is
   right: compare every field of `expected.json` with the expected result
   (for a standard case the property named in `description`, for a bank
   pattern what the app shows). Do not commit a difference whose cause is
   unclear; find the cause first.
3. One pattern per case, a few bookings, not a whole account history.

## Anonymisation: keep the structure, remove the identity

| Field | Treatment |
|---|---|
| Names of private persons | pseudonyms, the same person gets the same pseudonym everywhere in the case |
| Merchants, companies, banks, brokers, securities | keep: replaced names are no longer recognised and `expected.json` no longer shows what the app shows. Exception: a name that points to the person (employer, doctor's practice, place of a small shop) |
| IBAN, account number, mandate and creditor id | valid test IBANs or pseudo ids, consistent within the case |
| Purpose | keep keywords and layout (`EREF+`, `SVWZ+`, "Sparplan", …), replace personal parts |
| Amounts | scale consistently; keep signs and equal amounts equal. Choose a new factor for each case; amounts in the purpose move along |
| Dates | shift consistently; keep weekdays and distances. Choose a new shift for each case: a known price or a fixed date (e.g. the advance lump sum tax in January) would reveal the real values; balance dates and dates in the purpose move along |
| GVC, purpose code, booking text, end-to-end id layout | keep |
| Credentials, sessions, TANs | never |

`scripts/lint-bankdata-fixtures.sh` (CI) checks the part a machine can see:
- no IBAN of a country in the IBAN registry with a valid check digit, except German
  test IBANs (bank code `99999999`) and two published example IBANs named in the
  script; found in every text, also in lower case and split by spaces, tabs or line
  breaks, but not with other separators (`DE02-1203-…`) or glued to letters before it;
- no key that names credentials;
- no file in a case folder other than `case.json` and `expected.json` (files ignored
  by git aside).

A green lint does not make a case anonymous: names, account numbers, amounts and
dates still need the review described below.

Further rules:

- **Anonymise all fetches of a case the same way.** Otherwise the same booking
  looks new in the second fetch, and the case records duplicates as correct.
  After `BANKDATA_UPDATE=1`, check the number of bookings.
- **Ratios stay visible after scaling.** Gross amount and tax deduction of a
  distribution, for example, show whether church tax is paid. Leave such
  bookings out.
- **Check for personal leftovers:** first the submitter, who alone recognises
  their own data, then a reviewer of the bank. Small cases (two to five
  bookings) keep this readable.

Data that cannot be anonymised safely does not belong here.
